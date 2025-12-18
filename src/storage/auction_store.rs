// Auction data persistence using RocksDB
use rocksdb::{ColumnFamily, WriteBatch};
use serde::{Serialize, Deserialize};
use std::collections::HashMap;
use anyhow::{Result, Context};

use super::database::Database;

// Column Family for auctions
pub const CF_AUCTIONS: &str = "cf_auctions";
pub const CF_BIDS: &str = "cf_bids";

/// Auction listing data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuctionData {
    pub id: String,
    pub trading_pair_symbol: String,
    pub trading_pair_base: String,
    pub trading_pair_quote: String,
    pub proposer: String,
    pub proposer_name: Option<String>,
    pub start_time: u64,
    pub end_time: u64,
    pub start_price: u128,
    pub reserve_price: u128,
    pub current_price: u128,
    pub status: String, // "pending" | "active" | "sold" | "expired"
    pub winner: Option<String>,
    pub final_price: Option<u128>,
    pub description: Option<String>,
    pub tx_hash: Option<String>,
}

/// Bid data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BidData {
    pub auction_id: String,
    pub bidder: String,
    pub amount: u128,
    pub timestamp: u64,
    pub tx_hash: Option<String>,
}

impl Database {
    /// Store auction
    pub fn put_auction(&self, auction: &AuctionData) -> Result<()> {
        let cf = self.db.cf_handle(CF_AUCTIONS)
            .ok_or_else(|| anyhow::anyhow!("CF_AUCTIONS not found"))?;
        
        let bytes = bincode::serialize(auction)
            .context("Failed to serialize auction")?;
        
        self.db.put_cf(cf, auction.id.as_bytes(), bytes)?;
        Ok(())
    }
    
    /// Get auction by ID
    pub fn get_auction(&self, auction_id: &str) -> Result<Option<AuctionData>> {
        let cf = self.db.cf_handle(CF_AUCTIONS)
            .ok_or_else(|| anyhow::anyhow!("CF_AUCTIONS not found"))?;
        
        match self.db.get_cf(cf, auction_id.as_bytes())? {
            Some(bytes) => {
                let auction: AuctionData = bincode::deserialize(&bytes)
                    .context("Failed to deserialize auction")?;
                Ok(Some(auction))
            }
            None => Ok(None),
        }
    }
    
    /// Get all auctions
    pub fn get_all_auctions(&self) -> Result<Vec<AuctionData>> {
        let cf = self.db.cf_handle(CF_AUCTIONS)
            .ok_or_else(|| anyhow::anyhow!("CF_AUCTIONS not found"))?;
        
        let mut auctions = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (_, value) = item?;
            let auction: AuctionData = bincode::deserialize(&value)
                .context("Failed to deserialize auction")?;
            auctions.push(auction);
        }
        
        // 按开始时间降序排序
        auctions.sort_by(|a, b| b.start_time.cmp(&a.start_time));
        Ok(auctions)
    }
    
    /// Store bid
    pub fn put_bid(&self, bid: &BidData) -> Result<()> {
        let cf = self.db.cf_handle(CF_BIDS)
            .ok_or_else(|| anyhow::anyhow!("CF_BIDS not found"))?;
        
        let key = format!("{}_{}", bid.auction_id, bid.timestamp);
        let bytes = bincode::serialize(bid)
            .context("Failed to serialize bid")?;
        
        self.db.put_cf(cf, key.as_bytes(), bytes)?;
        Ok(())
    }
    
    /// Get bids for auction
    pub fn get_auction_bids(&self, auction_id: &str) -> Result<Vec<BidData>> {
        let cf = self.db.cf_handle(CF_BIDS)
            .ok_or_else(|| anyhow::anyhow!("CF_BIDS not found"))?;
        
        let mut bids = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (key, value) = item?;
            let key_str = String::from_utf8_lossy(&key);
            
            if key_str.starts_with(auction_id) {
                let bid: BidData = bincode::deserialize(&value)
                    .context("Failed to deserialize bid")?;
                bids.push(bid);
            }
        }
        
        // 按时间降序排序
        bids.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        Ok(bids)
    }
    
    /// Update auction status
    pub fn update_auction_status(
        &self,
        auction_id: &str,
        status: &str,
        winner: Option<String>,
        final_price: Option<u128>
    ) -> Result<()> {
        let mut auction = self.get_auction(auction_id)?
            .ok_or_else(|| anyhow::anyhow!("Auction not found"))?;
        
        auction.status = status.to_string();
        auction.winner = winner;
        auction.final_price = final_price;
        
        self.put_auction(&auction)?;
        Ok(())
    }
}
