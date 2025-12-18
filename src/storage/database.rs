// RocksDB-based persistent storage layer
use rocksdb::{DB, Options, WriteBatch, ColumnFamily, ColumnFamilyDescriptor};
use std::path::Path;
use std::collections::HashMap;
use anyhow::{Result, Context};

use crate::account::Account;
use crate::evm::{Block, Transaction};

// Column Family names
pub const CF_ACCOUNTS: &str = "cf_accounts";
pub const CF_BLOCKS: &str = "cf_blocks";
pub const CF_TXS: &str = "cf_txs";
pub const CF_META: &str = "cf_meta";
pub const CF_AUCTIONS: &str = "cf_auctions";
pub const CF_BIDS: &str = "cf_bids";
pub const CF_TRADING_PAIRS: &str = "cf_trading_pairs";
pub const CF_NOTIFICATIONS: &str = "cf_notifications";
pub const CF_STAKING: &str = "cf_staking";
pub const CF_VOTES: &str = "cf_votes";
pub const CF_REWARDS: &str = "cf_rewards";
pub const CF_CONTRACTS: &str = "cf_contracts"; // Contract bytecode storage

// Metadata keys
pub const META_LATEST_HEIGHT: &str = "latest_block_height";

/// Custom error type for storage operations
#[derive(Debug)]
pub enum StorageError {
    NotFound,
    SerializationError(String),
    DatabaseError(String),
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageError::NotFound => write!(f, "Item not found in database"),
            StorageError::SerializationError(msg) => write!(f, "Serialization error: {}", msg),
            StorageError::DatabaseError(msg) => write!(f, "Database error: {}", msg),
        }
    }
}

impl std::error::Error for StorageError {}

/// Main database struct wrapping RocksDB
pub struct Database {
    pub(super) db: DB,  // Make db accessible within storage module
}

impl Database {
    /// Open or create a RocksDB instance with all column families
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let mut opts = Options::default();
        opts.create_if_missing(true);
        opts.create_missing_column_families(true);
        
        // Define column families
        let cfs = vec![
            ColumnFamilyDescriptor::new(CF_ACCOUNTS, Options::default()),
            ColumnFamilyDescriptor::new(CF_BLOCKS, Options::default()),
            ColumnFamilyDescriptor::new(CF_TXS, Options::default()),
            ColumnFamilyDescriptor::new(CF_META, Options::default()),
            ColumnFamilyDescriptor::new(CF_AUCTIONS, Options::default()),
            ColumnFamilyDescriptor::new(CF_BIDS, Options::default()),
            ColumnFamilyDescriptor::new(CF_TRADING_PAIRS, Options::default()),
            ColumnFamilyDescriptor::new(CF_NOTIFICATIONS, Options::default()),
            ColumnFamilyDescriptor::new(CF_STAKING, Options::default()),
            ColumnFamilyDescriptor::new(CF_VOTES, Options::default()),
            ColumnFamilyDescriptor::new(CF_REWARDS, Options::default()),
            ColumnFamilyDescriptor::new(CF_CONTRACTS, Options::default()),
        ];
        
        let db = DB::open_cf_descriptors(&opts, path, cfs)
            .context("Failed to open RocksDB")?;
        
        tracing::info!("RocksDB opened successfully with 12 column families");
        
        Ok(Self { db })
    }

    /// Get a column family handle
    pub(super) fn cf_handle(&self, name: &str) -> Result<&ColumnFamily> {
        self.db.cf_handle(name)
            .ok_or_else(|| anyhow::anyhow!("Column family '{}' not found", name))
    }

    // ==================== Account Operations ====================

    /// Get account by address
    pub fn get_account(&self, address: &[u8; 20]) -> Result<Option<Account>> {
        let cf = self.cf_handle(CF_ACCOUNTS)?;
        
        match self.db.get_cf(cf, address)? {
            Some(bytes) => {
                let account: Account = bincode::deserialize(&bytes)
                    .context("Failed to deserialize account")?;
                Ok(Some(account))
            }
            None => Ok(None),
        }
    }

    /// Put account
    pub fn put_account(&self, account: &Account) -> Result<()> {
        let cf = self.cf_handle(CF_ACCOUNTS)?;
        let bytes = bincode::serialize(account)
            .context("Failed to serialize account")?;
        
        self.db.put_cf(cf, &account.address, bytes)?;
        Ok(())
    }

    /// Delete account
    pub fn delete_account(&self, address: &[u8; 20]) -> Result<()> {
        let cf = self.cf_handle(CF_ACCOUNTS)?;
        self.db.delete_cf(cf, address)?;
        Ok(())
    }

    /// Get all accounts (useful for state reconstruction)
    pub fn get_all_accounts(&self) -> Result<HashMap<[u8; 20], Account>> {
        let cf = self.cf_handle(CF_ACCOUNTS)?;
        let mut accounts = HashMap::new();
        
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        for item in iter {
            let (key, value) = item?;
            let mut address = [0u8; 20];
            address.copy_from_slice(&key);
            let account: Account = bincode::deserialize(&value)
                .context("Failed to deserialize account")?;
            accounts.insert(address, account);
        }
        
        tracing::info!("Loaded {} accounts from storage", accounts.len());
        Ok(accounts)
    }

    // ==================== Block Operations ====================

    /// Get block by height
    pub fn get_block(&self, height: u64) -> Result<Option<Block>> {
        let cf = self.cf_handle(CF_BLOCKS)?;
        let key = height.to_be_bytes();
        
        match self.db.get_cf(cf, key)? {
            Some(bytes) => {
                let block: Block = bincode::deserialize(&bytes)
                    .context("Failed to deserialize block")?;
                Ok(Some(block))
            }
            None => Ok(None),
        }
    }

    /// Put block
    pub fn put_block(&self, block: &Block) -> Result<()> {
        let cf = self.cf_handle(CF_BLOCKS)?;
        let key = block.height.to_be_bytes();
        let bytes = bincode::serialize(block)
            .context("Failed to serialize block")?;
        
        self.db.put_cf(cf, key, bytes)?;
        Ok(())
    }

    /// Get blocks in range
    pub fn get_blocks_range(&self, start: u64, end: u64) -> Result<Vec<Block>> {
        let _cf = self.cf_handle(CF_BLOCKS)?;
        let mut blocks = Vec::new();
        
        for height in start..=end {
            if let Some(block) = self.get_block(height)? {
                blocks.push(block);
            }
        }
        
        Ok(blocks)
    }

    // ==================== Transaction Operations ====================

    /// Get transaction by hash
    pub fn get_transaction(&self, tx_hash: &[u8]) -> Result<Option<Transaction>> {
        let cf = self.cf_handle(CF_TXS)?;
        
        match self.db.get_cf(cf, tx_hash)? {
            Some(bytes) => {
                let tx: Transaction = bincode::deserialize(&bytes)
                    .context("Failed to deserialize transaction")?;
                Ok(Some(tx))
            }
            None => Ok(None),
        }
    }

    /// Put transaction
    pub fn put_transaction(&self, tx_hash: &[u8], transaction: &Transaction) -> Result<()> {
        let cf = self.cf_handle(CF_TXS)?;
        let bytes = bincode::serialize(transaction)
            .context("Failed to serialize transaction")?;
        
        self.db.put_cf(cf, tx_hash, bytes)?;
        Ok(())
    }

    // ==================== Metadata Operations ====================

    /// Get latest block height
    pub fn get_latest_height(&self) -> Result<u64> {
        let cf = self.cf_handle(CF_META)?;
        
        match self.db.get_cf(cf, META_LATEST_HEIGHT)? {
            Some(bytes) => {
                let height = u64::from_be_bytes(
                    bytes.as_slice().try_into()
                        .context("Invalid height bytes")?
                );
                Ok(height)
            }
            None => Ok(0), // Genesis state
        }
    }

    /// Set latest block height
    fn set_latest_height(&self, height: u64) -> Result<()> {
        let cf = self.cf_handle(CF_META)?;
        self.db.put_cf(cf, META_LATEST_HEIGHT, height.to_be_bytes())?;
        Ok(())
    }

    /// Get metadata value
    pub fn get_meta(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let cf = self.cf_handle(CF_META)?;
        Ok(self.db.get_cf(cf, key)?)
    }

    /// Put metadata value
    pub fn put_meta(&self, key: &str, value: &[u8]) -> Result<()> {
        let cf = self.cf_handle(CF_META)?;
        self.db.put_cf(cf, key, value)?;
        Ok(())
    }

    // ==================== Atomic Commit (Critical) ====================

    /// Atomically commit a block with state updates
    /// This is the core persistence method - ensures consistency
    pub fn commit_block(
        &self,
        block: &Block,
        state_updates: HashMap<[u8; 20], Account>,
        transactions: Vec<(Vec<u8>, Transaction)>, // (tx_hash, transaction)
    ) -> Result<()> {
        tracing::info!(
            "Committing block {} with {} state updates and {} transactions",
            block.height,
            state_updates.len(),
            transactions.len()
        );

        let mut batch = WriteBatch::default();

        // 1. Insert Block
        let cf_blocks = self.cf_handle(CF_BLOCKS)?;
        let block_key = block.height.to_be_bytes();
        let block_bytes = bincode::serialize(block)
            .context("Failed to serialize block")?;
        batch.put_cf(cf_blocks, block_key, block_bytes);

        // 2. Update Accounts
        let cf_accounts = self.cf_handle(CF_ACCOUNTS)?;
        for (address, account) in state_updates.iter() {
            let account_bytes = bincode::serialize(account)
                .context("Failed to serialize account")?;
            batch.put_cf(cf_accounts, address, account_bytes);
        }

        // 3. Store Transactions
        let cf_txs = self.cf_handle(CF_TXS)?;
        for (tx_hash, transaction) in transactions.iter() {
            let tx_bytes = bincode::serialize(transaction)
                .context("Failed to serialize transaction")?;
            batch.put_cf(cf_txs, tx_hash, tx_bytes);
        }

        // 4. Update Latest Height
        let cf_meta = self.cf_handle(CF_META)?;
        batch.put_cf(cf_meta, META_LATEST_HEIGHT, block.height.to_be_bytes());

        // 5. Execute atomic write
        self.db.write(batch)
            .context("Failed to write batch")?;

        tracing::info!("Block {} committed successfully", block.height);
        Ok(())
    }

    /// Rollback to a specific height (for reorg scenarios)
    pub fn rollback_to_height(&self, target_height: u64) -> Result<()> {
        let current_height = self.get_latest_height()?;
        
        if target_height >= current_height {
            return Ok(()); // Nothing to rollback
        }

        tracing::warn!(
            "Rolling back from height {} to {}",
            current_height,
            target_height
        );

        let mut batch = WriteBatch::default();
        let cf_blocks = self.cf_handle(CF_BLOCKS)?;

        // Delete blocks above target height
        for height in (target_height + 1)..=current_height {
            let key = height.to_be_bytes();
            batch.delete_cf(cf_blocks, key);
        }

        // Update latest height
        let cf_meta = self.cf_handle(CF_META)?;
        batch.put_cf(cf_meta, META_LATEST_HEIGHT, target_height.to_be_bytes());

        self.db.write(batch)?;
        
        tracing::info!("Rollback completed to height {}", target_height);
        Ok(())
    }

    // ==================== Contract Code Operations ====================

    /// Store contract bytecode
    pub fn store_contract_code(&self, address: &[u8; 20], code: &[u8]) -> Result<()> {
        let cf = self.cf_handle(CF_CONTRACTS)?;
        self.db.put_cf(cf, address, code)?;
        tracing::info!("Contract code stored at 0x{} ({} bytes)", hex::encode(address), code.len());
        Ok(())
    }

    /// Get contract bytecode
    pub fn get_contract_code(&self, address: &[u8; 20]) -> Option<Vec<u8>> {
        let cf = self.cf_handle(CF_CONTRACTS).ok()?;
        self.db.get_cf(cf, address).ok().flatten()
    }

    /// Check if address has contract code
    pub fn has_contract_code(&self, address: &[u8; 20]) -> bool {
        self.get_contract_code(address).map(|c| !c.is_empty()).unwrap_or(false)
    }

    // ==================== Utility Methods ====================

    /// Flush all data to disk
    pub fn flush(&self) -> Result<()> {
        self.db.flush()?;
        Ok(())
    }

    /// Get database statistics
    pub fn get_stats(&self) -> Result<String> {
        let latest_height = self.get_latest_height()?;
        let accounts_count = self.get_all_accounts()?.len();
        
        Ok(format!(
            "RocksDB Stats:\n\
             - Latest Height: {}\n\
             - Accounts Count: {}\n\
             - Column Families: [cf_accounts, cf_blocks, cf_txs, cf_meta]",
            latest_height,
            accounts_count
        ))
    }

    /// Compact database (maintenance operation)
    pub fn compact(&self) -> Result<()> {
        tracing::info!("Starting database compaction...");
        
        for cf_name in [CF_ACCOUNTS, CF_BLOCKS, CF_TXS, CF_META] {
            let cf = self.cf_handle(cf_name)?;
            self.db.compact_range_cf(cf, None::<&[u8]>, None::<&[u8]>);
        }
        
        tracing::info!("Database compaction completed");
        Ok(())
    }

    /// Backup database to a directory (simple copy-based backup)
    pub fn backup<P: AsRef<Path>>(&self, backup_path: P) -> Result<()> {
        // Simple backup: flush and recommend manual copy
        self.flush()?;
        
        tracing::info!(
            "Database flushed. To create backup, copy the database directory to {:?}",
            backup_path.as_ref()
        );
        
        // Note: RocksDB 0.21 doesn't have the same backup API as newer versions
        // For production, consider using newer RocksDB version or filesystem snapshots
        Ok(())
    }
}

// Ensure Database is thread-safe
unsafe impl Send for Database {}
unsafe impl Sync for Database {}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn create_test_db() -> (Database, TempDir) {
        let temp_dir = TempDir::new().unwrap();
        let db = Database::open(temp_dir.path()).unwrap();
        (db, temp_dir)
    }

    fn create_test_account() -> Account {
        Account {
            address: [1u8; 20],
            balance: 1000,
            nonce: 0,
            code: vec![],
            assets: HashMap::new(),
            is_insured: false,
        }
    }

    #[test]
    fn test_account_crud() {
        let (db, _temp) = create_test_db();
        let account = create_test_account();

        // Put
        db.put_account(&account).unwrap();

        // Get
        let retrieved = db.get_account(&account.address).unwrap();
        assert!(retrieved.is_some());
        assert_eq!(retrieved.unwrap().balance, 1000);

        // Delete
        db.delete_account(&account.address).unwrap();
        assert!(db.get_account(&account.address).unwrap().is_none());
    }

    #[test]
    fn test_latest_height() {
        let (db, _temp) = create_test_db();

        assert_eq!(db.get_latest_height().unwrap(), 0);

        db.set_latest_height(100).unwrap();
        assert_eq!(db.get_latest_height().unwrap(), 100);
    }

    #[test]
    fn test_commit_block() {
        let (db, _temp) = create_test_db();
        
        let block = Block {
            height: 1,
            timestamp: 0,
            previous_hash: [0u8; 32],
            state_root: [0u8; 32],
            transactions_root: [0u8; 32],
            transactions: vec![],
            proposer: [0u8; 20],
            signatures: vec![],
            txs: vec![],
        };

        let mut state_updates = HashMap::new();
        state_updates.insert([1u8; 20], create_test_account());

        db.commit_block(&block, state_updates, vec![]).unwrap();

        assert_eq!(db.get_latest_height().unwrap(), 1);
        assert!(db.get_block(1).unwrap().is_some());
        assert!(db.get_account(&[1u8; 20]).unwrap().is_some());
    }
}
