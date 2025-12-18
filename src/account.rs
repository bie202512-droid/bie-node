use k256::ecdsa::{SigningKey, VerifyingKey, Signature, signature::{Signer, Verifier}};
use sha3::{Digest, Keccak256};
use serde::{Serialize, Deserialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// 账户信息
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub address: [u8; 20],
    pub balance: u128,
    pub nonce: u64,
    pub code: Vec<u8>,
    #[serde(default)]
    pub assets: std::collections::HashMap<String, u128>,
    /// FloatSafe保险状态：true表示参与保险，享受低费率
    #[serde(default)]
    pub is_insured: bool,
}

/// 账户管理器
pub struct AccountManager {
    accounts: Arc<RwLock<HashMap<[u8; 20], Account>>>,
    storage: crate::mpt::MptStore,
}

impl AccountManager {
    pub fn new(storage: crate::mpt::MptStore) -> Self {
        Self {
            accounts: Arc::new(RwLock::new(HashMap::new())),
            storage,
        }
    }

    pub fn mpt(&self) -> crate::mpt::MptStore { self.storage.clone() }
    
    /// 从公钥生成地址
    pub fn address_from_public_key(public_key: &[u8]) -> [u8; 20] {
        let mut hasher = Keccak256::new();
        hasher.update(public_key);
        let hash = hasher.finalize();
        let mut address = [0u8; 20];
        address.copy_from_slice(&hash[12..32]);
        address
    }
    
    /// 从签名密钥生成地址
    pub fn address_from_signing_key(signing_key: &SigningKey) -> [u8; 20] {
        let verifying_key = signing_key.verifying_key();
        let public_key = verifying_key.to_encoded_point(false);
        Self::address_from_public_key(public_key.as_bytes())
    }
    
    /// 创建账户
    pub async fn create_account(&self, address: [u8; 20], initial_balance: u128) -> Result<(), String> {
        let mut accounts = self.accounts.write().await;
        
        if accounts.contains_key(&address) {
            return Err("Account already exists".to_string());
        }
        
        let account = Account {
            address,
            balance: initial_balance,
            nonce: 0,
            code: vec![],
            assets: std::collections::HashMap::new(),
            is_insured: false,
        };
        
        accounts.insert(address, account.clone());
        
        // 持久化到存储
        self.save_account(&account);
        
        Ok(())
    }
    
    /// 创建账户（带保险状态）
    pub async fn create_account_with_insurance(
        &self, 
        address: [u8; 20], 
        initial_balance: u128, 
        is_insured: bool
    ) -> Result<(), String> {
        let mut accounts = self.accounts.write().await;
        
        if accounts.contains_key(&address) {
            return Err("Account already exists".to_string());
        }
        
        let account = Account {
            address,
            balance: initial_balance,
            nonce: 0,
            code: vec![],
            assets: std::collections::HashMap::new(),
            is_insured,
        };
        
        accounts.insert(address, account.clone());
        self.save_account(&account);
        
        Ok(())
    }
    
    /// 切换保险状态
    pub async fn toggle_insurance(&self, address: &[u8; 20]) -> Result<bool, String> {
        let mut accounts = self.accounts.write().await;
        
        let mut account = accounts.get(address)
            .cloned()
            .or_else(|| self.load_account(address))
            .ok_or_else(|| "Account not found".to_string())?;
        
        account.is_insured = !account.is_insured;
        accounts.insert(*address, account.clone());
        self.save_account(&account);
        
        Ok(account.is_insured)
    }
    
    /// 设置资产余额（如果账户不存在则自动创建）
    pub async fn set_asset_balance(&self, address: &[u8; 20], asset: &str, amount: u128) -> Result<(), String> {
        let mut accounts = self.accounts.write().await;
        
        // 如果账户不存在，先创建账户
        let mut account = accounts.get(address)
            .cloned()
            .or_else(|| self.load_account(address))
            .unwrap_or_else(|| Account {
                address: *address,
                balance: 0,
                nonce: 0,
                code: vec![],
                assets: std::collections::HashMap::new(),
                is_insured: false,
            });
        
        // 如果资产是BIE（原生代币），更新原生余额
        if asset.eq_ignore_ascii_case("BIE") {
            account.balance = amount;
        } else {
            account.assets.insert(asset.to_string(), amount);
        }
        
        accounts.insert(*address, account.clone());
        self.save_account(&account);
        
        Ok(())
    }
    
    /// 增加资产余额（累加到现有余额，如果账户不存在则自动创建）
    pub async fn add_asset_balance(&self, address: &[u8; 20], asset: &str, amount: u128) -> Result<u128, String> {
        let mut accounts = self.accounts.write().await;
        
        // 如果账户不存在，先创建账户
        let mut account = accounts.get(address)
            .cloned()
            .or_else(|| self.load_account(address))
            .unwrap_or_else(|| Account {
                address: *address,
                balance: 0,
                nonce: 0,
                code: vec![],
                assets: std::collections::HashMap::new(),
                is_insured: false,
            });
        
        // 计算新余额（累加）
        let new_balance = if asset.eq_ignore_ascii_case("BIE") {
            account.balance = account.balance.saturating_add(amount);
            account.balance
        } else {
            let current = account.assets.get(asset).cloned().unwrap_or(0);
            let new_bal = current.saturating_add(amount);
            account.assets.insert(asset.to_string(), new_bal);
            new_bal
        };
        
        accounts.insert(*address, account.clone());
        self.save_account(&account);
        
        Ok(new_balance)
    }
    
    /// 减少资产余额（从现有余额扣除，余额不足返回错误）
    pub async fn sub_asset_balance(&self, address: &[u8; 20], asset: &str, amount: u128) -> Result<u128, String> {
        let mut accounts = self.accounts.write().await;
        
        // 获取账户，必须存在
        let mut account = accounts.get(address)
            .cloned()
            .or_else(|| self.load_account(address))
            .ok_or_else(|| "Account not found".to_string())?;
        
        // 检查并扣除余额
        let new_balance = if asset.eq_ignore_ascii_case("BIE") {
            if account.balance < amount {
                return Err("Insufficient balance".to_string());
            }
            account.balance -= amount;
            account.balance
        } else {
            let current = account.assets.get(asset).cloned().unwrap_or(0);
            if current < amount {
                return Err("Insufficient balance".to_string());
            }
            let new_bal = current - amount;
            account.assets.insert(asset.to_string(), new_bal);
            new_bal
        };
        
        accounts.insert(*address, account.clone());
        self.save_account(&account);
        
        Ok(new_balance)
    }
    
    /// 获取账户信息
    pub async fn get_account(&self, address: &[u8; 20]) -> Option<Account> {
        let accounts = self.accounts.read().await;
        
        if let Some(account) = accounts.get(address) {
            return Some(account.clone());
        }
        
        // 尝试从存储加载
        self.load_account(address)
    }
    
    /// 获取余额
    pub async fn get_balance(&self, address: &[u8; 20]) -> u128 {
        self.get_account(address).await
            .map(|acc| acc.balance)
            .unwrap_or(0)
    }
    
    /// 获取nonce
    pub async fn get_nonce(&self, address: &[u8; 20]) -> u64 {
        self.get_account(address).await
            .map(|acc| acc.nonce)
            .unwrap_or(0)
    }
    
    /// 增加nonce
    pub async fn increment_nonce(&self, address: &[u8; 20]) -> Result<u64, String> {
        let mut accounts = self.accounts.write().await;
        
        let mut account = accounts.get(address)
            .cloned()
            .or_else(|| self.load_account(address))
            .ok_or_else(|| "Account not found".to_string())?;
        
        account.nonce += 1;
        let new_nonce = account.nonce;
        
        accounts.insert(*address, account.clone());
        self.save_account(&account);
        
        Ok(new_nonce)
    }
    
    /// 设置余额
    pub async fn set_balance(&self, address: &[u8; 20], balance: u128) -> Result<(), String> {
        let mut accounts = self.accounts.write().await;
        
        let mut account = accounts.get(address)
            .cloned()
            .or_else(|| self.load_account(address))
            .unwrap_or_else(|| Account {
                address: *address,
                balance: 0,
                nonce: 0,
                code: vec![],
                assets: std::collections::HashMap::new(),
                is_insured: false,
            });
        
        account.balance = balance;
        accounts.insert(*address, account.clone());
        self.save_account(&account);
        
        Ok(())
    }
    
    /// 创建合约账户
    pub async fn create_contract_account(&self, address: &[u8; 20], code: &[u8]) -> Result<(), String> {
        let mut accounts = self.accounts.write().await;
        
        let account = Account {
            address: *address,
            balance: 0,
            nonce: 1, // 合约初始nonce为1
            code: code.to_vec(),
            assets: std::collections::HashMap::new(),
            is_insured: false,
        };
        
        accounts.insert(*address, account.clone());
        self.save_account(&account);
        
        tracing::info!("📝 Contract account created at 0x{} with {} bytes code", 
            hex::encode(address), code.len());
        
        Ok(())
    }
    
    /// 获取合约代码
    pub async fn get_contract_code(&self, address: &[u8; 20]) -> Option<Vec<u8>> {
        self.get_account(address).await
            .filter(|acc| !acc.code.is_empty())
            .map(|acc| acc.code)
    }
    
    /// 转账
    pub async fn transfer(&self, from: &[u8; 20], to: &[u8; 20], amount: u128) -> Result<(), String> {
        let mut accounts = self.accounts.write().await;
        
        // 获取发送方账户
        let mut from_account = accounts.get(from)
            .cloned()
            .or_else(|| self.load_account(from))
            .ok_or_else(|| "Sender account not found".to_string())?;
        
        // 检查余额
        if from_account.balance < amount {
            return Err("Insufficient balance".to_string());
        }
        
        // 获取或创建接收方账户
        let mut to_account = accounts.get(to)
            .cloned()
            .or_else(|| self.load_account(to))
            .unwrap_or(Account { address: *to, balance: 0, nonce: 0, code: vec![], assets: std::collections::HashMap::new(), is_insured: false });
        
        // 执行转账
        from_account.balance -= amount;
        from_account.nonce += 1;
        to_account.balance += amount;
        
        // 更新账户
        accounts.insert(*from, from_account.clone());
        accounts.insert(*to, to_account.clone());
        
        // 持久化
        self.save_account(&from_account);
        self.save_account(&to_account);
        
        Ok(())
    }

    pub async fn get_asset_balance(&self, address: &[u8; 20], asset: &str) -> u128 {
        self.get_account(address).await
            .and_then(|acc| acc.assets.get(asset).cloned())
            .unwrap_or(0)
    }

    pub async fn transfer_asset(&self, from: &[u8; 20], to: &[u8; 20], asset: &str, amount: u128) -> Result<(), String> {
        let mut accounts = self.accounts.write().await;
        let mut from_account = accounts.get(from)
            .cloned()
            .or_else(|| self.load_account(from))
            .ok_or_else(|| "Sender account not found".to_string())?;
        let mut to_account = accounts.get(to)
            .cloned()
            .or_else(|| self.load_account(to))
            .unwrap_or(Account { address: *to, balance: 0, nonce: 0, code: vec![], assets: std::collections::HashMap::new(), is_insured: false });
        let fb = from_account.assets.get(asset).cloned().unwrap_or(0);
        if fb < amount { return Err("Insufficient balance".into()); }
        from_account.assets.insert(asset.to_string(), fb - amount);
        let tb = to_account.assets.get(asset).cloned().unwrap_or(0);
        to_account.assets.insert(asset.to_string(), tb + amount);
        accounts.insert(*from, from_account.clone());
        accounts.insert(*to, to_account.clone());
        self.save_account(&from_account);
        self.save_account(&to_account);
        Ok(())
    }
    
    /// 保存账户到存储
    fn save_account(&self, account: &Account) {
        let key = account.address.to_vec();
        let value = serde_json::to_vec(account).unwrap();
        self.storage.put(&key, &value);
    }
    
    /// 从存储加载账户
    fn load_account(&self, address: &[u8; 20]) -> Option<Account> {
        let key = address.to_vec();
        self.storage.get(&key)
            .and_then(|data| serde_json::from_slice(&data).ok())
    }
    
    /// 验证ECDSA签名
    pub fn verify_signature(
        &self,
        message: &[u8],
        signature: &[u8],
        public_key: &[u8]
    ) -> Result<(), String> {
        // 解析公钥
        let verifying_key = VerifyingKey::from_sec1_bytes(public_key)
            .map_err(|e| format!("Invalid public key: {}", e))?;
        
        // 解析签名
        if signature.len() != 64 {
            return Err("Invalid signature length".to_string());
        }
        
        let sig = Signature::from_slice(signature)
            .map_err(|e| format!("Invalid signature: {}", e))?;
        
        // 验证签名
        verifying_key.verify(message, &sig)
            .map_err(|e| format!("Signature verification failed: {}", e))?;
        
        Ok(())
    }
    
    /// 签名消息
    pub fn sign_message(signing_key: &SigningKey, message: &[u8]) -> Vec<u8> {
        let signature: Signature = signing_key.sign(message);
        signature.to_bytes().to_vec()
    }
    
    /// 恢复地址从签名
    pub fn recover_address(
        message: &[u8],
        signature: &[u8],
        public_key: &[u8]
    ) -> Result<[u8; 20], String> {
        // 首先验证签名
        let verifying_key = VerifyingKey::from_sec1_bytes(public_key)
            .map_err(|e| format!("Invalid public key: {}", e))?;
        
        let sig = Signature::from_slice(signature)
            .map_err(|e| format!("Invalid signature: {}", e))?;
        
        verifying_key.verify(message, &sig)
            .map_err(|e| format!("Signature verification failed: {}", e))?;
        
        // 从公钥生成地址
        Ok(Self::address_from_public_key(public_key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::thread_rng;
    
    #[tokio::test]
    async fn test_create_account() {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let db_path = format!("test-account-state-{}", rng.gen::<u32>());
        let storage = crate::mpt::MptStore::open(&db_path);
        let manager = AccountManager::new(storage);
        
        let address = [1u8; 20];
        let result = manager.create_account(address, 1000).await;
        assert!(result.is_ok());
        
        let balance = manager.get_balance(&address).await;
        assert_eq!(balance, 1000);
        
        // 清理测试数据
        let _ = std::fs::remove_dir_all(&db_path);
    }
    
    #[tokio::test]
    async fn test_transfer() {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let db_path = format!("test-transfer-state-{}", rng.gen::<u32>());
        let storage = crate::mpt::MptStore::open(&db_path);
        let manager = AccountManager::new(storage);
        
        let from = [1u8; 20];
        let to = [2u8; 20];
        
        manager.create_account(from, 1000).await.unwrap();
        
        let result = manager.transfer(&from, &to, 300).await;
        assert!(result.is_ok());
        
        assert_eq!(manager.get_balance(&from).await, 700);
        assert_eq!(manager.get_balance(&to).await, 300);
        
        // 清理测试数据
        let _ = std::fs::remove_dir_all(&db_path);
    }
    
    #[test]
    fn test_address_generation() {
        let signing_key = SigningKey::random(&mut thread_rng());
        let address = AccountManager::address_from_signing_key(&signing_key);
        assert_eq!(address.len(), 20);
    }
    
    #[test]
    fn test_signature_verification() {
        use rand::Rng;
        let mut rng = thread_rng();
        let db_path = format!("test-sig-state-{}", rng.gen::<u32>());
        let storage = crate::mpt::MptStore::open(&db_path);
        let manager = AccountManager::new(storage);
        
        let signing_key = SigningKey::random(&mut rng);
        let message = b"Hello, BIE!";
        
        let signature = AccountManager::sign_message(&signing_key, message);
        let public_key = signing_key.verifying_key().to_encoded_point(false);
        
        let result = manager.verify_signature(message, &signature, public_key.as_bytes());
        assert!(result.is_ok());
        
        // 清理测试数据
        let _ = std::fs::remove_dir_all(&db_path);
    }
}
