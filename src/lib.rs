// BIE Node Library
// 导出公共模块供测试和外部使用

pub mod mpt;
pub mod evm;
pub mod consensus;
pub mod bft_consensus;
pub mod mempool;
pub mod events;
pub mod network;
pub mod account;
pub mod orderbook;
pub mod derivatives;
pub mod oracle;
pub mod dex;
pub mod state_machine;
pub mod genesis;
pub mod executor;
pub mod vaults;
pub mod storage;

// Re-export commonly used types
pub use account::{Account, AccountManager};
pub use mpt::MptStore;
pub use evm::{Block, Transaction, EvmEngine};
pub use bft_consensus::{BftConsensus, Validator};
pub use orderbook::{OrderBook, Order, Trade, TradingPair, OrderSide, OrderType};
pub use derivatives::{DerivativesEngine, MarginAccount, Position, PositionSide};
pub use oracle::{OracleManager, PriceData, AggregatedPrice};
pub use dex::DexEngine;
pub use genesis::{GenesisConfig, GenesisAccount};
pub use executor::{Executor, ExecutionResult};
pub use vaults::{Vault, VaultManager};
pub use storage::{Database, StorageError};
