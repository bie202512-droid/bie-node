// Trading pairs configuration persistence
use serde::{Serialize, Deserialize};
use anyhow::{Result, Context};

use super::database::Database;

// Column Family for trading pairs
pub const CF_TRADING_PAIRS: &str = "cf_trading_pairs";

/// Trading pair configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradingPairData {
    pub symbol: String,
    pub base: String,
    pub quote: String,
    pub contract_symbol: String,
    pub min_order_size: String,
    pub max_order_size: String,
    pub tick_size: String,
    pub step_size: String,
    pub enabled: bool,
    pub leverage_options: Vec<u32>,
    pub max_leverage: u32,
    pub maintenance_margin_rate: f64,
    pub taker_fee: f64,
    pub maker_fee: f64,
    pub created_at: u64,
    pub updated_at: u64,
}

impl Database {
    /// Store trading pair configuration
    pub fn put_trading_pair(&self, pair: &TradingPairData) -> Result<()> {
        let cf = self.db.cf_handle(CF_TRADING_PAIRS)
            .ok_or_else(|| anyhow::anyhow!("CF_TRADING_PAIRS not found"))?;
        
        let bytes = bincode::serialize(pair)
            .context("Failed to serialize trading pair")?;
        
        self.db.put_cf(cf, pair.symbol.as_bytes(), bytes)?;
        Ok(())
    }
    
    /// Get trading pair by symbol
    pub fn get_trading_pair(&self, symbol: &str) -> Result<Option<TradingPairData>> {
        let cf = self.db.cf_handle(CF_TRADING_PAIRS)
            .ok_or_else(|| anyhow::anyhow!("CF_TRADING_PAIRS not found"))?;
        
        match self.db.get_cf(cf, symbol.as_bytes())? {
            Some(bytes) => {
                let pair: TradingPairData = bincode::deserialize(&bytes)
                    .context("Failed to deserialize trading pair")?;
                Ok(Some(pair))
            }
            None => Ok(None),
        }
    }
    
    /// Get all trading pairs
    pub fn get_all_trading_pairs(&self) -> Result<Vec<TradingPairData>> {
        let cf = self.db.cf_handle(CF_TRADING_PAIRS)
            .ok_or_else(|| anyhow::anyhow!("CF_TRADING_PAIRS not found"))?;
        
        let mut pairs = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (_, value) = item?;
            let pair: TradingPairData = bincode::deserialize(&value)
                .context("Failed to deserialize trading pair")?;
            pairs.push(pair);
        }
        
        // 按符号排序
        pairs.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        Ok(pairs)
    }
    
    /// Get enabled trading pairs
    pub fn get_enabled_trading_pairs(&self) -> Result<Vec<TradingPairData>> {
        let all_pairs = self.get_all_trading_pairs()?;
        Ok(all_pairs.into_iter().filter(|p| p.enabled).collect())
    }
    
    /// Delete trading pair
    pub fn delete_trading_pair(&self, symbol: &str) -> Result<()> {
        let cf = self.db.cf_handle(CF_TRADING_PAIRS)
            .ok_or_else(|| anyhow::anyhow!("CF_TRADING_PAIRS not found"))?;
        
        self.db.delete_cf(cf, symbol.as_bytes())?;
        Ok(())
    }
    
    /// Update trading pair status
    pub fn update_trading_pair_status(&self, symbol: &str, enabled: bool) -> Result<()> {
        let mut pair = self.get_trading_pair(symbol)?
            .ok_or_else(|| anyhow::anyhow!("Trading pair not found"))?;
        
        pair.enabled = enabled;
        pair.updated_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        
        self.put_trading_pair(&pair)?;
        Ok(())
    }
}
