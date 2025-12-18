use crate::orderbook::{OrderBook, Order, Trade, TradingPair, OrderSide, OrderType};
use crate::derivatives::{DerivativesEngine, PositionSide, Position, MarginAccount};
use crate::oracle::OracleManager;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// DEX引擎 - 整合订单簿、衍生品和预言机
pub struct DexEngine {
    // 订单簿：pair_symbol -> OrderBook
    orderbooks: Arc<RwLock<HashMap<String, OrderBook>>>,
    
    // 衍生品引擎
    derivatives: Arc<RwLock<DerivativesEngine>>,
    
    // 预言机管理器
    oracle: Arc<RwLock<OracleManager>>,
}

impl DexEngine {
    pub fn new(trusted_oracles: Vec<[u8; 20]>) -> Self {
        Self {
            orderbooks: Arc::new(RwLock::new(HashMap::new())),
            derivatives: Arc::new(RwLock::new(DerivativesEngine::new())),
            oracle: Arc::new(RwLock::new(OracleManager::new(trusted_oracles, 2))),
        }
    }
    
    /// 获取或创建订单簿
    pub async fn get_or_create_orderbook(&self, pair: TradingPair) -> OrderBook {
        let mut orderbooks = self.orderbooks.write().await;
        orderbooks.entry(pair.symbol())
            .or_insert_with(|| OrderBook::new(pair.clone()))
            .clone()
    }
    
    /// 创建订单
    pub async fn create_order(
        &self,
        trader: [u8; 20],
        pair: TradingPair,
        side: OrderSide,
        order_type: OrderType,
        price: u128,
        quantity: u128,
        timestamp: u64,
        nonce: u64,
    ) -> Result<(u64, Vec<Trade>), String> {
        let mut orderbooks = self.orderbooks.write().await;
        let orderbook = orderbooks.entry(pair.symbol())
            .or_insert_with(|| OrderBook::new(pair.clone()));
        
        orderbook.create_order(trader, side, order_type, price, quantity, timestamp, nonce)
    }
    
    /// 取消订单
    pub async fn cancel_order(
        &self,
        pair: &TradingPair,
        order_id: u64,
        trader: [u8; 20],
    ) -> Result<Order, String> {
        let mut orderbooks = self.orderbooks.write().await;
        let orderbook = orderbooks.get_mut(&pair.symbol())
            .ok_or("Order book not found")?;
        
        orderbook.cancel_order(order_id, trader)
    }

    /// 按订单ID取消（无需提供交易对）
    pub async fn cancel_order_by_id(
        &self,
        order_id: u64,
        trader: [u8; 20],
    ) -> Result<(Order, String), String> {
        let mut orderbooks = self.orderbooks.write().await;
        for (sym, ob) in orderbooks.iter_mut() {
            if let Ok(order) = ob.cancel_order(order_id, trader) {
                return Ok((order, sym.clone()));
            }
        }
        Err("Order not found".into())
    }
    
    /// 获取订单簿深度
    pub async fn get_orderbook_depth(
        &self,
        pair: &TradingPair,
        levels: usize,
    ) -> Option<(Vec<(u128, u128)>, Vec<(u128, u128)>)> {
        let orderbooks = self.orderbooks.read().await;
        orderbooks.get(&pair.symbol())
            .map(|ob| ob.get_depth(levels))
    }
    
    /// 获取最近成交
    pub async fn get_recent_trades(
        &self,
        pair: &TradingPair,
        limit: usize,
    ) -> Vec<Trade> {
        let orderbooks = self.orderbooks.read().await;
        orderbooks.get(&pair.symbol())
            .map(|ob| ob.get_recent_trades(limit))
            .unwrap_or_default()
    }

    /// 列出某交易者的所有未成交订单（跨交易对）
    pub async fn get_open_orders_for_trader(&self, trader: [u8;20]) -> Vec<Order> {
        let orderbooks = self.orderbooks.read().await;
        let mut out = Vec::new();
        for ob in orderbooks.values() {
            let mut v = ob.get_open_orders(Some(trader));
            out.append(&mut v);
        }
        out
    }

    /// 列出所有未成交订单（不建议大规模使用，仅用于浏览）
    pub async fn get_all_open_orders(&self) -> Vec<Order> {
        let orderbooks = self.orderbooks.read().await;
        let mut out = Vec::new();
        for ob in orderbooks.values() {
            let mut v = ob.get_open_orders(None);
            out.append(&mut v);
        }
        out
    }
    
    /// 更新保证金
    pub async fn update_margin(
        &self,
        trader: [u8; 20],
        amount: i128,
    ) -> Result<(), String> {
        let mut derivatives = self.derivatives.write().await;
        derivatives.update_margin(trader, amount)
    }
    
    /// 开仓
    pub async fn open_position(
        &self,
        trader: [u8; 20],
        symbol: String,
        side: PositionSide,
        size: u128,
        price: u128,
        leverage: u32,
        timestamp: u64,
    ) -> Result<u64, String> {
        let mut derivatives = self.derivatives.write().await;
        derivatives.open_position(trader, symbol, side, size, price, leverage, timestamp)
    }
    
    /// 平仓
    pub async fn close_position(
        &self,
        trader: [u8; 20],
        position_id: u64,
        price: u128,
        timestamp: u64,
    ) -> Result<i128, String> {
        let mut derivatives = self.derivatives.write().await;
        derivatives.close_position(trader, position_id, price, timestamp)
    }
    
    /// 提交价格
    pub async fn submit_price(
        &self,
        symbol: String,
        price: u128,
        timestamp: u64,
        oracle: [u8; 20],
        signature: Vec<u8>,
    ) -> Result<(), String> {
        let mut oracle_mgr = self.oracle.write().await;
        oracle_mgr.submit_price(symbol, price, timestamp, oracle, signature)
    }
    
    /// 获取价格
    pub async fn get_price(&self, symbol: &str) -> Option<u128> {
        let oracle = self.oracle.read().await;
        oracle.get_price(symbol)
    }
    
    /// 执行清算检查和清算
    pub async fn process_liquidations(&self, timestamp: u64) -> Vec<u64> {
        let mut derivatives = self.derivatives.write().await;
        let oracle = self.oracle.read().await;
        
        let prices = oracle.get_all_prices();
        
        // 更新未实现盈亏
        derivatives.update_all_unrealized_pnl(&prices);
        
        // 获取需要清算的仓位
        let liquidatable = derivatives.get_liquidatable_positions(&prices);
        
        // 执行清算
        let mut liquidated = Vec::new();
        for position_id in liquidatable {
            if let Ok(()) = derivatives.liquidate_position(position_id, 0, timestamp) {
                liquidated.push(position_id);
            }
        }
        
        liquidated
    }

    /// 手动清算指定仓位
    pub async fn liquidate_position(&self, position_id: u64, price: u128, timestamp: u64) -> Result<(), String> {
        let mut derivatives = self.derivatives.write().await;
        derivatives.liquidate_position(position_id, price, timestamp)
    }

    /// 获取仓位
    pub async fn get_position(&self, position_id: u64) -> Option<Position> {
        let derivatives = self.derivatives.read().await;
        derivatives.get_position(position_id)
    }

    /// 获取某交易者的所有持仓
    pub async fn get_positions_for_trader(&self, trader: [u8; 20]) -> Vec<Position> {
        let derivatives = self.derivatives.read().await;
        derivatives.get_positions_for_trader(trader)
    }

    /// 获取保证金账户
    pub async fn get_margin_account(&self, trader: [u8; 20]) -> Option<MarginAccount> {
        let derivatives = self.derivatives.read().await;
        derivatives.get_margin_account(trader)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[tokio::test]
    async fn test_dex_create_order() {
        let dex = DexEngine::new(vec![]);
        let pair = TradingPair::new("BTC", "USDT");
        let trader = [1u8; 20];
        
        let (order_id, trades) = dex.create_order(
            trader,
            pair,
            OrderSide::Buy,
            OrderType::Limit,
            50000,
            1,
            1000,
            1,
        ).await.unwrap();
        
        assert!(order_id > 0);
        assert_eq!(trades.len(), 0);  // 没有匹配
    }
    
    #[tokio::test]
    async fn test_dex_derivatives() {
        let dex = DexEngine::new(vec![]);
        let trader = [1u8; 20];
        
        // 存入足够的保证金
        dex.update_margin(trader, 10_000_000_000_000).await.unwrap();  // 10000 scaled
        
        // 开多仓
        let position_id = dex.open_position(
            trader,
            "BTC-PERP".to_string(),
            PositionSide::Long,
            1_000_000,
            50_000_000_000,
            10,
            1000,
        ).await.unwrap();
        
        assert!(position_id > 0);
    }
    
    #[tokio::test]
    async fn test_dex_oracle() {
        let oracle1 = [1u8; 20];
        let oracle2 = [2u8; 20];
        
        let dex = DexEngine::new(vec![oracle1, oracle2]);
        
        // 提交第一个价格
        let _ = dex.submit_price(
            "BTC-USD".to_string(),
            50000,
            1000,
            oracle1,
            vec![],
        ).await;
        
        // 提交第二个价格（现在应该成功聚合）
        dex.submit_price(
            "BTC-USD".to_string(),
            50100,
            1000,
            oracle2,
            vec![],
        ).await.unwrap();
        
        // 获取价格
        let price = dex.get_price("BTC-USD").await;
        assert_eq!(price, Some(50050));  // 中位数
    }
}

