// Storage module for persistent data
pub mod database;
pub mod auction_store;
pub mod pairs_store;
pub mod notification_store;
pub mod staking_store;

pub use database::{Database, StorageError};
pub use auction_store::{AuctionData, BidData};
pub use pairs_store::TradingPairData;
pub use notification_store::{NotificationData, NotificationType};
pub use staking_store::{StakingData, VoteData, RewardData, NodeType};
