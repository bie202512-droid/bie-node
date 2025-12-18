// Notification persistence
use serde::{Serialize, Deserialize};
use anyhow::{Result, Context};

use super::database::Database;

pub const CF_NOTIFICATIONS: &str = "cf_notifications";

/// Notification types
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum NotificationType {
    AuctionCreated,
    AuctionWon,
    AuctionExpired,
    PairAdded,
    PairUpdated,
    PriceAlert,
    SystemAlert,
}

/// Notification data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationData {
    pub id: String,
    pub user_address: Option<String>, // None = broadcast to all
    pub notification_type: NotificationType,
    pub title: String,
    pub message: String,
    pub data: Option<serde_json::Value>,
    pub timestamp: u64,
    pub read: bool,
    pub link: Option<String>,
}

impl Database {
    /// Store notification
    pub fn put_notification(&self, notification: &NotificationData) -> Result<()> {
        let cf = self.db.cf_handle(CF_NOTIFICATIONS)
            .ok_or_else(|| anyhow::anyhow!("CF_NOTIFICATIONS not found"))?;
        
        let bytes = bincode::serialize(notification)
            .context("Failed to serialize notification")?;
        
        self.db.put_cf(cf, notification.id.as_bytes(), bytes)?;
        Ok(())
    }
    
    /// Get notification by ID
    pub fn get_notification(&self, id: &str) -> Result<Option<NotificationData>> {
        let cf = self.db.cf_handle(CF_NOTIFICATIONS)
            .ok_or_else(|| anyhow::anyhow!("CF_NOTIFICATIONS not found"))?;
        
        match self.db.get_cf(cf, id.as_bytes())? {
            Some(bytes) => {
                let notification: NotificationData = bincode::deserialize(&bytes)
                    .context("Failed to deserialize notification")?;
                Ok(Some(notification))
            }
            None => Ok(None),
        }
    }
    
    /// Get notifications for user
    pub fn get_user_notifications(&self, user_address: &str, limit: usize) -> Result<Vec<NotificationData>> {
        let cf = self.db.cf_handle(CF_NOTIFICATIONS)
            .ok_or_else(|| anyhow::anyhow!("CF_NOTIFICATIONS not found"))?;
        
        let mut notifications = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (_, value) = item?;
            let notification: NotificationData = bincode::deserialize(&value)
                .context("Failed to deserialize notification")?;
            
            // 匹配用户地址或广播消息
            if notification.user_address.is_none() || 
               notification.user_address.as_ref() == Some(&user_address.to_string()) {
                notifications.push(notification);
            }
            
            if notifications.len() >= limit {
                break;
            }
        }
        
        // 按时间降序排序
        notifications.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        Ok(notifications)
    }
    
    /// Get all notifications
    pub fn get_all_notifications(&self, limit: usize) -> Result<Vec<NotificationData>> {
        let cf = self.db.cf_handle(CF_NOTIFICATIONS)
            .ok_or_else(|| anyhow::anyhow!("CF_NOTIFICATIONS not found"))?;
        
        let mut notifications = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (_, value) = item?;
            let notification: NotificationData = bincode::deserialize(&value)
                .context("Failed to deserialize notification")?;
            notifications.push(notification);
            
            if notifications.len() >= limit {
                break;
            }
        }
        
        notifications.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        Ok(notifications)
    }
    
    /// Mark notification as read
    pub fn mark_notification_read(&self, id: &str) -> Result<()> {
        let mut notification = self.get_notification(id)?
            .ok_or_else(|| anyhow::anyhow!("Notification not found"))?;
        
        notification.read = true;
        self.put_notification(&notification)?;
        Ok(())
    }
    
    /// Delete old notifications (cleanup)
    pub fn delete_old_notifications(&self, before_timestamp: u64) -> Result<usize> {
        let cf = self.db.cf_handle(CF_NOTIFICATIONS)
            .ok_or_else(|| anyhow::anyhow!("CF_NOTIFICATIONS not found"))?;
        
        let mut deleted_count = 0;
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (key, value) = item?;
            let notification: NotificationData = bincode::deserialize(&value)
                .context("Failed to deserialize notification")?;
            
            if notification.timestamp < before_timestamp {
                self.db.delete_cf(cf, &key)?;
                deleted_count += 1;
            }
        }
        
        tracing::info!("Deleted {} old notifications", deleted_count);
        Ok(deleted_count)
    }
}
