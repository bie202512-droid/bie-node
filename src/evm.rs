use crate::mpt::MptStore;
use revm::primitives::{Address, U256, TransactTo, Bytes, CreateScheme};
use revm::db::InMemoryDB;
use revm::EVM as RevmEvm;
use serde::{Serialize, Deserialize};

#[derive(Clone)]
pub struct EvmEngine {}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transaction {
    pub from: [u8; 20],
    pub to: Option<[u8; 20]>,
    pub input: Vec<u8>,
    pub value: u128,
    pub gas_limit: u64, // Always 0 for BIE network (no gas fees)
    // Additional fields for compatibility
    pub gas: u64,
    pub gas_price: u128,
    pub data: Vec<u8>,
}

impl Default for Transaction {
    fn default() -> Self {
        Self {
            from: [0u8; 20],
            to: None,
            input: vec![],
            value: 0,
            gas_limit: 0,
            gas: 21000,
            gas_price: 0,
            data: vec![],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Block {
    pub height: u64,
    pub timestamp: u64,
    pub previous_hash: [u8; 32],
    pub state_root: [u8; 32],
    pub transactions_root: [u8; 32],
    pub transactions: Vec<Transaction>,
    pub proposer: [u8; 20],
    pub signatures: Vec<Vec<u8>>,
    // Backward compatibility
    #[serde(skip)]
    pub txs: Vec<Transaction>,
}

impl Default for Block {
    fn default() -> Self {
        Self {
            height: 0,
            timestamp: 0,
            previous_hash: [0u8; 32],
            state_root: [0u8; 32],
            transactions_root: [0u8; 32],
            transactions: vec![],
            proposer: [0u8; 20],
            signatures: vec![],
            txs: vec![],
        }
    }
}

impl Block {
    pub fn new(height: u64, transactions: Vec<Transaction>, proposer: [u8; 20]) -> Self {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        
        Self {
            height,
            timestamp,
            previous_hash: [0u8; 32],
            state_root: [0u8; 32],
            transactions_root: [0u8; 32],
            transactions: transactions.clone(),
            proposer,
            signatures: vec![],
            txs: transactions,
        }
    }
}

#[derive(Clone)]
pub struct ExecutionResult {
    pub receipts: Vec<EvmReceipt>,
    pub state_changes: Vec<crate::mpt::StateChange>,
}

#[derive(Clone)]
pub struct EvmReceipt {
    pub success: bool,
    pub gas_used: u64,
    pub logs: Vec<EvmLog>,
}

#[derive(Clone)]
pub struct EvmLog {
    pub address: [u8;20],
    pub topics: Vec<[u8;32]>,
    pub data: Vec<u8>,
}

impl EvmEngine {
    pub fn new() -> Self { Self {} }
    
    /// 执行区块中的所有交易 (注意：此方法主要用于旧版兼容，推荐使用 Executor::process_block)
    pub fn execute_block(&self, block: Block, _store: &MptStore) -> ExecutionResult {
        let mut receipts = Vec::new();
        let changes = Vec::new();
        let mut db = InMemoryDB::default();
        
        // 使用 block.transactions 而不是 block.txs (txs 被 #[serde(skip)] 标记)
        for t in block.transactions.iter() {
            let from = Address::from_slice(&t.from);
            let to_kind = match t.to {
                Some(addr) => TransactTo::Call(Address::from_slice(&addr)),
                None => TransactTo::Create(CreateScheme::Create),
            };
            
            let mut evm = RevmEvm::new();
            evm.database(&mut db);
            evm.env.tx.caller = from;
            evm.env.tx.transact_to = to_kind;
            evm.env.tx.data = Bytes::from(t.input.clone());
            evm.env.tx.gas_limit = u64::MAX; // No gas limit for BIE network
            evm.env.tx.value = U256::from(t.value);
            evm.env.tx.gas_price = U256::ZERO; // Gas price set to 0 - no gas fees
            
            // 配置链ID
            evm.env.cfg.chain_id = 1342; // BIE chain ID
                
            match evm.transact() {
                Ok(res) => {
                    let logs = Vec::new();
                    // Extract logs from state changes
                    for (_addr, _acc) in &res.state {
                        // In a real implementation, we would extract logs from receipts
                        // For now, we create an empty log vector as placeholder
                    }
                    let success = res.result.is_success();
                    // Gas used is always 0 for BIE network
                    let gas_used = 0u64;
                    receipts.push(EvmReceipt { success, gas_used, logs });
                    
                    if success {
                        tracing::debug!("EVM tx executed successfully");
                    } else {
                        tracing::warn!("EVM tx execution failed: {:?}", res.result);
                    }
                }
                Err(e) => {
                    tracing::error!("EVM execution error: {:?}", e);
                    receipts.push(EvmReceipt { success: false, gas_used: 0, logs: vec![] });
                }
            }
        }
        ExecutionResult { receipts, state_changes: changes }
    }
}