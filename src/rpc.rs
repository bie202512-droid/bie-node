use tonic::{transport::Server, Request, Response, Status};
use crate::{BftNode, evm::Transaction};
use crate::state_machine::Operation;
use tokio::sync::broadcast::{Sender, channel};
use tokio_stream::{wrappers::BroadcastStream, StreamExt};
use std::pin::Pin;
use std::sync::Arc;
use sha3::{Digest, Keccak256};

pub mod bie {
    tonic::include_proto!("bie");
}

#[derive(Clone)]
pub struct RpcServer {
    node: Arc<BftNode>,
    tx: tokio::sync::mpsc::Sender<Transaction>,
    events: Sender<bie::Event>,
}

impl RpcServer {
    pub fn new(node: Arc<BftNode>, tx: tokio::sync::mpsc::Sender<Transaction>) -> Self {
        let (events, _) = channel(1024);
        Self { node, tx, events }
    }
    pub fn event_tx(&self) -> Sender<bie::Event> { self.events.clone() }
    pub async fn run(self) {
        let port = std::env::var("GRPC_PORT")
            .unwrap_or_else(|_| "50051".to_string());
        let addr = format!("0.0.0.0:{}", port).parse().unwrap();
        tracing::info!("RPC server listening on {}", addr);
        let svc = bie::bie_node_server::BieNodeServer::new(self);
        Server::builder().add_service(svc).serve(addr).await.unwrap();
    }
}

#[tonic::async_trait]
impl bie::bie_node_server::BieNode for RpcServer {
    async fn submit_transaction(&self, request: Request<bie::SubmitTxRequest>) -> Result<Response<bie::SubmitTxResponse>, Status> {
        let r = request.into_inner();
        
        // 正确解析 from 地址
        let mut from = [0u8; 20];
        if r.from.len() == 20 {
            from.copy_from_slice(&r.from);
        }
        
        // 解析 to 地址（如果有）
        let to = if r.to.len() == 20 {
            let mut to_addr = [0u8; 20];
            to_addr.copy_from_slice(&r.to);
            Some(to_addr)
        } else {
            None // 合约部署
        };
        
        tracing::info!("📥 submit_transaction: from=0x{}, to={:?}, input_len={}, value={}", 
            hex::encode(&from),
            to.map(|t| format!("0x{}", hex::encode(t))),
            r.input.len(),
            r.value
        );
        
        let tx = Transaction { 
            from,
            to,
            input: r.input.clone(),
            value: r.value as u128,
            gas_limit: u64::MAX,
            gas: 21000,
            gas_price: 0,
            data: r.input, // 同时设置 data 字段
        };
        
        self.tx.send(tx).await.map_err(|_| Status::internal("mempool error"))?;
        Ok(Response::new(bie::SubmitTxResponse { accepted: true }))
    }
    
    async fn query_block(&self, request: Request<bie::QueryBlockRequest>) -> Result<Response<bie::QueryBlockResponse>, Status> {
        let h = request.into_inner().height;
        
        // Try to get block from database
        match self.node.database.get_block(h) {
            Ok(Some(block)) => {
                // Calculate block hash from block data
                let mut hasher = Keccak256::new();
                hasher.update(&block.height.to_be_bytes());
                hasher.update(&block.timestamp.to_be_bytes());
                hasher.update(&block.previous_hash);
                hasher.update(&block.state_root);
                hasher.update(&block.transactions_root);
                for tx in &block.transactions {
                    hasher.update(&tx.from);
                    if let Some(to) = tx.to {
                        hasher.update(&to);
                    }
                    hasher.update(&tx.input);
                }
                let hash = format!("0x{}", hex::encode(hasher.finalize()));
                
                // Format validator address
                let validator = format!("0x{}", hex::encode(&block.proposer));
                
                let res = bie::QueryBlockResponse { 
                    height: block.height, 
                    tx_count: block.transactions.len() as u32,
                    hash,
                    timestamp_ms: block.timestamp,
                    validator,
                };
                Ok(Response::new(res))
            }
            Ok(None) => {
                // Block not found, return default values
                let res = bie::QueryBlockResponse { 
                    height: h, 
                    tx_count: 0,
                    hash: format!("0x{:064x}", h),
                    timestamp_ms: 0,
                    validator: String::new(),
                };
                Ok(Response::new(res))
            }
            Err(e) => {
                tracing::error!("Failed to query block {}: {}", h, e);
                Err(Status::internal(format!("Database error: {}", e)))
            }
        }
    }
    
    type StreamEventsStream = Pin<Box<dyn tokio_stream::Stream<Item = Result<bie::Event, Status>> + Send>>;
    async fn stream_events(&self, _request: Request<bie::SubscribeRequest>) -> Result<Response<Self::StreamEventsStream>, Status> {
        let rx = self.events.subscribe();
        let stream = BroadcastStream::new(rx)
            .map(|i| i.map_err(|_| Status::internal("stream")));
        Ok(Response::new(Box::pin(stream)))
    }

    async fn send_consensus(&self, request: Request<bie::ConsensusMessage>) -> Result<Response<bie::ConsensusResponse>, Status> {
        let msg = request.into_inner();
        let r#type = msg.r#type;
        let res = match r#type {
            x if x == bie::MessageType::Proposal as i32 => {
                let block = self.node.network.deserialize_block(&msg.block_data).ok_or_else(|| Status::invalid_argument("bad block_data"))?;
                let proposal = crate::bft_consensus::ProposalMessage {
                    view: msg.view,
                    height: msg.height,
                    block,
                    block_hash: to32(&msg.block_hash)?,
                    proposer: to20(&msg.sender)?,
                    signature: msg.signature.clone(),
                };
                if let Some(vote) = self.node.bft_consensus.handle_proposal(proposal).await {
                    self.node.network.broadcast_vote(&vote).await;
                    bie::ConsensusResponse { accepted: true, error: String::new() }
                } else {
                    bie::ConsensusResponse { accepted: false, error: "proposal rejected".into() }
                }
            }
            x if x == bie::MessageType::Prepare as i32 || x == bie::MessageType::Precommit as i32 || x == bie::MessageType::Commit as i32 => {
                let phase = match r#type {
                    x if x == bie::MessageType::Prepare as i32 => crate::bft_consensus::ConsensusPhase::Prepare,
                    x if x == bie::MessageType::Precommit as i32 => crate::bft_consensus::ConsensusPhase::PreCommit,
                    _ => crate::bft_consensus::ConsensusPhase::Commit,
                };
                let vote_phase = phase.clone();
                let vote = crate::bft_consensus::VoteMessage {
                    validator: to20(&msg.sender)?,
                    signature: msg.signature.clone(),
                    view: msg.view,
                    height: msg.height,
                    block_hash: to32(&msg.block_hash)?,
                    phase: vote_phase.clone(),
                };
                let ok = match vote_phase {
                    crate::bft_consensus::ConsensusPhase::Prepare => self.node.bft_consensus.handle_prepare_vote(vote).await,
                    crate::bft_consensus::ConsensusPhase::PreCommit => self.node.bft_consensus.handle_precommit_vote(vote).await,
                    crate::bft_consensus::ConsensusPhase::Commit => self.node.bft_consensus.handle_commit_vote(vote).await,
                    _ => false,
                };
                if ok { bie::ConsensusResponse { accepted: true, error: String::new() } } else { bie::ConsensusResponse { accepted: false, error: "vote rejected".into() } }
            }
            _ => bie::ConsensusResponse { accepted: false, error: "unknown consensus msg".into() },
        };
        Ok(Response::new(res))
    }

    async fn create_account(&self, request: Request<bie::CreateAccountRequest>) -> Result<Response<bie::CreateAccountResponse>, Status> {
        let r = request.into_inner();
        let mut addr = [0u8;20];
        if r.address.len() != 20 { return Ok(Response::new(bie::CreateAccountResponse { success: false, error: "invalid address".into() })); }
        addr.copy_from_slice(&r.address);
        let init: u128 = r.initial_balance.parse().unwrap_or(0);
        match self.node.account_manager.create_account(addr, init).await {
            Ok(_) => Ok(Response::new(bie::CreateAccountResponse { success: true, error: String::new() })),
            Err(e) => Ok(Response::new(bie::CreateAccountResponse { success: false, error: e })),
        }
    }

    async fn get_balance(&self, request: Request<bie::GetBalanceRequest>) -> Result<Response<bie::GetBalanceResponse>, Status> {
        let r = request.into_inner();
        let mut addr = [0u8;20];
        if r.address.len() != 20 { return Err(Status::invalid_argument("invalid address")); }
        addr.copy_from_slice(&r.address);
        let bal = self.node.account_manager.get_balance(&addr).await;
        Ok(Response::new(bie::GetBalanceResponse { balance: bal.to_string() }))
    }

    async fn get_account(&self, request: Request<bie::GetAccountRequest>) -> Result<Response<bie::GetAccountResponse>, Status> {
        let r = request.into_inner();
        let mut addr = [0u8;20];
        if r.address.len() != 20 { return Err(Status::invalid_argument("invalid address")); }
        addr.copy_from_slice(&r.address);
        if let Some(acc) = self.node.account_manager.get_account(&addr).await {
            Ok(Response::new(bie::GetAccountResponse { address: acc.address.to_vec(), balance: acc.balance.to_string(), nonce: acc.nonce, code: acc.code }))
        } else {
            Err(Status::not_found("account not found"))
        }
    }

    async fn get_asset_balance(&self, request: Request<bie::GetAssetBalanceRequest>) -> Result<Response<bie::GetAssetBalanceResponse>, Status> {
        let r = request.into_inner();
        if r.address.len() != 20 { return Err(Status::invalid_argument("invalid address")); }
        let mut addr = [0u8;20]; addr.copy_from_slice(&r.address);
        let asset = String::from_utf8(r.asset.clone().into_bytes()).unwrap_or_else(|_| "".into());
        let bal = if asset.eq_ignore_ascii_case("BIE") {
            self.node.account_manager.get_balance(&addr).await
        } else {
            self.node.account_manager.get_asset_balance(&addr, &asset).await
        };
        Ok(Response::new(bie::GetAssetBalanceResponse { balance: bal.to_string() }))
    }

    async fn update_asset_balance(&self, request: Request<bie::UpdateAssetRequest>) -> Result<Response<bie::UpdateAssetResponse>, Status> {
        let r = request.into_inner();
        if r.address.len() != 20 { return Ok(Response::new(bie::UpdateAssetResponse { success: false, error: "invalid address".into() })); }
        let mut addr = [0u8;20]; addr.copy_from_slice(&r.address);
        let amount = r.amount.parse::<u128>().unwrap_or(0);
        let asset = r.asset;
        match self.node.account_manager.set_asset_balance(&addr, &asset, amount).await {
            Ok(_) => Ok(Response::new(bie::UpdateAssetResponse { success: true, error: String::new() })),
            Err(e) => Ok(Response::new(bie::UpdateAssetResponse { success: false, error: e })),
        }
    }

    // 增加资产余额（累加到现有余额）
    async fn add_asset_balance(&self, request: Request<bie::AddAssetRequest>) -> Result<Response<bie::AddAssetResponse>, Status> {
        let r = request.into_inner();
        if r.address.len() != 20 { 
            return Ok(Response::new(bie::AddAssetResponse { success: false, error: "invalid address".into(), new_balance: String::new() })); 
        }
        let mut addr = [0u8;20]; addr.copy_from_slice(&r.address);
        let amount = r.amount.parse::<u128>().unwrap_or(0);
        let asset = r.asset;
        tracing::info!("📥 AddAssetBalance: addr=0x{}, asset={}, amount={}", hex::encode(&addr), asset, amount);
        match self.node.account_manager.add_asset_balance(&addr, &asset, amount).await {
            Ok(new_bal) => {
                tracing::info!("✅ AddAssetBalance success: new_balance={}", new_bal);
                Ok(Response::new(bie::AddAssetResponse { success: true, error: String::new(), new_balance: new_bal.to_string() }))
            },
            Err(e) => {
                tracing::error!("❌ AddAssetBalance failed: {}", e);
                Ok(Response::new(bie::AddAssetResponse { success: false, error: e, new_balance: String::new() }))
            },
        }
    }

    // 减少资产余额（从现有余额扣除）
    async fn sub_asset_balance(&self, request: Request<bie::SubAssetRequest>) -> Result<Response<bie::SubAssetResponse>, Status> {
        let r = request.into_inner();
        if r.address.len() != 20 { 
            return Ok(Response::new(bie::SubAssetResponse { success: false, error: "invalid address".into(), new_balance: String::new() })); 
        }
        let mut addr = [0u8;20]; addr.copy_from_slice(&r.address);
        let amount = r.amount.parse::<u128>().unwrap_or(0);
        let asset = r.asset;
        tracing::info!("📤 SubAssetBalance: addr=0x{}, asset={}, amount={}", hex::encode(&addr), asset, amount);
        match self.node.account_manager.sub_asset_balance(&addr, &asset, amount).await {
            Ok(new_bal) => {
                tracing::info!("✅ SubAssetBalance success: new_balance={}", new_bal);
                Ok(Response::new(bie::SubAssetResponse { success: true, error: String::new(), new_balance: new_bal.to_string() }))
            },
            Err(e) => {
                tracing::error!("❌ SubAssetBalance failed: {}", e);
                Ok(Response::new(bie::SubAssetResponse { success: false, error: e, new_balance: String::new() }))
            },
        }
    }

    async fn transfer(&self, request: Request<bie::TransferRequest>) -> Result<Response<bie::TransferResponse>, Status> {
        let r = request.into_inner();
        if r.from.len() != 20 || r.to.len() != 20 { return Ok(Response::new(bie::TransferResponse { success: false, error: "invalid address".into(), tx_hash: String::new() })); }
        let mut from = [0u8;20];
        let mut to = [0u8;20];
        from.copy_from_slice(&r.from);
        to.copy_from_slice(&r.to);
        let amount: u128 = r.amount.parse().map_err(|_| Status::invalid_argument("invalid amount"))?;
        if amount == 0 { return Ok(Response::new(bie::TransferResponse { success: false, error: "amount must be > 0".into(), tx_hash: String::new() })); }
        if self.node.account_manager.get_account(&from).await.is_none() { return Ok(Response::new(bie::TransferResponse { success: false, error: "sender account not found".into(), tx_hash: String::new() })); }
        if self.node.account_manager.get_account(&to).await.is_none() { return Ok(Response::new(bie::TransferResponse { success: false, error: "recipient account not found".into(), tx_hash: String::new() })); }
        let from_balance = self.node.account_manager.get_balance(&from).await;
        if from_balance < amount { return Ok(Response::new(bie::TransferResponse { success: false, error: "insufficient balance".into(), tx_hash: String::new() })); }
        let msg = [from.as_slice(), to.as_slice(), &amount.to_le_bytes()].concat();
        if let Err(e) = self.node.account_manager.verify_signature(&msg, &r.signature, &r.public_key) {
            return Ok(Response::new(bie::TransferResponse { success: false, error: format!("Signature verification failed: {}", e), tx_hash: String::new() }));
        }
        match self.node.account_manager.transfer(&from, &to, amount).await {
            Ok(_) => {
                use sha3::{Digest, Keccak256};
                let mut hasher = Keccak256::new();
                hasher.update(&msg);
                let tx_hash = hex::encode(hasher.finalize());
                Ok(Response::new(bie::TransferResponse { success: true, error: String::new(), tx_hash }))
            }
            Err(e) => Ok(Response::new(bie::TransferResponse { success: false, error: e, tx_hash: String::new() })),
        }
    }

    async fn create_order(&self, request: Request<bie::CreateOrderRequest>) -> Result<Response<bie::CreateOrderResponse>, Status> {
        let r = request.into_inner();
        let pair = crate::orderbook::TradingPair::new(&r.pair_base, &r.pair_quote);
        let side = match r.side.as_str() { "Buy" | "buy" => crate::orderbook::OrderSide::Buy, _ => crate::orderbook::OrderSide::Sell };
        let otype = match r.order_type.as_str() { "Limit" | "limit" => crate::orderbook::OrderType::Limit, _ => crate::orderbook::OrderType::Market };
        let price = r.price.parse().unwrap_or(0);
        let qty = r.quantity.parse().unwrap_or(0);
        let mut trader = [0u8;20]; if r.trader.len() == 20 { trader.copy_from_slice(&r.trader); }
        match self.node.dex_engine.create_order(trader, pair, side, otype, price, qty, r.timestamp, r.nonce).await {
            Ok((order_id, trades)) => {
                let tinfos: Vec<bie::TradeInfo> = trades.into_iter().map(|t| bie::TradeInfo { id: t.id, symbol: t.pair.symbol(), price: t.price.to_string(), quantity: t.quantity.to_string(), side: format!("{:?}", t.side), timestamp: t.timestamp }).collect();
                Ok(Response::new(bie::CreateOrderResponse { order_id, trades: tinfos, success: true, error: String::new() }))
            }
            Err(e) => Ok(Response::new(bie::CreateOrderResponse { order_id: 0, trades: vec![], success: false, error: e }))
        }
    }

    async fn cancel_order(&self, request: Request<bie::CancelOrderRequest>) -> Result<Response<bie::CancelOrderResponse>, Status> {
        let r = request.into_inner();
        let mut trader = [0u8;20]; if r.trader.len() == 20 { trader.copy_from_slice(&r.trader); }
        match self.node.dex_engine.cancel_order_by_id(r.order_id, trader).await {
            Ok((_order, sym)) => Ok(Response::new(bie::CancelOrderResponse { success: true, error: String::new(), pair: sym })),
            Err(e) => Ok(Response::new(bie::CancelOrderResponse { success: false, error: e, pair: String::new() })),
        }
    }

    async fn get_order_book(&self, request: Request<bie::GetOrderBookRequest>) -> Result<Response<bie::GetOrderBookResponse>, Status> {
        let r = request.into_inner();
        let pair = crate::orderbook::TradingPair::new(&r.pair_base, &r.pair_quote);
        if let Some((bids, asks)) = self.node.dex_engine.get_orderbook_depth(&pair, r.depth as usize).await {
            let bid_levels = bids.into_iter().map(|(p,q)| bie::PriceLevel { price: p.to_string(), quantity: q.to_string() }).collect();
            let ask_levels = asks.into_iter().map(|(p,q)| bie::PriceLevel { price: p.to_string(), quantity: q.to_string() }).collect();
            Ok(Response::new(bie::GetOrderBookResponse { bids: bid_levels, asks: ask_levels }))
        } else {
            Ok(Response::new(bie::GetOrderBookResponse { bids: vec![], asks: vec![] }))
        }
    }

    async fn get_trades(&self, request: Request<bie::GetTradesRequest>) -> Result<Response<bie::GetTradesResponse>, Status> {
        let r = request.into_inner();
        let pair = crate::orderbook::TradingPair::new(&r.pair_base, &r.pair_quote);
        let trades = self.node.dex_engine.get_recent_trades(&pair, r.limit as usize).await;
        let tinfos: Vec<bie::TradeInfo> = trades.into_iter().map(|t| bie::TradeInfo { id: t.id, symbol: t.pair.symbol(), price: t.price.to_string(), quantity: t.quantity.to_string(), side: format!("{:?}", t.side), timestamp: t.timestamp }).collect();
        Ok(Response::new(bie::GetTradesResponse { trades: tinfos }))
    }

    async fn get_open_orders(&self, request: Request<bie::GetOpenOrdersRequest>) -> Result<Response<bie::GetOpenOrdersResponse>, Status> {
        let r = request.into_inner();
        let orders = if r.trader.len() == 20 {
            let mut t = [0u8;20]; t.copy_from_slice(&r.trader);
            self.node.dex_engine.get_open_orders_for_trader(t).await
        } else {
            self.node.dex_engine.get_all_open_orders().await
        };
        let infos: Vec<bie::OrderInfo> = orders.into_iter().map(|o| bie::OrderInfo {
            id: o.id,
            pair: o.pair.symbol(),
            side: format!("{:?}", o.side),
            order_type: format!("{:?}", o.order_type),
            price: o.price.to_string(),
            quantity: o.quantity.to_string(),
            filled_quantity: o.filled_quantity.to_string(),
            status: format!("{:?}", o.status),
            timestamp: o.timestamp,
        }).collect();
        Ok(Response::new(bie::GetOpenOrdersResponse { orders: infos }))
    }

    async fn update_margin(&self, request: Request<bie::UpdateMarginRequest>) -> Result<Response<bie::UpdateMarginResponse>, Status> {
        let r = request.into_inner();
        let mut trader = [0u8;20]; if r.trader.len() == 20 { trader.copy_from_slice(&r.trader); }
        let amount: i128 = r.amount.parse().unwrap_or(0);
        match self.node.dex_engine.update_margin(trader, amount).await {
            Ok(_) => Ok(Response::new(bie::UpdateMarginResponse { success: true, error: String::new() })),
            Err(e) => Ok(Response::new(bie::UpdateMarginResponse { success: false, error: e })),
        }
    }

    async fn open_position(&self, request: Request<bie::OpenPositionRequest>) -> Result<Response<bie::OpenPositionResponse>, Status> {
        let r = request.into_inner();
        let mut trader = [0u8;20]; if r.trader.len() == 20 { trader.copy_from_slice(&r.trader); }
        let side = match r.side.as_str() { "Long" | "long" => crate::derivatives::PositionSide::Long, _ => crate::derivatives::PositionSide::Short };
        let size = r.size.parse().unwrap_or(0);
        let price = r.price.parse().unwrap_or(0);
        match self.node.dex_engine.open_position(trader, r.symbol, side, size, price, r.leverage, r.timestamp).await {
            Ok(id) => Ok(Response::new(bie::OpenPositionResponse { success: true, position_id: id, error: String::new() })),
            Err(e) => Ok(Response::new(bie::OpenPositionResponse { success: false, position_id: 0, error: e })),
        }
    }

    async fn close_position(&self, request: Request<bie::ClosePositionRequest>) -> Result<Response<bie::ClosePositionResponse>, Status> {
        let r = request.into_inner();
        let mut trader = [0u8;20]; if r.trader.len() == 20 { trader.copy_from_slice(&r.trader); }
        let price = r.price.parse().unwrap_or(0);
        match self.node.dex_engine.close_position(trader, r.position_id, price, r.timestamp).await {
            Ok(pnl) => Ok(Response::new(bie::ClosePositionResponse { success: true, realized_pnl: pnl.to_string(), error: String::new() })),
            Err(e) => Ok(Response::new(bie::ClosePositionResponse { success: false, realized_pnl: "0".into(), error: e })),
        }
    }

    async fn get_position(&self, request: Request<bie::GetPositionRequest>) -> Result<Response<bie::GetPositionResponse>, Status> {
        let r = request.into_inner();
        if let Some(pos) = self.node.dex_engine.get_position(r.position_id).await {
            Ok(Response::new(bie::GetPositionResponse { id: pos.id, symbol: pos.symbol, side: format!("{:?}", pos.side), size: pos.size.to_string(), entry_price: pos.entry_price.to_string(), leverage: pos.leverage, unrealized_pnl: pos.unrealized_pnl.to_string(), status: format!("{:?}", pos.status) }))
        } else {
            Err(Status::not_found("position not found"))
        }
    }

    async fn get_margin_account(&self, request: Request<bie::GetMarginAccountRequest>) -> Result<Response<bie::GetMarginAccountResponse>, Status> {
        let r = request.into_inner();
        let mut trader = [0u8;20]; if r.trader.len() == 20 { trader.copy_from_slice(&r.trader); }
        if let Some(ma) = self.node.dex_engine.get_margin_account(trader).await {
            Ok(Response::new(bie::GetMarginAccountResponse { collateral: ma.collateral.to_string(), available_margin: ma.available_margin.to_string(), used_margin: ma.used_margin.to_string(), unrealized_pnl: ma.unrealized_pnl.to_string(), margin_ratio: ma.margin_ratio() }))
        } else {
            Err(Status::not_found("margin account not found"))
        }
    }

    async fn submit_price(&self, request: Request<bie::SubmitPriceRequest>) -> Result<Response<bie::SubmitPriceResponse>, Status> {
        let r = request.into_inner();
        let mut oracle = [0u8;20]; if r.oracle.len() == 20 { oracle.copy_from_slice(&r.oracle); }
        let price = r.price.parse().unwrap_or(0);
        match self.node.dex_engine.submit_price(r.symbol.clone(), price, r.timestamp, oracle, r.signature).await {
            Ok(_) => Ok(Response::new(bie::SubmitPriceResponse { success: true, error: String::new() })),
            Err(e) => Ok(Response::new(bie::SubmitPriceResponse { success: false, error: e })),
        }
    }

    async fn get_price(&self, request: Request<bie::GetPriceRequest>) -> Result<Response<bie::GetPriceResponse>, Status> {
        let r = request.into_inner();
        let price = self.node.dex_engine.get_price(&r.symbol).await.unwrap_or(0);
        Ok(Response::new(bie::GetPriceResponse { price: price.to_string(), symbol: r.symbol, sources: 0, timestamp: 0 }))
    }

    async fn list_positions(&self, request: Request<bie::ListPositionsRequest>) -> Result<Response<bie::ListPositionsResponse>, Status> {
        let r = request.into_inner();
        let mut trader = [0u8;20]; if r.trader.len() == 20 { trader.copy_from_slice(&r.trader); }
        let positions = self.node.dex_engine.get_positions_for_trader(trader).await;
        let list: Vec<bie::GetPositionResponse> = positions.into_iter().map(|pos| bie::GetPositionResponse { id: pos.id, symbol: pos.symbol, side: format!("{:?}", pos.side), size: pos.size.to_string(), entry_price: pos.entry_price.to_string(), leverage: pos.leverage, unrealized_pnl: pos.unrealized_pnl.to_string(), status: format!("{:?}", pos.status) }).collect();
        Ok(Response::new(bie::ListPositionsResponse { positions: list }))
    }

    async fn submit_operation(&self, request: Request<bie::SubmitOpRequest>) -> Result<Response<bie::SubmitOpResponse>, Status> {
        let r = request.into_inner();
        let op = match r.op_type.as_str() {
            "CreateOffer" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let base = r.args.get("base").cloned().unwrap_or_default();
                let quote = r.args.get("quote").cloned().unwrap_or_default();
                let side = r.args.get("side").cloned().unwrap_or("Buy".into());
                let order_type = r.args.get("order_type").cloned().unwrap_or("Limit".into());
                let price = parse_u128(r.args.get("price"));
                let quantity = parse_u128(r.args.get("quantity"));
                let timestamp = parse_u64(r.args.get("timestamp"));
                let nonce = parse_u64(r.args.get("nonce"));
                Operation::CreateOffer { trader, base, quote, side, order_type, price, quantity, timestamp, nonce }
            }
            "CancelOffer" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let order_id = parse_u64(r.args.get("order_id"));
                Operation::CancelOffer { trader, order_id }
            }
            "UpdateMargin" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let amount = parse_i128(r.args.get("amount"));
                Operation::UpdateMargin { trader, amount }
            }
            "OpenPosition" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let symbol = r.args.get("symbol").cloned().unwrap_or_default();
                let side = r.args.get("side").cloned().unwrap_or("Long".into());
                let size = parse_u128(r.args.get("size"));
                let price = parse_u128(r.args.get("price"));
                let leverage = parse_u32(r.args.get("leverage"));
                let timestamp = parse_u64(r.args.get("timestamp"));
                Operation::OpenPosition { trader, symbol, side, size, price, leverage, timestamp }
            }
            "ClosePosition" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let position_id = parse_u64(r.args.get("position_id"));
                let price = parse_u128(r.args.get("price"));
                let timestamp = parse_u64(r.args.get("timestamp"));
                Operation::ClosePosition { trader, position_id, price, timestamp }
            }
            "Transfer" => {
                let from = parse_addr(r.args.get("from"))?;
                let to = parse_addr(r.args.get("to"))?;
                let amount = parse_u128(r.args.get("amount"));
                Operation::Transfer { from, to, amount }
            }
            "TransferAsset" => {
                let from = parse_addr(r.args.get("from"))?;
                let to = parse_addr(r.args.get("to"))?;
                let asset = r.args.get("asset").cloned().unwrap_or_default();
                let amount = parse_u128(r.args.get("amount"));
                Operation::TransferAsset { from, to, asset, amount }
            }
            "CreateVault" => {
                let vault_id = parse_u128(r.args.get("vault_id"));
                let leader = parse_addr(r.args.get("leader"))?;
                let name = r.args.get("name").cloned().unwrap_or_default();
                Operation::CreateVault { vault_id, leader, name }
            }
            "DepositVault" => {
                let user = parse_addr(r.args.get("user"))?;
                let vault_id = parse_u128(r.args.get("vault_id"));
                let amount_usdc = parse_u128(r.args.get("amount"));
                Operation::DepositVault { user, vault_id, amount_usdc }
            }
            "WithdrawVault" => {
                let user = parse_addr(r.args.get("user"))?;
                let vault_id = parse_u128(r.args.get("vault_id"));
                let burn_shares = parse_u128(r.args.get("shares"));
                Operation::WithdrawVault { user, vault_id, burn_shares }
            }
            _ => return Err(Status::invalid_argument("unknown op_type")),
        };
        
        tracing::info!("📥 SubmitOperation received: {:?}", op);
        self.node.op_mempool.write().await.push_dedup(op.clone());
        let queue_size = self.node.op_mempool.read().await.ops.len();
        tracing::info!("📊 OpMempool size after push: {}", queue_size);
        self.node.network.broadcast_operation(crate::network::bie::SubmitOpRequest { op_type: r.op_type.clone(), args: r.args.clone() }).await;
        Ok(Response::new(bie::SubmitOpResponse { accepted: true }))
    }

    async fn broadcast_operation(&self, request: Request<bie::SubmitOpRequest>) -> Result<Response<bie::SubmitOpResponse>, Status> {
        let r = request.into_inner();
        let op = match r.op_type.as_str() {
            "CreateOffer" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let base = r.args.get("base").cloned().unwrap_or_default();
                let quote = r.args.get("quote").cloned().unwrap_or_default();
                let side = r.args.get("side").cloned().unwrap_or("Buy".into());
                let order_type = r.args.get("order_type").cloned().unwrap_or("Limit".into());
                let price = parse_u128(r.args.get("price"));
                let quantity = parse_u128(r.args.get("quantity"));
                let timestamp = parse_u64(r.args.get("timestamp"));
                let nonce = parse_u64(r.args.get("nonce"));
                Operation::CreateOffer { trader, base, quote, side, order_type, price, quantity, timestamp, nonce }
            }
            "CancelOffer" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let order_id = parse_u64(r.args.get("order_id"));
                Operation::CancelOffer { trader, order_id }
            }
            "UpdateMargin" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let amount = parse_i128(r.args.get("amount"));
                Operation::UpdateMargin { trader, amount }
            }
            "OpenPosition" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let symbol = r.args.get("symbol").cloned().unwrap_or_default();
                let side = r.args.get("side").cloned().unwrap_or("Long".into());
                let size = parse_u128(r.args.get("size"));
                let price = parse_u128(r.args.get("price"));
                let leverage = parse_u32(r.args.get("leverage"));
                let timestamp = parse_u64(r.args.get("timestamp"));
                Operation::OpenPosition { trader, symbol, side, size, price, leverage, timestamp }
            }
            "ClosePosition" => {
                let trader = parse_addr(r.args.get("trader"))?;
                let position_id = parse_u64(r.args.get("position_id"));
                let price = parse_u128(r.args.get("price"));
                let timestamp = parse_u64(r.args.get("timestamp"));
                Operation::ClosePosition { trader, position_id, price, timestamp }
            }
            "Transfer" => {
                let from = parse_addr(r.args.get("from"))?;
                let to = parse_addr(r.args.get("to"))?;
                let amount = parse_u128(r.args.get("amount"));
                Operation::Transfer { from, to, amount }
            }
            "TransferAsset" => {
                let from = parse_addr(r.args.get("from"))?;
                let to = parse_addr(r.args.get("to"))?;
                let asset = r.args.get("asset").cloned().unwrap_or_default();
                let amount = parse_u128(r.args.get("amount"));
                Operation::TransferAsset { from, to, asset, amount }
            }
            "CreateVault" => {
                let vault_id = parse_u128(r.args.get("vault_id"));
                let leader = parse_addr(r.args.get("leader"))?;
                let name = r.args.get("name").cloned().unwrap_or_default();
                Operation::CreateVault { vault_id, leader, name }
            }
            "DepositVault" => {
                let user = parse_addr(r.args.get("user"))?;
                let vault_id = parse_u128(r.args.get("vault_id"));
                let amount_usdc = parse_u128(r.args.get("amount"));
                Operation::DepositVault { user, vault_id, amount_usdc }
            }
            "WithdrawVault" => {
                let user = parse_addr(r.args.get("user"))?;
                let vault_id = parse_u128(r.args.get("vault_id"));
                let burn_shares = parse_u128(r.args.get("shares"));
                Operation::WithdrawVault { user, vault_id, burn_shares }
            }
            _ => return Err(Status::invalid_argument("unknown op_type")),
        };
        self.node.op_mempool.write().await.push_dedup(op);
        Ok(Response::new(bie::SubmitOpResponse { accepted: true }))
    }

    async fn read_only_call(&self, _request: Request<bie::ReadOnlyCallRequest>) -> Result<Response<bie::ReadOnlyCallResponse>, Status> {
        Ok(Response::new(bie::ReadOnlyCallResponse { output: vec![] }))
    }

    

    async fn query_transaction_by_hash(&self, _request: Request<bie::QueryTxByHashRequest>) -> Result<Response<bie::QueryTxByHashResponse>, Status> {
        Err(Status::not_found("transaction not found"))
    }

    async fn list_transactions_by_block(&self, _request: Request<bie::ListTxByBlockRequest>) -> Result<Response<bie::ListTxByBlockResponse>, Status> {
        Ok(Response::new(bie::ListTxByBlockResponse { transactions: vec![] }))
    }

    async fn query_receipt_by_hash(&self, _request: Request<bie::QueryReceiptByHashRequest>) -> Result<Response<bie::QueryReceiptByHashResponse>, Status> {
        Err(Status::not_found("receipt not found"))
    }

    async fn get_latest_height(&self, _request: Request<bie::GetLatestHeightRequest>) -> Result<Response<bie::GetLatestHeightResponse>, Status> {
        let height = self.node.bft_consensus.get_current_height().await;
        Ok(Response::new(bie::GetLatestHeightResponse { height }))
    }

    async fn get_network_stats(&self, _request: Request<bie::GetNetworkStatsRequest>) -> Result<Response<bie::GetNetworkStatsResponse>, Status> {
        use crate::storage::staking_store::*;
        
        // 从数据库获取统计信息
        match self.node.database.get_network_stats() {
            Ok(stats) => {
                Ok(Response::new(bie::GetNetworkStatsResponse {
                    accounting_nodes: stats.accounting_nodes as u32,
                    max_accounting_nodes: stats.max_accounting_nodes as u32,
                    ecosystem_nodes: stats.ecosystem_nodes as u32,
                    max_ecosystem_nodes: stats.max_ecosystem_nodes as u32,
                    candidate_ecosystem_nodes: stats.candidate_ecosystem_nodes as u32,
                    max_candidate_ecosystem_nodes: stats.max_candidate_ecosystem_nodes as u32,
                    total_distributed_rewards: stats.total_distributed_rewards.to_string(),
                    total_supply: stats.total_supply.to_string(),
                    block_reward: stats.block_reward.to_string(),
                    remaining_supply: stats.remaining_supply.to_string(),
                }))
            }
            Err(e) => {
                tracing::error!("Failed to get network stats: {:?}", e);
                // 返回默认值
                Ok(Response::new(bie::GetNetworkStatsResponse {
                    accounting_nodes: 0,
                    max_accounting_nodes: MAX_ACCOUNTING_NODES as u32,
                    ecosystem_nodes: 0,
                    max_ecosystem_nodes: MAX_ECOSYSTEM_NODES as u32,
                    candidate_ecosystem_nodes: 0,
                    max_candidate_ecosystem_nodes: MAX_CANDIDATE_ECOSYSTEM_NODES as u32,
                    total_distributed_rewards: "0".to_string(),
                    total_supply: TOTAL_SUPPLY.to_string(),
                    block_reward: BLOCK_REWARD.to_string(),
                    remaining_supply: TOTAL_SUPPLY.to_string(),
                }))
            }
        }
    }
}

fn parse_addr(opt: Option<&String>) -> Result<[u8;20], Status> {
    let s = opt.ok_or_else(|| Status::invalid_argument("missing addr"))?;
    let mut out = [0u8;20];
    let b = hex::decode(s.trim_start_matches("0x")).map_err(|_| Status::invalid_argument("bad addr"))?;
    if b.len() != 20 { return Err(Status::invalid_argument("bad addr len")); }
    out.copy_from_slice(&b);
    Ok(out)
}

fn parse_u128(opt: Option<&String>) -> u128 { opt.and_then(|v| v.parse::<u128>().ok()).unwrap_or(0) }
fn parse_i128(opt: Option<&String>) -> i128 { opt.and_then(|v| v.parse::<i128>().ok()).unwrap_or(0) }
fn parse_u64(opt: Option<&String>) -> u64 { opt.and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) }
fn parse_u32(opt: Option<&String>) -> u32 { opt.and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) }

fn to20(b: &[u8]) -> Result<[u8;20], Status> {
    let mut out = [0u8;20];
    if b.len() != 20 { return Err(Status::invalid_argument("len != 20")); }
    out.copy_from_slice(b);
    Ok(out)
}

fn to32(b: &[u8]) -> Result<[u8;32], Status> {
    let mut out = [0u8;32];
    if b.len() != 32 { return Err(Status::invalid_argument("len != 32")); }
    out.copy_from_slice(b);
    Ok(out)
}
