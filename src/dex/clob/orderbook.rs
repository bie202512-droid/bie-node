// High-Performance In-Memory CLOB (Central Limit Order Book)
// 中央限价订单簿 - 使用 BTreeMap 和 VecDeque 实现
use serde::{Serialize, Deserialize};
use std::collections::{BTreeMap, VecDeque};
use anyhow::{Result, Context};

/// 订单方向
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Side {
    Bid,  // 买单
    Ask,  // 卖单
}

/// 订单类型
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum OrderType {
    Limit,   // 限价单
    Market,  // 市价单
}

/// 订单
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Order {
    pub id: u128,               // 全局唯一ID
    pub owner: [u8; 20],        // 用户地址
    pub price: u64,             // 价格（单位：ticks，1 tick = 0.01 USDC）
    pub original_size: u64,     // 原始数量（单位：lots）
    pub remaining_size: u64,    // 剩余数量
    pub timestamp: u64,         // 时间戳
    pub side: Side,             // 买卖方向
    pub order_type: OrderType,  // 订单类型
}

/// 价格级别（同一价格的所有订单）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceLevel {
    pub orders: VecDeque<Order>,  // FIFO队列
    pub total_size: u64,          // 该价格级别的总数量（缓存）
}

impl PriceLevel {
    pub fn new() -> Self {
        Self {
            orders: VecDeque::new(),
            total_size: 0,
        }
    }

    /// 添加订单到价格级别
    pub fn add_order(&mut self, order: Order) {
        self.total_size = self.total_size.checked_add(order.remaining_size)
            .expect("Total size overflow");
        self.orders.push_back(order);
    }

    /// 从价格级别移除订单
    pub fn remove_order(&mut self, order_id: u128) -> Option<Order> {
        if let Some(pos) = self.orders.iter().position(|o| o.id == order_id) {
            let order = self.orders.remove(pos)?;
            self.total_size = self.total_size.checked_sub(order.remaining_size)
                .expect("Total size underflow");
            Some(order)
        } else {
            None
        }
    }

    /// 更新订单的剩余数量
    pub fn update_order_size(&mut self, order_id: u128, new_remaining: u64) -> Result<()> {
        for order in self.orders.iter_mut() {
            if order.id == order_id {
                let diff = order.remaining_size.checked_sub(new_remaining)
                    .context("Invalid size update")?;
                self.total_size = self.total_size.checked_sub(diff)
                    .context("Total size underflow")?;
                order.remaining_size = new_remaining;
                return Ok(());
            }
        }
        Err(anyhow::anyhow!("Order not found in price level"))
    }

    /// 检查价格级别是否为空
    pub fn is_empty(&self) -> bool {
        self.orders.is_empty()
    }
}

/// 成交记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Trade {
    pub maker_order_id: u128,
    pub taker_order_id: u128,
    pub maker_address: [u8; 20],
    pub taker_address: [u8; 20],
    pub price: u64,
    pub size: u64,
    pub timestamp: u64,
    pub maker_side: Side,
}

/// 匹配结果
#[derive(Debug, Clone)]
pub struct MatchResult {
    pub trades: Vec<Trade>,              // 成交列表
    pub filled_orders: Vec<u128>,        // 完全成交的订单ID
    pub partially_filled: Vec<(u128, u64)>, // 部分成交的订单(ID, 剩余数量)
    pub remaining_order: Option<Order>,  // 未完全成交的部分（挂单）
}

/// 订单簿
#[derive(Clone)]
pub struct OrderBook {
    pub symbol: String,
    // 买单：价格从高到低排序 (BTreeMap 默认升序，我们用 Reverse)
    pub bids: BTreeMap<u64, PriceLevel>,
    // 卖单：价格从低到高排序
    pub asks: BTreeMap<u64, PriceLevel>,
    // 订单ID生成器
    next_order_id: u128,
}

impl OrderBook {
    /// 创建新的订单簿
    pub fn new(symbol: String) -> Self {
        Self {
            symbol,
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            next_order_id: 1,
        }
    }

    /// 生成新的订单ID
    pub fn generate_order_id(&mut self) -> u128 {
        let id = self.next_order_id;
        self.next_order_id = self.next_order_id.checked_add(1)
            .expect("Order ID overflow");
        id
    }

    /// 添加限价单
    pub fn add_limit_order(&mut self, mut order: Order) -> MatchResult {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        
        order.timestamp = timestamp;
        
        // 匹配订单
        self.match_limit_order(order)
    }

    /// 匹配限价单（核心撮合逻辑）
    pub fn match_limit_order(&mut self, mut taker_order: Order) -> MatchResult {
        let mut trades = Vec::new();
        let mut filled_orders = Vec::new();
        let mut partially_filled = Vec::new();
        let timestamp = taker_order.timestamp;

        // 先收集价格列表，避免借用冲突
        let prices: Vec<u64> = match taker_order.side {
            Side::Bid => {
                // 买单：匹配最低卖价
                self.asks.keys().copied().collect()
            }
            Side::Ask => {
                // 卖单：匹配最高买价（反向迭代）
                self.bids.keys().rev().copied().collect()
            }
        };

        // 收集需要删除的空价格级别
        let mut empty_prices = Vec::new();

        // 遍历价格级别进行匹配
        for price in prices {
            // 检查是否可以成交
            let can_match = match taker_order.side {
                Side::Bid => taker_order.price >= price,  // 买单价格 >= 卖单价格
                Side::Ask => taker_order.price <= price,  // 卖单价格 <= 买单价格
            };

            if !can_match {
                break;  // 无法继续匹配
            }

            // 获取该价格级别（根据方向选择正确的簿）
            let opposite_book = match taker_order.side {
                Side::Bid => &mut self.asks,
                Side::Ask => &mut self.bids,
            };

            if let Some(level) = opposite_book.get_mut(&price) {
                // 匹配该价格级别的所有订单（FIFO）
                while let Some(maker_order) = level.orders.front_mut() {
                    if taker_order.remaining_size == 0 {
                        break;
                    }

                    // 计算成交数量
                    let fill_size = std::cmp::min(
                        taker_order.remaining_size,
                        maker_order.remaining_size
                    );

                    // 创建成交记录
                    let trade = Trade {
                        maker_order_id: maker_order.id,
                        taker_order_id: taker_order.id,
                        maker_address: maker_order.owner,
                        taker_address: taker_order.owner,
                        price: maker_order.price,  // 使用 maker 价格
                        size: fill_size,
                        timestamp,
                        maker_side: match taker_order.side {
                            Side::Bid => Side::Ask,
                            Side::Ask => Side::Bid,
                        },
                    };
                    trades.push(trade);

                    // 更新剩余数量
                    taker_order.remaining_size = taker_order.remaining_size
                        .checked_sub(fill_size)
                        .expect("Taker size underflow");
                    
                    maker_order.remaining_size = maker_order.remaining_size
                        .checked_sub(fill_size)
                        .expect("Maker size underflow");

                    level.total_size = level.total_size
                        .checked_sub(fill_size)
                        .expect("Level total size underflow");

                    // 如果 maker 订单完全成交，移除
                    if maker_order.remaining_size == 0 {
                        let filled_order = level.orders.pop_front().unwrap();
                        filled_orders.push(filled_order.id);
                    } else {
                        // 部分成交
                        partially_filled.push((maker_order.id, maker_order.remaining_size));
                        break;  // 该价格级别匹配完成
                    }
                }

                // 如果价格级别为空，标记删除
                if level.is_empty() {
                    empty_prices.push(price);
                }
            }

            if taker_order.remaining_size == 0 {
                break;  // taker 完全成交
            }
        }

        // 删除空的价格级别
        for price in empty_prices {
            match taker_order.side {
                Side::Bid => { self.asks.remove(&price); }
                Side::Ask => { self.bids.remove(&price); }
            }
        }

        // 如果 taker 还有剩余，挂单到订单簿
        let remaining_order = if taker_order.remaining_size > 0 {
            self.insert_order(taker_order.clone());
            Some(taker_order)
        } else {
            None
        };

        MatchResult {
            trades,
            filled_orders,
            partially_filled,
            remaining_order,
        }
    }

    /// 插入订单到订单簿（挂单）
    fn insert_order(&mut self, order: Order) {
        let book = match order.side {
            Side::Bid => &mut self.bids,
            Side::Ask => &mut self.asks,
        };

        book.entry(order.price)
            .or_insert_with(PriceLevel::new)
            .add_order(order);
    }

    /// 取消订单
    pub fn cancel_order(&mut self, order_id: u128, owner: [u8; 20]) -> Result<Order> {
        // 先在买单中查找
        let mut price_to_remove = None;
        let mut found_order = None;
        
        for (price, level) in self.bids.iter_mut() {
            if let Some(order) = level.remove_order(order_id) {
                if order.owner != owner {
                    // 恢复订单（权限检查失败）
                    level.add_order(order);
                    return Err(anyhow::anyhow!("Order owner mismatch"));
                }
                
                found_order = Some(order);
                if level.is_empty() {
                    price_to_remove = Some(*price);
                }
                break;
            }
        }
        
        if let Some(price) = price_to_remove {
            self.bids.remove(&price);
        }
        
        if let Some(order) = found_order {
            return Ok(order);
        }

        // 在卖单中查找
        price_to_remove = None;
        
        for (price, level) in self.asks.iter_mut() {
            if let Some(order) = level.remove_order(order_id) {
                if order.owner != owner {
                    level.add_order(order);
                    return Err(anyhow::anyhow!("Order owner mismatch"));
                }
                
                found_order = Some(order);
                if level.is_empty() {
                    price_to_remove = Some(*price);
                }
                break;
            }
        }
        
        if let Some(price) = price_to_remove {
            self.asks.remove(&price);
        }
        
        found_order.ok_or_else(|| anyhow::anyhow!("Order not found"))
    }

    /// 获取最优买价（Bid）
    pub fn best_bid(&self) -> Option<u64> {
        self.bids.keys().next_back().copied()  // 最高价
    }

    /// 获取最优卖价（Ask）
    pub fn best_ask(&self) -> Option<u64> {
        self.asks.keys().next().copied()  // 最低价
    }

    /// 获取中间价
    pub fn mid_price(&self) -> Option<u64> {
        match (self.best_bid(), self.best_ask()) {
            (Some(bid), Some(ask)) => {
                Some((bid + ask) / 2)
            }
            (Some(bid), None) => Some(bid),
            (None, Some(ask)) => Some(ask),
            (None, None) => None,
        }
    }

    /// 获取订单簿快照（用于API）
    pub fn get_depth(&self, depth: usize) -> OrderBookDepth {
        let bids: Vec<(u64, u64)> = self.bids.iter()
            .rev()  // 从高到低
            .take(depth)
            .map(|(price, level)| (*price, level.total_size))
            .collect();

        let asks: Vec<(u64, u64)> = self.asks.iter()
            .take(depth)
            .map(|(price, level)| (*price, level.total_size))
            .collect();

        OrderBookDepth { bids, asks }
    }

    /// 获取订单簿统计
    pub fn get_stats(&self) -> OrderBookStats {
        let total_bids: u64 = self.bids.values().map(|l| l.total_size).sum();
        let total_asks: u64 = self.asks.values().map(|l| l.total_size).sum();
        let num_bid_orders: usize = self.bids.values().map(|l| l.orders.len()).sum();
        let num_ask_orders: usize = self.asks.values().map(|l| l.orders.len()).sum();

        OrderBookStats {
            symbol: self.symbol.clone(),
            num_bids: self.bids.len(),
            num_asks: self.asks.len(),
            total_bid_size: total_bids,
            total_ask_size: total_asks,
            num_bid_orders,
            num_ask_orders,
            best_bid: self.best_bid(),
            best_ask: self.best_ask(),
            spread: self.get_spread(),
        }
    }

    /// 获取价差
    pub fn get_spread(&self) -> Option<u64> {
        match (self.best_bid(), self.best_ask()) {
            (Some(bid), Some(ask)) => {
                Some(ask.saturating_sub(bid))
            }
            _ => None,
        }
    }

    /// 清空订单簿
    pub fn clear(&mut self) {
        self.bids.clear();
        self.asks.clear();
    }
}

/// 订单簿深度（用于API返回）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderBookDepth {
    pub bids: Vec<(u64, u64)>,  // (价格, 数量)
    pub asks: Vec<(u64, u64)>,
}

/// 订单簿统计
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderBookStats {
    pub symbol: String,
    pub num_bids: usize,
    pub num_asks: usize,
    pub total_bid_size: u64,
    pub total_ask_size: u64,
    pub num_bid_orders: usize,
    pub num_ask_orders: usize,
    pub best_bid: Option<u64>,
    pub best_ask: Option<u64>,
    pub spread: Option<u64>,
}

// ==================== 价格转换工具 ====================

/// 将浮点价格转换为 ticks（1 tick = 0.01 USDC）
pub fn price_to_ticks(price: f64) -> u64 {
    (price * 100.0).round() as u64
}

/// 将 ticks 转换为浮点价格
pub fn ticks_to_price(ticks: u64) -> f64 {
    ticks as f64 / 100.0
}

/// 将浮点数量转换为 lots（1 lot = 0.0001）
pub fn size_to_lots(size: f64) -> u64 {
    (size * 10000.0).round() as u64
}

/// 将 lots 转换为浮点数量
pub fn lots_to_size(lots: u64) -> f64 {
    lots as f64 / 10000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_price_conversion() {
        assert_eq!(price_to_ticks(100.50), 10050);
        assert_eq!(ticks_to_price(10050), 100.50);
        
        assert_eq!(price_to_ticks(0.01), 1);
        assert_eq!(ticks_to_price(1), 0.01);
    }

    #[test]
    fn test_size_conversion() {
        assert_eq!(size_to_lots(1.5), 15000);
        assert_eq!(lots_to_size(15000), 1.5);
        
        assert_eq!(size_to_lots(0.0001), 1);
        assert_eq!(lots_to_size(1), 0.0001);
    }

    #[test]
    fn test_orderbook_creation() {
        let book = OrderBook::new("BTC-USDC".to_string());
        assert_eq!(book.symbol, "BTC-USDC");
        assert_eq!(book.bids.len(), 0);
        assert_eq!(book.asks.len(), 0);
    }

    #[test]
    fn test_insert_and_cancel() {
        let mut book = OrderBook::new("BTC-USDC".to_string());
        
        let order = Order {
            id: 1,
            owner: [1u8; 20],
            price: price_to_ticks(100.0),
            original_size: size_to_lots(1.0),
            remaining_size: size_to_lots(1.0),
            timestamp: 0,
            side: Side::Bid,
            order_type: OrderType::Limit,
        };

        book.insert_order(order.clone());
        assert_eq!(book.bids.len(), 1);

        let cancelled = book.cancel_order(1, [1u8; 20]).unwrap();
        assert_eq!(cancelled.id, 1);
        assert_eq!(book.bids.len(), 0);
    }

    #[test]
    fn test_matching_full_fill() {
        let mut book = OrderBook::new("BTC-USDC".to_string());
        
        // 插入卖单：价格 100.0，数量 1.0
        let ask_order = Order {
            id: book.generate_order_id(),
            owner: [1u8; 20],
            price: price_to_ticks(100.0),
            original_size: size_to_lots(1.0),
            remaining_size: size_to_lots(1.0),
            timestamp: 0,
            side: Side::Ask,
            order_type: OrderType::Limit,
        };
        book.insert_order(ask_order);

        // 插入买单：价格 100.0，数量 1.0（完全匹配）
        let bid_order = Order {
            id: book.generate_order_id(),
            owner: [2u8; 20],
            price: price_to_ticks(100.0),
            original_size: size_to_lots(1.0),
            remaining_size: size_to_lots(1.0),
            timestamp: 0,
            side: Side::Bid,
            order_type: OrderType::Limit,
        };

        let result = book.add_limit_order(bid_order);

        // 验证成交
        assert_eq!(result.trades.len(), 1);
        assert_eq!(result.trades[0].size, size_to_lots(1.0));
        assert_eq!(result.filled_orders.len(), 1);
        assert!(result.remaining_order.is_none());

        // 订单簿应该为空
        assert_eq!(book.asks.len(), 0);
        assert_eq!(book.bids.len(), 0);
    }

    #[test]
    fn test_matching_partial_fill() {
        let mut book = OrderBook::new("BTC-USDC".to_string());
        
        // 插入卖单：价格 100.0，数量 2.0
        let ask_order = Order {
            id: book.generate_order_id(),
            owner: [1u8; 20],
            price: price_to_ticks(100.0),
            original_size: size_to_lots(2.0),
            remaining_size: size_to_lots(2.0),
            timestamp: 0,
            side: Side::Ask,
            order_type: OrderType::Limit,
        };
        book.insert_order(ask_order);

        // 插入买单：价格 100.0，数量 1.0（部分匹配）
        let bid_order = Order {
            id: book.generate_order_id(),
            owner: [2u8; 20],
            price: price_to_ticks(100.0),
            original_size: size_to_lots(1.0),
            remaining_size: size_to_lots(1.0),
            timestamp: 0,
            side: Side::Bid,
            order_type: OrderType::Limit,
        };

        let result = book.add_limit_order(bid_order);

        // 验证成交
        assert_eq!(result.trades.len(), 1);
        assert_eq!(result.trades[0].size, size_to_lots(1.0));
        assert_eq!(result.partially_filled.len(), 1);
        assert_eq!(result.partially_filled[0].1, size_to_lots(1.0));  // 剩余 1.0

        // 卖单应该还剩 1.0
        assert_eq!(book.asks.len(), 1);
        let level = book.asks.get(&price_to_ticks(100.0)).unwrap();
        assert_eq!(level.total_size, size_to_lots(1.0));
    }

    #[test]
    fn test_price_time_priority() {
        let mut book = OrderBook::new("BTC-USDC".to_string());
        
        // 插入两个相同价格的卖单
        let ask1 = Order {
            id: book.generate_order_id(),
            owner: [1u8; 20],
            price: price_to_ticks(100.0),
            original_size: size_to_lots(1.0),
            remaining_size: size_to_lots(1.0),
            timestamp: 1000,
            side: Side::Ask,
            order_type: OrderType::Limit,
        };
        book.insert_order(ask1);

        let ask2 = Order {
            id: book.generate_order_id(),
            owner: [2u8; 20],
            price: price_to_ticks(100.0),
            original_size: size_to_lots(1.0),
            remaining_size: size_to_lots(1.0),
            timestamp: 2000,
            side: Side::Ask,
            order_type: OrderType::Limit,
        };
        book.insert_order(ask2);

        // 买单应该先匹配第一个订单（FIFO）
        let bid_order = Order {
            id: book.generate_order_id(),
            owner: [3u8; 20],
            price: price_to_ticks(100.0),
            original_size: size_to_lots(1.0),
            remaining_size: size_to_lots(1.0),
            timestamp: 3000,
            side: Side::Bid,
            order_type: OrderType::Limit,
        };

        let result = book.add_limit_order(bid_order);

        // 应该匹配第一个订单
        assert_eq!(result.trades.len(), 1);
        assert_eq!(result.trades[0].maker_order_id, 1);  // 第一个订单
    }
}
