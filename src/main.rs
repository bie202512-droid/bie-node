use tokio::sync::mpsc;
use tokio::time::Duration;
use tracing::{info, warn, Level};
use std::sync::Arc;

mod mpt;
mod evm;
mod consensus;
mod bft_consensus;
mod mempool;
mod rpc;
mod events;
mod network;
mod account;
mod state_machine;
mod orderbook;
mod derivatives;
mod oracle;
mod dex;
mod genesis;
mod executor;
mod vaults;
mod storage;

#[derive(Clone)]
pub struct NodeConfig {
    pub network_id: u64,
}

#[derive(Clone)]
pub struct NodeState {
    pub height: u64,
}

#[derive(Clone)]
pub struct Node {
    cfg: NodeConfig,
    pub state: NodeState,
    storage: mpt::MptStore,
    engine: evm::EvmEngine,
    mempool: mempool::Mempool,
}

pub struct BftNode {
    cfg: NodeConfig,
    pub state: NodeState,
    storage: mpt::MptStore,
    engine: evm::EvmEngine,
    bft_consensus: Arc<bft_consensus::BftConsensus>,
    mempool: Arc<tokio::sync::RwLock<mempool::Mempool>>, 
    network: Arc<network::P2PNetwork>,
    pub account_manager: Arc<account::AccountManager>,
    pub dex_engine: Arc<dex::DexEngine>,
    pub op_mempool: Arc<tokio::sync::RwLock<mempool::OpMempool>>,
    pub executor: Arc<executor::Executor>,
    pub database: Arc<storage::Database>,
}

impl Node {
    pub fn new(cfg: NodeConfig) -> Self {
        let storage = mpt::MptStore::open("bie-state");
        let engine = evm::EvmEngine::new();
        let mempool = mempool::Mempool::new();
        Self {
            cfg,
            state: NodeState { height: 0 },
            storage,
            engine,
            mempool,
        }
    }
}

impl BftNode {
    pub fn new(cfg: NodeConfig, node_address: [u8; 20], bootstrap_nodes: Vec<String>, state_path: String) -> Self {
        let storage = mpt::MptStore::open(&state_path);
        let engine = evm::EvmEngine::new();
        let mempool = Arc::new(tokio::sync::RwLock::new(mempool::Mempool::new()));
        
        // 初始化 RocksDB
        let db_path = format!("{}/rocksdb", state_path);
        info!("📂 Opening RocksDB at: {}", db_path);
        let database = Arc::new(
            storage::Database::open(&db_path)
                .expect("Failed to open RocksDB")
        );
        
        // 恢复区块高度
        let latest_height = database.get_latest_height()
            .expect("Failed to get latest height");
        info!("🔄 Restored blockchain height: {}", latest_height);
        
        // 预热账户缓存（可选：从数据库加载所有账户到内存）
        // 这里我们采用懒加载策略，只在需要时从数据库读取
        
        // 生成签名密钥
        use k256::ecdsa::SigningKey;
        let signing_key = SigningKey::random(&mut rand::thread_rng());
        
        let bft_consensus = Arc::new(bft_consensus::BftConsensus::new(node_address, signing_key));
        
        // 创建网络消息通道
        let (network_tx, _network_rx) = mpsc::unbounded_channel();
        
        let network = Arc::new(network::P2PNetwork::new(
            node_address,
            bootstrap_nodes,
            network_tx,
        ));
        
        let account_manager = Arc::new(account::AccountManager::new(storage.clone()));
        let dex_engine = Arc::new(dex::DexEngine::new(vec![]));
        let op_mempool = Arc::new(tokio::sync::RwLock::new(mempool::OpMempool::new()));
        let executor = Arc::new(executor::Executor::with_database(
            account_manager.clone(),
            dex_engine.clone(),
            database.clone(),
        ));

        Self {
            cfg,
            state: NodeState { height: latest_height },
            storage,
            engine,
            bft_consensus,
            mempool,
            network,
            account_manager,
            dex_engine,
            op_mempool,
            executor,
            database,
        }
    }
    
    pub async fn start(self) {
        let node_arc = Arc::new(self);

        // 启动P2P网络
        let p2p_clone = node_arc.network.clone();
        tokio::spawn(async move {
            p2p_clone.start().await;
        });

        // 启动RPC服务器
        let (tx, mut rx) = mpsc::channel(1024);
        let rpc_server = rpc::RpcServer::new(node_arc.clone(), tx);
        let events_tx = rpc_server.event_tx();
        tokio::spawn(async move { rpc_server.run().await });

        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(
            crate::bft_consensus::BLOCK_TIME_MS,
        ));

        let consensus = node_arc.bft_consensus.clone();
        let mempool = node_arc.mempool.clone();
        let network = node_arc.network.clone();
        let engine = node_arc.engine.clone();
        let storage = node_arc.storage.clone();
        let account_manager = node_arc.account_manager.clone();
        let events_tx_clone = events_tx.clone();
        let op_mempool = node_arc.op_mempool.clone();
        let dex_engine = node_arc.dex_engine.clone();
        let executor = node_arc.executor.clone();

        info!("Starting BFT consensus loop");
        
        tokio::spawn(async move {
            loop {
                // 接收交易
                while let Ok(t) = rx.try_recv() {
                    mempool.write().await.push(t);
                }
                
                // 检查是否是领导者
                if consensus.is_leader().await {
                    info!("I am the leader, proposing block");
                    
                    // 提出区块提案
                    let mempool_guard = mempool.read().await;
                    if let Some(proposal) = consensus.propose_block(&mempool_guard).await {
                        drop(mempool_guard);
                        
                        // 广播提案
                        network.broadcast_proposal(&proposal).await;
                        
                        // 自身处理提案并投票
                        if let Some(vote) = consensus.handle_proposal(proposal.clone()).await {
                            network.broadcast_vote(&vote).await;
                        }
                        
                        // 检查是否启用自动提交模式（强制出块）
                        let auto_commit = std::env::var("DEV_AUTO_COMMIT")
                            .ok()
                            .and_then(|v| v.parse::<i32>().ok())
                            .unwrap_or(0) == 1;
                        
                        let can_commit = if auto_commit {
                            // 强制出块模式：直接跳过法定人数检查
                            info!("🚀 Auto-commit mode enabled, force committing block");
                            true
                        } else {
                            // 正常模式：等待法定人数
                            let start = std::time::Instant::now();
                            let timeout = Duration::from_millis(bft_consensus::BLOCK_TIME_MS);
                            while !consensus.has_prepare_quorum(proposal.block_hash).await {
                                if start.elapsed() > timeout {
                                    consensus.trigger_view_change().await;
                                    break;
                                }
                                tokio::time::sleep(Duration::from_millis(20)).await;
                            }
                            consensus.has_prepare_quorum(proposal.block_hash).await
                        };
                        
                        if can_commit {
                            // 进入PreCommit
                            if let Some(vote) = consensus.advance_to_precommit(proposal.block_hash).await {
                                network.broadcast_vote(&vote).await;
                            }
                            
                            if !auto_commit {
                                // 正常模式：等待PreCommit与Commit法定人数
                                let timeout = Duration::from_millis(bft_consensus::BLOCK_TIME_MS);
                                let start2 = std::time::Instant::now();
                                while !consensus.has_precommit_quorum(proposal.block_hash).await {
                                    if start2.elapsed() > timeout { break; }
                                    tokio::time::sleep(Duration::from_millis(20)).await;
                                }
                                let start3 = std::time::Instant::now();
                                while !consensus.has_commit_quorum(proposal.block_hash).await {
                                    if start3.elapsed() > timeout { break; }
                                    tokio::time::sleep(Duration::from_millis(20)).await;
                                }
                            }
                            
                            if let Some(block) = consensus.commit_block().await {
                                let height = consensus.get_current_height().await - 1;
                                info!("📦 Block committed at height {}", height);
                                
                                // 🔥 关键：使用新的Executor处理区块
                                let exec_result = executor.process_block(block.clone()).await;
                                
                                if exec_result.success {
                                    info!("✅ Block execution successful! State root: {}", 
                                        hex::encode(exec_result.state_root));
                                } else {
                                    warn!("⚠️  Block execution had errors");
                                }
                                
                                // 发送事件
                                let block_event = rpc::bie::Event {
                                    r#type: "block_confirmed".into(),
                                    address: vec![],
                                    topics: vec![],
                                    data: vec![],
                                    height: consensus.get_current_height().await,
                                    block_hash: format!("0x{}", hex::encode(exec_result.state_root)),
                                    proposer: String::new(),
                                };
                                let _ = events_tx_clone.send(block_event);
                                
                                // 清空内存池
                                mempool.write().await.clear();
                                
                                // 执行原生操作批次（每个区块周期）
                                let ops = op_mempool.write().await.drain();
                                crate::state_machine::apply_batch(ops, &account_manager, &dex_engine).await;
                            }
                        }
                    }
                } else {
                    // 非领导者，等待提案
                    tokio::time::sleep(Duration::from_millis(bft_consensus::BLOCK_TIME_MS)).await;
                }
                
                // 区块间隔
                tokio::time::sleep(Duration::from_millis(bft_consensus::BLOCK_TIME_MS / 4)).await;
            }
        });
        
        // 保持主线程运行
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            info!("Node running. Height: {}, Peers: {}", 
                node_arc.bft_consensus.get_current_height().await,
                node_arc.network.peer_count());
        }
    }
    
    fn clone_for_rpc(&self) -> Node {
        Node {
            cfg: self.cfg.clone(),
            state: self.state.clone(),
            storage: self.storage.clone(),
            engine: self.engine.clone(),
            mempool: mempool::Mempool::new(),
        }
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_max_level(Level::INFO)
        .with_env_filter("info")
        .init();
    
    info!("BIE BFT Node starting");
    
    // 从环境变量读取配置
    let node_number = std::env::var("NODE_NUMBER")
        .unwrap_or_else(|_| "1".to_string())
        .parse::<u8>()
        .unwrap_or(1);
    
    let mut node_address = [0u8; 20];
    node_address[0] = 1; // 节点类型标识
    node_address[19] = node_number;
    
    let bootstrap_nodes = std::env::var("BOOTSTRAP_NODES")
        .unwrap_or_else(|_| String::new())
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    
    let grpc_port = std::env::var("GRPC_PORT")
        .unwrap_or_else(|_| "50051".to_string())
        .parse::<u16>()
        .unwrap_or(50051);
    let state_path = std::env::var("STATE_PATH").unwrap_or_else(|_| format!("bie-state-{}", grpc_port));
    
    info!("Node configuration:");
    info!("  Node number: {}", node_number);
    info!("  Node address: {}", hex::encode(node_address));
    info!("  GRPC port: {}", grpc_port);
    info!("  Bootstrap nodes: {:?}", bootstrap_nodes);
    info!("  State path: {}", state_path);
    
    let node = BftNode::new(
        NodeConfig { network_id: 1342 },
        node_address,
        bootstrap_nodes,
        state_path.clone(),
    );
    
    // 🌱 初始化Genesis状态
    let genesis_path = std::env::var("GENESIS_PATH")
        .unwrap_or_else(|_| "genesis.json".to_string());
    
    if std::path::Path::new(&genesis_path).exists() {
        info!("📄 Loading Genesis from: {}", genesis_path);
        match genesis::GenesisConfig::load_from_file(&genesis_path) {
            Ok(genesis) => {
                if let Err(e) = genesis.apply(&node.account_manager).await {
                    warn!("⚠️  Genesis application failed: {}", e);
                } else {
                    info!("✅ Genesis state initialized successfully!");
                }
            }
            Err(e) => {
                warn!("⚠️  Failed to load genesis: {}", e);
                info!("💡 Creating default DevNet genesis...");
                let default_genesis = genesis::GenesisConfig::default_devnet();
                if let Err(e) = default_genesis.apply(&node.account_manager).await {
                    warn!("⚠️  Default genesis application failed: {}", e);
                }
            }
        }
    } else {
        info!("💡 No genesis.json found, creating default DevNet genesis...");
        let default_genesis = genesis::GenesisConfig::default_devnet();
        
        // 保存默认Genesis到文件
        if let Err(e) = default_genesis.save_to_file(&genesis_path) {
            warn!("⚠️  Failed to save genesis: {}", e);
        } else {
            info!("📄 Default genesis saved to: {}", genesis_path);
        }
        
        if let Err(e) = default_genesis.apply(&node.account_manager).await {
            warn!("⚠️  Genesis application failed: {}", e);
        }
    }
    
    node.start().await;
}
