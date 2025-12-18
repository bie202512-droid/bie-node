// DEX Engine - Manages Multiple Order Books and Persistence
// DEX 引擎 - 管理多个订单簿和持久化
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use anyhow::{Result, Context};

use super::orderbook::{OrderBook, Order, Side, OrderType, Trade, MatchResult};
use crate::storage::Database;

/// DEX 引擎 - 高性能 CLOB
pub struct DexEngine {
    /// 所有交易对的订单簿
    orderbooks: Arc<RwLock<HashMap<String, OrderBook>>>,
    /// 数据库（用于持久化）
    database: Option<Arc<Database>>,
}

impl DexEngine {
    /// 创建新的 DEX 引擎
    pub fn new() -> Self {
        Self {
            orderbooks: Arc::new(RwLock::new(HashMap::new())),
            database: None,
        }
    }

    /// 带数据库的构造函数
    pub fn with_database(database: Arc<Database>) -> Self {
        Self {
            orderbooks: Arc::new(RwLock::new(HashMap::new())),
            database: Some(database),
        }
    }

    /// 获取或创建订单簿
    async fn get_or_create_orderbook(&self, symbol: &str) -> OrderBook {
        let mut books = self.orderbooks.write().await;
        
        if !books.contains_key(symbol) {
            // 尝试从数据库加载
            if let Some(db) = &self.database {
                if let Ok(Some(book)) = self.load_orderbook_from_db(db, symbol) {
                    books.insert(symbol.to_string(), book.clone());
                    return book;
                }
            }
            
            // 创建新的订单簿
            let book = OrderBook::new(symbol.to_string());
            books.insert(symbol.to_string(), book.clone());
        }
        
        books.get(symbol).unwrap().clone()
    }

    /// 下限价单
    pub async fn place_limit_order(
        &self,
        symbol: &str,
        owner: [u8; 20],
        side: Side,
        price: u64,
        size: u64,
    ) -> Result<(u128, MatchResult)> {
        let mut books = self.orderbooks.write().await;
        let book = books.entry(symbol.to_string())
            .or_insert_with(|| OrderBook::new(symbol.to_string()));

        let order_id = book.generate_order_id();
        
        let order = Order {
            id: order_id,
            owner,
            price,
            original_size: size,
            remaining_size: size,
            timestamp: 0,  // 将在 add_limit_order 中设置
            side,
            order_type: OrderType::Limit,
        };

        let result = book.add_limit_order(order);

        // 持久化到数据库
        if let Some(db) = &self.database {
            self.persist_match_result(db, symbol, &result)?;
        }

        Ok((order_id, result))
    }

    /// 下市价单
    pub async fn place_market_order(
        &self,
        symbol: &str,
        owner: [u8; 20],
        side: Side,
        size: u64,
    ) -> Result<(u128, MatchResult)> {
        let mut books = self.orderbooks.write().await;
        let book = books.entry(symbol.to_string())
            .or_insert_with(|| OrderBook::new(symbol.to_string()));

        let order_id = book.generate_order_id();
        
        // 市价单使用极端价格确保成交
        let price = match side {
            Side::Bid => u64::MAX,  // 买单：愿意支付任何价格
            Side::Ask => 0,          // 卖单：愿意接受任何价格
        };

        let order = Order {
            id: order_id,
            owner,
            price,
            original_size: size,
            remaining_size: size,
            timestamp: 0,
            side,
            order_type: OrderType::Market,
        };

        let result = book.add_limit_order(order);

        // 市价单不应该有剩余（如果有说明流动性不足）
        if result.remaining_order.is_some() {
            tracing::warn!("Market order partially filled due to insufficient liquidity");
        }

        // 持久化
        if let Some(db) = &self.database {
            self.persist_match_result(db, symbol, &result)?;
        }

        Ok((order_id, result))
    }

    /// 取消订单
    pub async fn cancel_order(
        &self,
        symbol: &str,
        order_id: u128,
        owner: [u8; 20],
    ) -> Result<Order> {
        let mut books = self.orderbooks.write().await;
        
        let book = books.get_mut(symbol)
            .ok_or_else(|| anyhow::anyhow!("OrderBook not found for symbol: {}", symbol))?;

        let cancelled_order = book.cancel_order(order_id, owner)?;

        // 从数据库删除
        if let Some(db) = &self.database {
            self.delete_order_from_db(db, order_id)?;
        }

        Ok(cancelled_order)
    }

    /// 获取订单簿深度
    pub async fn get_orderbook_depth(&self, symbol: &str, depth: usize) -> Result<super::orderbook::OrderBookDepth> {
        let book = self.get_or_create_orderbook(symbol).await;
        Ok(book.get_depth(depth))
    }

    /// 获取订单簿统计
    pub async fn get_orderbook_stats(&self, symbol: &str) -> Result<super::orderbook::OrderBookStats> {
        let book = self.get_or_create_orderbook(symbol).await;
        Ok(book.get_stats())
    }

    /// 获取最优价格
    pub async fn get_best_prices(&self, symbol: &str) -> Result<(Option<u64>, Option<u64>)> {
        let book = self.get_or_create_orderbook(symbol).await;
        Ok((book.best_bid(), book.best_ask()))
    }

    // ==================== 持久化方法 ====================

    /// 持久化匹配结果
    fn persist_match_result(
        &self,
        db: &Database,
        symbol: &str,
        result: &MatchResult,
    ) -> Result<()> {
        // 保存成交记录
        for trade in &result.trades {
            self.save_trade_to_db(db, symbol, trade)?;
        }

        // 保存挂单
        if let Some(ref order) = result.remaining_order {
            self.save_order_to_db(db, order)?;
        }

        // 删除完全成交的订单
        for order_id in &result.filled_orders {
            self.delete_order_from_db(db, *order_id)?;
        }

        // 更新部分成交的订单
        for (order_id, remaining_size) in &result.partially_filled {
            self.update_order_size_in_db(db, *order_id, *remaining_size)?;
        }

        Ok(())
    }

    /// 从数据库加载订单簿
    fn load_orderbook_from_db(&self, db: &Database, symbol: &str) -> Result<Option<OrderBook>> {
        // 这里可以实现从 RocksDB 加载订单簿的逻辑
        // 暂时返回 None，表示从空订单簿开始
        Ok(None)
    }

    /// 保存订单到数据库
    fn save_order_to_db(&self, db: &Database, order: &Order) -> Result<()> {
        // 使用 cf_meta 或新建 cf_orders 存储订单
        let key = format!("order_{}", order.id);
        let value = bincode::serialize(order)
            .context("Failed to serialize order")?;
        
        db.put_meta(&key, &value)?;
        Ok(())
    }

    /// 从数据库删除订单
    fn delete_order_from_db(&self, db: &Database, order_id: u128) -> Result<()> {
        // 从数据库删除订单
        let key = format!("order_{}", order_id);
        // Note: 需要实现 delete_meta 方法
        tracing::debug!("Delete order {} from DB", order_id);
        Ok(())
    }

    /// 更新订单数量
    fn update_order_size_in_db(&self, db: &Database, order_id: u128, remaining_size: u64) -> Result<()> {
        // 更新订单的剩余数量
        tracing::debug!("Update order {} size to {}", order_id, remaining_size);
        Ok(())
    }

    /// 保存成交记录
    fn save_trade_to_db(&self, db: &Database, symbol: &str, trade: &Trade) -> Result<()> {
        let key = format!("trade_{}_{}", symbol, trade.timestamp);
        let value = bincode::serialize(trade)
            .context("Failed to serialize trade")?;
        
        db.put_meta(&key, &value)?;
        Ok(())
    }

    /// 获取最近的成交记录
    pub async fn get_recent_trades(&self, symbol: &str, limit: usize) -> Result<Vec<Trade>> {
        // 这里可以从数据库查询最近的成交记录
        // 暂时返回空列表
        Ok(Vec::new())
    }

}

impl Default for DexEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::orderbook::{price_to_ticks, size_to_lots};

    #[tokio::test]
    async fn test_place_and_match() {
        let engine = DexEngine::new();
        let symbol = "BTC-USDC";
        
        // 下卖单
        let (ask_id, ask_result) = engine.place_limit_order(
            symbol,
            [1u8; 20],
            Side::Ask,
            price_to_ticks(100.0),
            size_to_lots(1.0),
        ).await.unwrap();

        assert_eq!(ask_result.trades.len(), 0);
        assert!(ask_result.remaining_order.is_some());

        // 下买单（匹配）
        let (bid_id, bid_result) = engine.place_limit_order(
            symbol,
            [2u8; 20],
            Side::Bid,
            price_to_ticks(100.0),
            size_to_lots(1.0),
        ).await.unwrap();

        assert_eq!(bid_result.trades.len(), 1);
        assert_eq!(bid_result.filled_orders.len(), 1);
        assert!(bid_result.remaining_order.is_none());
    }

    #[tokio::test]
    async fn test_cancel_order() {
        let engine = DexEngine::new();
        let symbol = "BTC-USDC";
        
        // 下单
        let (order_id, result) = engine.place_limit_order(
            symbol,
            [1u8; 20],
            Side::Bid,
            price_to_ticks(100.0),
            size_to_lots(1.0),
        ).await.unwrap();

        assert!(result.remaining_order.is_some());

        // 取消
        let cancelled = engine.cancel_order(symbol, order_id, [1u8; 20]).await.unwrap();
        assert_eq!(cancelled.id, order_id);

        // 验证订单簿为空
        let depth = engine.get_orderbook_depth(symbol, 10).await.unwrap();
        assert_eq!(depth.bids.len(), 0);
    }

    #[tokio::test]
    async fn test_market_order() {
        let engine = DexEngine::new();
        let symbol = "BTC-USDC";
        
        // 先下限价卖单
        engine.place_limit_order(
            symbol,
            [1u8; 20],
            Side::Ask,
            price_to_ticks(100.0),
            size_to_lots(1.0),
        ).await.unwrap();

        // 下市价买单
        let (_, result) = engine.place_market_order(
            symbol,
            [2u8; 20],
            Side::Bid,
            size_to_lots(1.0),
        ).await.unwrap();

        // 应该完全成交
        assert_eq!(result.trades.len(), 1);
        assert!(result.remaining_order.is_none());
    }
}
