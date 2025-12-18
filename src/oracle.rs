use serde::{Serialize, Deserialize};
use std::collections::{HashMap, HashSet};

/// 价格数据
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PriceData {
    pub symbol: String,
    pub price: u128,
    pub timestamp: u64,
    pub oracle: [u8; 20],
    pub signature: Vec<u8>,
}

/// 聚合价格
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AggregatedPrice {
    pub symbol: String,
    pub price: u128,  // 中位数价格
    pub timestamp: u64,
    pub sources: usize,  // 数据源数量
}

/// 预言机管理器
pub struct OracleManager {
    // 受信任的预言机地址
    trusted_oracles: HashSet<[u8; 20]>,
    
    // symbol -> (oracle -> PriceData)
    price_submissions: HashMap<String, HashMap<[u8; 20], PriceData>>,
    
    // symbol -> AggregatedPrice
    aggregated_prices: HashMap<String, AggregatedPrice>,
    
    // 最小数据源数量
    min_sources: usize,
    
    // 价格有效期（秒）
    price_validity_period: u64,
}

impl OracleManager {
    pub fn new(trusted_oracles: Vec<[u8; 20]>, min_sources: usize) -> Self {
        Self {
            trusted_oracles: trusted_oracles.into_iter().collect(),
            price_submissions: HashMap::new(),
            aggregated_prices: HashMap::new(),
            min_sources,
            price_validity_period: 60,  // 60秒
        }
    }
    
    /// 提交价格
    pub fn submit_price(
        &mut self,
        symbol: String,
        price: u128,
        timestamp: u64,
        oracle: [u8; 20],
        signature: Vec<u8>,
    ) -> Result<(), String> {
        // 验证预言机权限
        if !self.trusted_oracles.contains(&oracle) {
            return Err("Unauthorized oracle".to_string());
        }
        
        // 创建价格数据
        let price_data = PriceData {
            symbol: symbol.clone(),
            price,
            timestamp,
            oracle,
            signature,
        };
        
        // 保存提交
        self.price_submissions
            .entry(symbol.clone())
            .or_insert_with(HashMap::new)
            .insert(oracle, price_data);
        
        // 尝试聚合价格，不足数据源时不报错
        match self.aggregate_price(&symbol, timestamp) {
            Ok(_) => {},
            Err(e) => {
                if !e.starts_with("Insufficient price sources") {
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    
    /// 聚合价格（计算中位数）
    fn aggregate_price(&mut self, symbol: &str, current_time: u64) -> Result<(), String> {
        let submissions = self.price_submissions.get(symbol)
            .ok_or("No price submissions")?;
        
        // 过滤有效的价格数据
        let mut valid_prices: Vec<u128> = submissions
            .values()
            .filter(|data| {
                current_time - data.timestamp <= self.price_validity_period
            })
            .map(|data| data.price)
            .collect();
        
        if valid_prices.len() < self.min_sources {
            return Err(format!(
                "Insufficient price sources: {} < {}",
                valid_prices.len(),
                self.min_sources
            ));
        }
        
        // 排序并计算中位数
        valid_prices.sort();
        let median_price = if valid_prices.len() % 2 == 0 {
            let mid = valid_prices.len() / 2;
            (valid_prices[mid - 1] + valid_prices[mid]) / 2
        } else {
            valid_prices[valid_prices.len() / 2]
        };
        
        // 保存聚合价格
        let aggregated = AggregatedPrice {
            symbol: symbol.to_string(),
            price: median_price,
            timestamp: current_time,
            sources: valid_prices.len(),
        };
        
        self.aggregated_prices.insert(symbol.to_string(), aggregated);
        
        Ok(())
    }
    
    /// 获取价格
    pub fn get_price(&self, symbol: &str) -> Option<u128> {
        self.aggregated_prices.get(symbol).map(|p| p.price)
    }
    
    /// 获取所有价格
    pub fn get_all_prices(&self) -> HashMap<String, u128> {
        self.aggregated_prices.iter()
            .map(|(symbol, data)| (symbol.clone(), data.price))
            .collect()
    }
    
    /// 添加受信任的预言机
    pub fn add_oracle(&mut self, oracle: [u8; 20]) {
        self.trusted_oracles.insert(oracle);
    }
    
    /// 移除预言机
    pub fn remove_oracle(&mut self, oracle: &[u8; 20]) {
        self.trusted_oracles.remove(oracle);
    }
    
    /// 检查是否是受信任的预言机
    pub fn is_trusted_oracle(&self, oracle: &[u8; 20]) -> bool {
        self.trusted_oracles.contains(oracle)
    }
    
    /// 清理过期的价格数据
    pub fn cleanup_stale_prices(&mut self, current_time: u64) {
        for submissions in self.price_submissions.values_mut() {
            submissions.retain(|_, data| {
                current_time - data.timestamp <= self.price_validity_period
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_oracle_authorization() {
        let oracle1 = [1u8; 20];
        let oracle2 = [2u8; 20];
        let oracle3 = [3u8; 20];
        
        let manager = OracleManager::new(vec![oracle1, oracle2], 2);
        
        assert!(manager.is_trusted_oracle(&oracle1));
        assert!(manager.is_trusted_oracle(&oracle2));
        assert!(!manager.is_trusted_oracle(&oracle3));
    }
    
    #[test]
    fn test_price_submission() {
        let oracle1 = [1u8; 20];
        let oracle2 = [2u8; 20];
        let oracle3 = [3u8; 20];
        
        let mut manager = OracleManager::new(vec![oracle1, oracle2, oracle3], 2);
        
        // 提交2个价格（满足最小数据源要求）
        manager.submit_price(
            "BTC-USD".to_string(),
            50000,
            1000,
            oracle1,
            vec![],
        ).unwrap();
        
        manager.submit_price(
            "BTC-USD".to_string(),
            50100,
            1000,
            oracle2,
            vec![],
        ).unwrap();
        
        // 应该聚合出价格
        let price = manager.get_price("BTC-USD");
        assert!(price.is_some());
        assert_eq!(price.unwrap(), 50050);  // 中位数
    }
    
    #[test]
    fn test_price_median() {
        let oracle1 = [1u8; 20];
        let oracle2 = [2u8; 20];
        let oracle3 = [3u8; 20];
        
        let mut manager = OracleManager::new(vec![oracle1, oracle2, oracle3], 2);
        
        // 提交3个价格（都会成功，因为每次提交后都会检查是否>=2个）
        let _ = manager.submit_price("ETH-USD".to_string(), 3000, 1000, oracle1, vec![]);
        let _ = manager.submit_price("ETH-USD".to_string(), 3100, 1000, oracle2, vec![]);
        manager.submit_price("ETH-USD".to_string(), 3200, 1000, oracle3, vec![]).unwrap();
        
        // 中位数应该是3100
        assert_eq!(manager.get_price("ETH-USD"), Some(3100));
    }
    
    #[test]
    fn test_unauthorized_oracle() {
        let oracle1 = [1u8; 20];
        let unauthorized = [99u8; 20];
        
        let mut manager = OracleManager::new(vec![oracle1], 1);
        
        let result = manager.submit_price(
            "BTC-USD".to_string(),
            50000,
            1000,
            unauthorized,
            vec![],
        );
        
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "Unauthorized oracle");
    }
}

