use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::account::AccountManager;

/// Genesis配置文件结构
#[derive(Debug, Serialize, Deserialize)]
pub struct GenesisConfig {
    pub accounts: Vec<GenesisAccount>,
    pub chain_id: u64,
    pub timestamp: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GenesisAccount {
    pub address: String,  // hex格式: "0x..."
    pub balance: u128,    // 原生代币余额
    pub is_insured: bool,
    #[serde(default)]
    pub assets: HashMap<String, u128>,  // 资产: {"USDC": 1000, "BIE": 500}
}

impl GenesisConfig {
    /// 从JSON文件加载Genesis配置
    pub fn load_from_file(path: &str) -> Result<Self, String> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read genesis file: {}", e))?;
        
        let config: GenesisConfig = serde_json::from_str(&content)
            .map_err(|e| format!("Failed to parse genesis JSON: {}", e))?;
        
        Ok(config)
    }
    
    /// 应用Genesis配置到账户管理器
    pub async fn apply(&self, account_manager: &AccountManager) -> Result<(), String> {
        tracing::info!("🌱 Applying Genesis configuration with {} accounts", self.accounts.len());
        
        for genesis_account in &self.accounts {
            // 解析地址
            let address = parse_address(&genesis_account.address)?;
            
            // 创建账户
            account_manager.create_account_with_insurance(
                address,
                genesis_account.balance,
                genesis_account.is_insured,
            ).await?;
            
            tracing::info!(
                "  ✅ Account {} created: balance={}, insured={}", 
                genesis_account.address,
                genesis_account.balance,
                genesis_account.is_insured
            );
            
            // 设置资产余额
            for (asset, amount) in &genesis_account.assets {
                account_manager.set_asset_balance(&address, asset, *amount).await?;
                tracing::info!("     💰 Asset {}: {}", asset, amount);
            }
        }
        
        tracing::info!("✅ Genesis initialization complete!");
        Ok(())
    }
    
    /// 创建默认的DevNet Genesis配置
    pub fn default_devnet() -> Self {
        let mut user_a_assets = HashMap::new();
        user_a_assets.insert("USDC".to_string(), 1_000_000_000); // 1000 USDC (scaled by 1e6)
        
        let mut user_b_assets = HashMap::new();
        user_b_assets.insert("BIE".to_string(), 1_000_000_000_000); // 1000 BIE (scaled by 1e9)
        
        Self {
            chain_id: 1342,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            accounts: vec![
                GenesisAccount {
                    address: "0x0000000000000000000000000000000000000001".to_string(),
                    balance: 100_000_000_000_000_000_000, // 100 ETH worth
                    is_insured: true,  // User A 参与保险
                    assets: user_a_assets,
                },
                GenesisAccount {
                    address: "0x0000000000000000000000000000000000000002".to_string(),
                    balance: 100_000_000_000_000_000_000,
                    is_insured: false,  // User B 不参与保险
                    assets: user_b_assets,
                },
                // 添加一个DEX流动性提供者账户
                GenesisAccount {
                    address: "0x0000000000000000000000000000000000000003".to_string(),
                    balance: 1_000_000_000_000_000_000_000,
                    is_insured: false,
                    assets: {
                        let mut assets = HashMap::new();
                        assets.insert("USDC".to_string(), 1_000_000_000_000); // 1M USDC
                        assets.insert("BIE".to_string(), 1_000_000_000_000_000); // 1M BIE
                        assets
                    },
                },
            ],
        }
    }
    
    /// 保存为JSON文件
    pub fn save_to_file(&self, path: &str) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize genesis: {}", e))?;
        
        std::fs::write(path, json)
            .map_err(|e| format!("Failed to write genesis file: {}", e))?;
        
        Ok(())
    }
}

/// 解析十六进制地址字符串为 [u8; 20]
fn parse_address(address_str: &str) -> Result<[u8; 20], String> {
    let addr_str = address_str.strip_prefix("0x").unwrap_or(address_str);
    
    if addr_str.len() != 40 {
        return Err(format!("Invalid address length: {}", address_str));
    }
    
    let mut address = [0u8; 20];
    for i in 0..20 {
        let byte_str = &addr_str[i * 2..i * 2 + 2];
        address[i] = u8::from_str_radix(byte_str, 16)
            .map_err(|e| format!("Invalid hex in address: {}", e))?;
    }
    
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_parse_address() {
        let addr_str = "0x0000000000000000000000000000000000000001";
        let address = parse_address(addr_str).unwrap();
        assert_eq!(address[19], 1);
        assert_eq!(address[18], 0);
    }
    
    #[test]
    fn test_default_devnet_genesis() {
        let genesis = GenesisConfig::default_devnet();
        assert_eq!(genesis.accounts.len(), 3);
        assert_eq!(genesis.chain_id, 1342);
    }
    
    #[tokio::test]
    async fn test_genesis_apply() {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let db_path = format!("test-genesis-state-{}", rng.gen::<u32>());
        let storage = crate::mpt::MptStore::open(&db_path);
        let account_manager = AccountManager::new(storage);
        
        let genesis = GenesisConfig::default_devnet();
        let result = genesis.apply(&account_manager).await;
        assert!(result.is_ok());
        
        // 验证账户已创建
        let addr1 = parse_address("0x0000000000000000000000000000000000000001").unwrap();
        let account = account_manager.get_account(&addr1).await;
        assert!(account.is_some());
        assert_eq!(account.unwrap().is_insured, true);
        
        // 清理测试数据
        let _ = std::fs::remove_dir_all(&db_path);
    }
}

