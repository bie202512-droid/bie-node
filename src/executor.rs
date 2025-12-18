use crate::account::AccountManager;
use crate::dex::DexEngine;
use crate::evm::{Block, Transaction};
use crate::storage::Database;
use sha3::{Digest, Keccak256};
use std::sync::Arc;
use std::collections::HashMap;
use tracing::{info, warn, error};

/// 交易类型
#[derive(Debug, Clone, PartialEq)]
pub enum TxType {
    Transfer,           // 原生代币BIE转账
    PlaceOrder,         // 下限价单
    CancelOrder,        // 取消订单
    ToggleInsurance,    // 切换保险状态
    TransferAsset,      // 转移资产（USDC, USDT等）
    ContractDeploy,     // 合约部署（to=null, input=bytecode）
    ContractCall,       // 合约调用（to=contract, input=calldata）
    Unknown,
}

/// 执行结果
#[derive(Debug, Clone)]
pub struct ExecutionResult {
    pub state_root: [u8; 32],
    pub gas_used: u64,
    pub success: bool,
    pub logs: Vec<String>,
}

/// 区块执行器 - 将BFT共识与状态执行连接
pub struct Executor {
    account_manager: Arc<AccountManager>,
    dex_engine: Arc<DexEngine>,
    database: Option<Arc<Database>>,
}

impl Executor {
    pub fn new(account_manager: Arc<AccountManager>, dex_engine: Arc<DexEngine>) -> Self {
        Self {
            account_manager,
            dex_engine,
            database: None,
        }
    }

    pub fn with_database(
        account_manager: Arc<AccountManager>,
        dex_engine: Arc<DexEngine>,
        database: Arc<Database>,
    ) -> Self {
        Self {
            account_manager,
            dex_engine,
            database: Some(database),
        }
    }
    
    /// 处理整个区块
    pub async fn process_block(&self, block: Block) -> ExecutionResult {
        info!("📦 Processing block {} with {} transactions", block.height, block.transactions.len());
        
        let mut logs = Vec::new();
        let mut gas_used = 0u64;
        let mut success = true;
        
        // 收集状态变更（用于持久化）
        let mut modified_addresses = std::collections::HashSet::new();
        
        for (idx, tx) in block.transactions.iter().enumerate() {
            // 记录涉及的地址
            modified_addresses.insert(tx.from);
            if let Some(to) = tx.to {
                modified_addresses.insert(to);
            }
            
            match self.execute_transaction(tx).await {
                Ok(log) => {
                    info!("  ✅ Tx #{}: {}", idx, log);
                    logs.push(log);
                    gas_used += 21000; // 基础gas
                }
                Err(err) => {
                    warn!("  ❌ Tx #{} failed: {}", idx, err);
                    logs.push(format!("Error: {}", err));
                    success = false;
                }
            }
        }
        
        // 计算新的状态根
        let state_root = self.compute_state_root().await;
        
        // 如果配置了数据库，持久化区块和状态
        if let Some(db) = &self.database {
            match self.persist_block(&block, &modified_addresses, db).await {
                Ok(_) => {
                    info!("💾 Block {} persisted to RocksDB", block.height);
                    
                    // 🎁 自动分配区块奖励
                    if let Err(e) = db.distribute_block_rewards(block.height) {
                        warn!("⚠️  Failed to distribute block rewards for block {}: {:?}", block.height, e);
                    } else {
                        info!("🎁 Block rewards distributed for block {}", block.height);
                    }
                }
                Err(e) => {
                    error!("❌ Failed to persist block {}: {:?}", block.height, e);
                    success = false;
                }
            }
        }
        
        info!("✅ Block {} processed: state_root={}, gas_used={}", 
            block.height, hex::encode(state_root), gas_used);
        
        ExecutionResult {
            state_root,
            gas_used,
            success,
            logs,
        }
    }

    /// 持久化区块和状态变更到数据库
    async fn persist_block(
        &self,
        block: &Block,
        modified_addresses: &std::collections::HashSet<[u8; 20]>,
        database: &Database,
    ) -> Result<(), String> {
        // 收集状态更新
        let mut state_updates = HashMap::new();
        
        for address in modified_addresses {
            if let Some(account) = self.account_manager.get_account(address).await {
                state_updates.insert(*address, account);
            }
        }
        
        // 准备交易哈希
        let mut transactions = Vec::new();
        for tx in &block.transactions {
            let tx_hash = self.compute_tx_hash(tx);
            transactions.push((tx_hash, tx.clone()));
        }
        
        // 原子提交
        database.commit_block(block, state_updates, transactions)
            .map_err(|e| format!("Database commit failed: {}", e))
    }

    /// 计算交易哈希
    fn compute_tx_hash(&self, tx: &Transaction) -> Vec<u8> {
        let mut hasher = Keccak256::new();
        hasher.update(&tx.from);
        if let Some(to) = tx.to {
            hasher.update(&to);
        }
        hasher.update(&tx.input);
        hasher.update(&tx.gas.to_le_bytes());
        hasher.update(&tx.gas_price.to_le_bytes());
        hasher.finalize().to_vec()
    }
    
    /// 执行单个交易
    async fn execute_transaction(&self, tx: &Transaction) -> Result<String, String> {
        // 零Gas检查：确保发送者有余额（MVP简化版本）
        let sender_balance = self.account_manager.get_balance(&tx.from).await;
        if sender_balance == 0 {
            return Err("Sender has zero balance".to_string());
        }
        
        // 解析交易类型（通过input字段的前4字节函数选择器）
        let tx_type = self.parse_tx_type(tx);
        
        match tx_type {
            TxType::Transfer => self.handle_transfer(tx).await,
            TxType::PlaceOrder => self.handle_place_order(tx).await,
            TxType::CancelOrder => self.handle_cancel_order(tx).await,
            TxType::ToggleInsurance => self.handle_toggle_insurance(tx).await,
            TxType::TransferAsset => self.handle_transfer_asset(tx).await,
            TxType::ContractDeploy => self.handle_contract_deploy(tx).await,
            TxType::ContractCall => self.handle_contract_call(tx).await,
            TxType::Unknown => {
                warn!("Unknown transaction type, input len: {}", tx.input.len());
                Ok("Unknown tx type - skipped".to_string())
            }
        }
    }
    
    /// 解析交易类型（通过input的前4字节或特殊标记）
    fn parse_tx_type(&self, tx: &Transaction) -> TxType {
        // 合约部署：to 为空，input 包含 bytecode
        if tx.to.is_none() && !tx.input.is_empty() {
            return TxType::ContractDeploy;
        }
        
        // 普通转账：input 为空，有 to 地址
        if tx.input.is_empty() && tx.to.is_some() {
            return TxType::Transfer;
        }
        
        if tx.input.len() < 4 {
            return TxType::Unknown;
        }
        
        // 使用函数选择器（前4字节）识别交易类型
        let selector = &tx.input[0..4];
        
        match selector {
            [0x01, 0x00, 0x00, 0x00] => TxType::PlaceOrder,
            [0x02, 0x00, 0x00, 0x00] => TxType::CancelOrder,
            [0x03, 0x00, 0x00, 0x00] => TxType::ToggleInsurance,
            [0x04, 0x00, 0x00, 0x00] => TxType::TransferAsset,
            _ => {
                // 如果有 to 地址且 input 不为空，可能是合约调用
                if tx.to.is_some() {
                    TxType::ContractCall
                } else {
                    TxType::Unknown
                }
            }
        }
    }
    
    /// 处理转账
    async fn handle_transfer(&self, tx: &Transaction) -> Result<String, String> {
        let to = tx.to.as_ref().ok_or("Transfer requires 'to' address")?;
        let amount = decode_u128(&tx.input, 0).unwrap_or(0);
        
        self.account_manager.transfer(&tx.from, to, amount).await?;
        
        Ok(format!("Transfer {} from {:?} to {:?}", amount, tx.from, to))
    }
    
    /// 处理下单
    async fn handle_place_order(&self, tx: &Transaction) -> Result<String, String> {
        // 解码订单数据：input = [selector(4), side(1), price(16), quantity(16), base(32), quote(32)]
        if tx.input.len() < 101 {
            return Err("Invalid PlaceOrder input".to_string());
        }
        
        let side = match tx.input[4] {
            0 => crate::orderbook::OrderSide::Buy,
            1 => crate::orderbook::OrderSide::Sell,
            _ => return Err("Invalid order side".to_string()),
        };
        
        let price = decode_u128(&tx.input, 5)?;
        let quantity = decode_u128(&tx.input, 21)?;
        
        // 解析交易对（简化版：BIE/USDC）
        let base = String::from_utf8_lossy(&tx.input[37..69]).trim_end_matches('\0').to_string();
        let quote = String::from_utf8_lossy(&tx.input[69..101]).trim_end_matches('\0').to_string();
        let pair = crate::orderbook::TradingPair::new(&base, &quote);
        
        // 检查账户是否参与保险
        let account = self.account_manager.get_account(&tx.from).await
            .ok_or("Account not found")?;
        
        let is_insured = account.is_insured;
        
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        
        let nonce = account.nonce;
        
        // 创建订单
        let (order_id, trades) = self.dex_engine.create_order(
            tx.from,
            pair.clone(),
            side.clone(),
            crate::orderbook::OrderType::Limit,
            price,
            quantity,
            timestamp,
            nonce,
        ).await?;
        
        // 处理成交
        if !trades.is_empty() {
            for trade in &trades {
                // 💡 关键MVP功能：保险费用钩子
                let fee_rate = if is_insured { 0.0002 } else { 0.0004 }; // 0.02% vs 0.04%
                let fee = ((trade.price * trade.quantity) as f64 * fee_rate) as u128;
                
                info!("🔥 Trade matched! Order #{}, Price: {}, Quantity: {}", 
                    order_id, trade.price, trade.quantity);
                info!("💰 Fee applied: {} (insured: {}, rate: {:.2}%)", 
                    fee, is_insured, fee_rate * 100.0);
                
                // 扣除交易费用
                if fee > 0 {
                    let trader_balance = self.account_manager.get_balance(&tx.from).await;
                    if trader_balance >= fee as u128 {
                        // 将费用转给零地址（销毁）或费用池
                        let fee_pool = [0xffu8; 20]; // 费用池地址
                        let _ = self.account_manager.transfer(&tx.from, &fee_pool, fee as u128).await;
                    }
                }
            }
        }
        
        Ok(format!(
            "PlaceOrder #{}: {:?} {} @ {} (insured: {}, matched: {})", 
            order_id, side, quantity, price, is_insured, trades.len()
        ))
    }
    
    /// 处理取消订单
    async fn handle_cancel_order(&self, tx: &Transaction) -> Result<String, String> {
        if tx.input.len() < 12 {
            return Err("Invalid CancelOrder input".to_string());
        }
        
        let order_id = decode_u64(&tx.input, 4)?;
        
        let (_order, pair) = self.dex_engine.cancel_order_by_id(order_id, tx.from).await?;
        
        Ok(format!("CancelOrder #{} on {}", order_id, pair))
    }
    
    /// 处理切换保险
    async fn handle_toggle_insurance(&self, tx: &Transaction) -> Result<String, String> {
        let new_status = self.account_manager.toggle_insurance(&tx.from).await?;
        
        Ok(format!("ToggleInsurance: {:?} -> {}", tx.from, new_status))
    }
    
    /// 处理资产转账
    async fn handle_transfer_asset(&self, tx: &Transaction) -> Result<String, String> {
        if tx.input.len() < 68 {
            return Err("Invalid TransferAsset input".to_string());
        }
        
        let to = tx.to.as_ref().ok_or("TransferAsset requires 'to' address")?;
        let amount = decode_u128(&tx.input, 4)?;
        
        // 解析资产名称
        let asset = String::from_utf8_lossy(&tx.input[20..68]).trim_end_matches('\0').to_string();
        
        self.account_manager.transfer_asset(&tx.from, to, &asset, amount).await?;
        
        Ok(format!("TransferAsset {} {} from {:?} to {:?}", amount, asset, tx.from, to))
    }
    
    /// 处理合约部署
    async fn handle_contract_deploy(&self, tx: &Transaction) -> Result<String, String> {
        info!("🚀 Contract deployment from {:?}, bytecode size: {} bytes", 
            hex::encode(&tx.from), tx.input.len());
        
        // 计算合约地址：keccak256(rlp([sender, nonce]))[12:]
        let nonce = self.account_manager.get_nonce(&tx.from).await;
        let contract_address = compute_contract_address(&tx.from, nonce);
        
        info!("📍 Computed contract address: 0x{}", hex::encode(&contract_address));
        
        // 使用 EVM 执行合约部署
        let result = self.execute_evm_deploy(tx, &contract_address).await?;
        
        // 增加发送者的 nonce
        self.account_manager.increment_nonce(&tx.from).await?;
        
        Ok(format!("ContractDeploy: 0x{} (code size: {} bytes)", 
            hex::encode(&contract_address), result.len()))
    }
    
    /// 处理合约调用
    async fn handle_contract_call(&self, tx: &Transaction) -> Result<String, String> {
        let to = tx.to.as_ref().ok_or("ContractCall requires 'to' address")?;
        
        info!("📞 Contract call to 0x{}, input size: {} bytes, value: {}", 
            hex::encode(to), tx.input.len(), tx.value);
        
        // 使用 EVM 执行合约调用
        let result = self.execute_evm_call(tx, to).await?;
        
        // 增加发送者的 nonce
        self.account_manager.increment_nonce(&tx.from).await?;
        
        Ok(format!("ContractCall to 0x{}: success (output: {} bytes)", 
            hex::encode(to), result.len()))
    }
    
    /// 执行 EVM 合约部署
    async fn execute_evm_deploy(&self, tx: &Transaction, contract_address: &[u8; 20]) -> Result<Vec<u8>, String> {
        use revm::primitives::{Address, U256, TransactTo, Bytes, AccountInfo, Bytecode, CreateScheme};
        use revm::db::InMemoryDB;
        use revm::EVM as RevmEvm;
        
        let mut db = InMemoryDB::default();
        
        // 设置发送者账户（余额从 AccountManager 获取）
        let sender_balance = self.account_manager.get_balance(&tx.from).await;
        let sender_info = AccountInfo {
            balance: U256::from(sender_balance),
            nonce: self.account_manager.get_nonce(&tx.from).await,
            code_hash: revm::primitives::KECCAK_EMPTY,
            code: None,
        };
        db.insert_account_info(Address::from_slice(&tx.from), sender_info);
        
        // 创建 EVM 实例
        let mut evm = RevmEvm::new();
        evm.database(&mut db);
        
        // 配置交易
        evm.env.tx.caller = Address::from_slice(&tx.from);
        evm.env.tx.transact_to = TransactTo::Create(CreateScheme::Create);
        evm.env.tx.data = Bytes::from(tx.input.clone());
        evm.env.tx.gas_limit = u64::MAX;
        evm.env.tx.value = U256::from(tx.value);
        evm.env.tx.gas_price = U256::ZERO;
        
        // 配置区块环境
        evm.env.cfg.chain_id = 1342;
        evm.env.block.number = U256::from(0);
        evm.env.block.timestamp = U256::from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        );
        
        // 执行交易
        let result = evm.transact().map_err(|e| format!("EVM execution failed: {:?}", e))?;
        
        if !result.result.is_success() {
            return Err(format!("Contract deployment failed: {:?}", result.result));
        }
        
        // 获取部署的合约代码
        let deployed_code = match &result.result {
            revm::primitives::ExecutionResult::Success { output, .. } => {
                match output {
                    revm::primitives::Output::Create(bytes, _) => bytes.to_vec(),
                    _ => vec![],
                }
            }
            _ => vec![],
        };
        
        info!("✅ Contract deployed successfully, code size: {} bytes", deployed_code.len());
        
        // 保存合约代码到存储
        if !deployed_code.is_empty() {
            if let Some(db) = &self.database {
                db.store_contract_code(contract_address, &deployed_code)
                    .map_err(|e| format!("Failed to store contract code: {:?}", e))?;
                info!("💾 Contract code stored at 0x{}", hex::encode(contract_address));
            }
            
            // 在 AccountManager 中创建合约账户
            self.account_manager.create_contract_account(contract_address, &deployed_code).await?;
        }
        
        Ok(deployed_code)
    }
    
    /// 执行 EVM 合约调用
    async fn execute_evm_call(&self, tx: &Transaction, to: &[u8; 20]) -> Result<Vec<u8>, String> {
        use revm::primitives::{Address, U256, TransactTo, Bytes, AccountInfo, Bytecode};
        use revm::db::InMemoryDB;
        use revm::EVM as RevmEvm;
        
        let mut db = InMemoryDB::default();
        
        // 设置发送者账户
        let sender_balance = self.account_manager.get_balance(&tx.from).await;
        let sender_info = AccountInfo {
            balance: U256::from(sender_balance),
            nonce: self.account_manager.get_nonce(&tx.from).await,
            code_hash: revm::primitives::KECCAK_EMPTY,
            code: None,
        };
        db.insert_account_info(Address::from_slice(&tx.from), sender_info);
        
        // 加载合约代码
        let contract_code = if let Some(db_ref) = &self.database {
            db_ref.get_contract_code(to).unwrap_or_default()
        } else {
            self.account_manager.get_contract_code(to).await.unwrap_or_default()
        };
        
        if contract_code.is_empty() {
            return Err(format!("No contract code at address 0x{}", hex::encode(to)));
        }
        
        // 设置合约账户
        let code_hash = {
            use sha3::{Digest, Keccak256};
            let mut hasher = Keccak256::new();
            hasher.update(&contract_code);
            let result = hasher.finalize();
            let mut hash = [0u8; 32];
            hash.copy_from_slice(&result);
            revm::primitives::B256::from(hash)
        };
        
        let contract_info = AccountInfo {
            balance: U256::from(self.account_manager.get_balance(to).await),
            nonce: 1,
            code_hash,
            code: Some(Bytecode::new_raw(Bytes::from(contract_code))),
        };
        db.insert_account_info(Address::from_slice(to), contract_info);
        
        // 创建 EVM 实例
        let mut evm = RevmEvm::new();
        evm.database(&mut db);
        
        // 配置交易
        evm.env.tx.caller = Address::from_slice(&tx.from);
        evm.env.tx.transact_to = TransactTo::Call(Address::from_slice(to));
        evm.env.tx.data = Bytes::from(tx.input.clone());
        evm.env.tx.gas_limit = u64::MAX;
        evm.env.tx.value = U256::from(tx.value);
        evm.env.tx.gas_price = U256::ZERO;
        
        // 配置区块环境
        evm.env.cfg.chain_id = 1342;
        
        // 执行交易
        let result = evm.transact().map_err(|e| format!("EVM call failed: {:?}", e))?;
        
        if !result.result.is_success() {
            return Err(format!("Contract call failed: {:?}", result.result));
        }
        
        // 获取返回数据
        let output = match &result.result {
            revm::primitives::ExecutionResult::Success { output, .. } => {
                match output {
                    revm::primitives::Output::Call(bytes) => bytes.to_vec(),
                    _ => vec![],
                }
            }
            _ => vec![],
        };
        
        // 处理状态变化（如余额转移）
        for (addr, account) in &result.state {
            let addr_bytes: [u8; 20] = addr.0.into();
            
            // 更新余额
            let new_balance = account.info.balance.as_limbs()[0] as u128;
            let current_balance = self.account_manager.get_balance(&addr_bytes).await;
            
            if new_balance != current_balance {
                info!("💰 Balance change for 0x{}: {} -> {}", 
                    hex::encode(&addr_bytes), current_balance, new_balance);
                self.account_manager.set_balance(&addr_bytes, new_balance).await?;
            }
        }
        
        Ok(output)
    }
    
    /// 计算状态根（简化版：对所有账户状态哈希）
    async fn compute_state_root(&self) -> [u8; 32] {
        let mut hasher = Keccak256::new();
        
        // 简化实现：使用时间戳作为状态根的一部分
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        
        hasher.update(&timestamp.to_le_bytes());
        
        let result = hasher.finalize();
        let mut state_root = [0u8; 32];
        state_root.copy_from_slice(&result);
        state_root
    }
}

/// 从字节数组解码u128
fn decode_u128(data: &[u8], offset: usize) -> Result<u128, String> {
    if data.len() < offset + 16 {
        return Err("Not enough data to decode u128".to_string());
    }
    
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&data[offset..offset + 16]);
    Ok(u128::from_le_bytes(bytes))
}

/// 从字节数组解码u64
fn decode_u64(data: &[u8], offset: usize) -> Result<u64, String> {
    if data.len() < offset + 8 {
        return Err("Not enough data to decode u64".to_string());
    }
    
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&data[offset..offset + 8]);
    Ok(u64::from_le_bytes(bytes))
}

/// 计算合约地址：keccak256(rlp([sender, nonce]))[12:]
fn compute_contract_address(sender: &[u8; 20], nonce: u64) -> [u8; 20] {
    use sha3::{Digest, Keccak256};
    
    // 简化的 RLP 编码
    let mut rlp_data = Vec::new();
    
    // RLP 编码 sender (20 bytes)
    rlp_data.push(0x94); // 0x80 + 20
    rlp_data.extend_from_slice(sender);
    
    // RLP 编码 nonce
    if nonce == 0 {
        rlp_data.push(0x80);
    } else if nonce < 128 {
        rlp_data.push(nonce as u8);
    } else {
        let nonce_bytes = nonce.to_be_bytes();
        let leading_zeros = nonce_bytes.iter().take_while(|&&b| b == 0).count();
        let nonce_trimmed = &nonce_bytes[leading_zeros..];
        rlp_data.push(0x80 + nonce_trimmed.len() as u8);
        rlp_data.extend_from_slice(nonce_trimmed);
    }
    
    // 添加列表前缀
    let list_len = rlp_data.len();
    let mut final_rlp = Vec::new();
    if list_len < 56 {
        final_rlp.push(0xc0 + list_len as u8);
    } else {
        let len_bytes = list_len.to_be_bytes();
        let leading_zeros = len_bytes.iter().take_while(|&&b| b == 0).count();
        let len_trimmed = &len_bytes[leading_zeros..];
        final_rlp.push(0xf7 + len_trimmed.len() as u8);
        final_rlp.extend_from_slice(len_trimmed);
    }
    final_rlp.extend_from_slice(&rlp_data);
    
    // keccak256 hash
    let mut hasher = Keccak256::new();
    hasher.update(&final_rlp);
    let hash = hasher.finalize();
    
    // 取最后 20 字节
    let mut address = [0u8; 20];
    address.copy_from_slice(&hash[12..32]);
    address
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_decode_u128() {
        let mut data = vec![0u8; 20];
        let value = 12345u128;
        data[4..20].copy_from_slice(&value.to_le_bytes());
        
        let decoded = decode_u128(&data, 4).unwrap();
        assert_eq!(decoded, value);
    }
    
    #[tokio::test]
    async fn test_executor_transfer() {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let db_path = format!("test-executor-state-{}", rng.gen::<u32>());
        let storage = crate::mpt::MptStore::open(&db_path);
        let account_manager = Arc::new(AccountManager::new(storage));
        let dex_engine = Arc::new(DexEngine::new(vec![]));
        
        let executor = Executor::new(account_manager.clone(), dex_engine);
        
        // 创建测试账户
        let from = [1u8; 20];
        let to = [2u8; 20];
        account_manager.create_account(from, 1000).await.unwrap();
        
        // 创建转账交易
        let mut input = vec![];
        input.extend_from_slice(&500u128.to_le_bytes());
        
        let tx = Transaction {
            from,
            to: Some(to),
            input,
            value: 0,
            gas_limit: 21000,
            gas: 21000,
            gas_price: 1,
            data: vec![],
        };
        
        let block = Block::new(1, vec![tx], from);
        let result = executor.process_block(block).await;
        
        assert!(result.success);
        assert_eq!(account_manager.get_balance(&from).await, 500);
        assert_eq!(account_manager.get_balance(&to).await, 500);
        
        // 清理测试数据
        let _ = std::fs::remove_dir_all(&db_path);
    }
}

