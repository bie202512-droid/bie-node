use serde::{Serialize, Deserialize};
use std::collections::{BTreeMap, HashMap};

/// 交易对
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TradingPair {
    pub base: String,   // 基础资产，如 "BTC"
    pub quote: String,  // 计价资产，如 "USDT"
}

impl TradingPair {
    pub fn new(base: &str, quote: &str) -> Self {
        Self {
            base: base.to_string(),
            quote: quote.to_string(),
        }
    }
    
    pub fn symbol(&self) -> String {
        format!("{}/{}", self.base, self.quote)
    }
}

/// 订单方向
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OrderSide {
    Buy,   // 买单
    Sell,  // 卖单
}

/// 订单类型
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OrderType {
    Limit,   // 限价单
    Market,  // 市价单
}

/// 订单状态
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OrderStatus {
    Open,         // 开放
    PartiallyFilled,  // 部分成交
    Filled,       // 完全成交
    Cancelled,    // 已取消
}

/// 订单结构
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
    pub id: u64,
    pub trader: [u8; 20],
    pub pair: TradingPair,
    pub side: OrderSide,
    pub order_type: OrderType,
    pub price: u128,         // 价格（以quote资产计价）
    pub quantity: u128,      // 数量（以base资产计价）
    pub filled_quantity: u128,  // 已成交数量
    pub status: OrderStatus,
    pub timestamp: u64,
    pub nonce: u64,          // 防止重放攻击
}

impl Order {
    pub fn remaining_quantity(&self) -> u128 {
        self.quantity - self.filled_quantity
    }
    
    pub fn is_fully_filled(&self) -> bool {
        self.filled_quantity >= self.quantity
    }
    
    pub fn can_match_with(&self, other: &Order) -> bool {
        // 检查是否可以匹配
        if self.pair != other.pair {
            return false;
        }
        
        if self.side == other.side {
            return false;
        }
        
        match (&self.side, &other.side) {
            (OrderSide::Buy, OrderSide::Sell) => {
                // 买单价格 >= 卖单价格
                self.price >= other.price
            }
            (OrderSide::Sell, OrderSide::Buy) => {
                // 卖单价格 <= 买单价格
                self.price <= other.price
            }
            _ => false,
        }
    }
}

/// 成交记录
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Trade {
    pub id: u64,
    pub pair: TradingPair,
    pub maker_order_id: u64,
    pub taker_order_id: u64,
    pub maker: [u8; 20],
    pub taker: [u8; 20],
    pub side: OrderSide,  // Taker方向
    pub price: u128,
    pub quantity: u128,
    pub timestamp: u64,
}

/// 订单簿的一侧（买单或卖单）
#[derive(Clone, Debug, Serialize, Deserialize)]
struct OrderBookSide {
    // 价格 -> 订单列表（FIFO顺序）
    orders: BTreeMap<u128, Vec<u64>>,
    // 订单ID -> 订单详情
    order_details: HashMap<u64, Order>,
}

impl OrderBookSide {
    fn new() -> Self {
        Self {
            orders: BTreeMap::new(),
            order_details: HashMap::new(),
        }
    }
    
    fn add_order(&mut self, order: Order) {
        let price = order.price;
        let order_id = order.id;
        
        self.orders.entry(price)
            .or_insert_with(Vec::new)
            .push(order_id);
        
        self.order_details.insert(order_id, order);
    }
    
    fn remove_order(&mut self, order_id: u64) -> Option<Order> {
        if let Some(order) = self.order_details.remove(&order_id) {
            if let Some(order_ids) = self.orders.get_mut(&order.price) {
                order_ids.retain(|&id| id != order_id);
                if order_ids.is_empty() {
                    self.orders.remove(&order.price);
                }
            }
            Some(order)
        } else {
            None
        }
    }
    
    fn get_order(&self, order_id: u64) -> Option<&Order> {
        self.order_details.get(&order_id)
    }
    
    fn get_order_mut(&mut self, order_id: u64) -> Option<&mut Order> {
        self.order_details.get_mut(&order_id)
    }
}

/// 原生订单簿
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderBook {
    pub pair: TradingPair,
    buy_side: OrderBookSide,   // 买单簿
    sell_side: OrderBookSide,  // 卖单簿
    next_order_id: u64,
    next_trade_id: u64,
    trades: Vec<Trade>,  // 成交历史
}

impl OrderBook {
    pub fn new(pair: TradingPair) -> Self {
        Self {
            pair,
            buy_side: OrderBookSide::new(),
            sell_side: OrderBookSide::new(),
            next_order_id: 1,
            next_trade_id: 1,
            trades: Vec::new(),
        }
    }
    
    /// 创建订单
    pub fn create_order(
        &mut self,
        trader: [u8; 20],
        side: OrderSide,
        order_type: OrderType,
        price: u128,
        quantity: u128,
        timestamp: u64,
        nonce: u64,
    ) -> Result<(u64, Vec<Trade>), String> {
        let order_id = self.next_order_id;
        self.next_order_id += 1;
        
        let mut order = Order {
            id: order_id,
            trader,
            pair: self.pair.clone(),
            side: side.clone(),
            order_type,
            price,
            quantity,
            filled_quantity: 0,
            status: OrderStatus::Open,
            timestamp,
            nonce,
        };
        
        // 尝试匹配
        let trades = self.match_order(&mut order)?;
        
        // 如果订单未完全成交，添加到订单簿
        if !order.is_fully_filled() {
            match order.side {
                OrderSide::Buy => self.buy_side.add_order(order),
                OrderSide::Sell => self.sell_side.add_order(order),
            }
        }
        
        Ok((order_id, trades))
    }
    
    /// 取消订单
    pub fn cancel_order(&mut self, order_id: u64, trader: [u8; 20]) -> Result<Order, String> {
        // 从买单簿查找
        if let Some(order) = self.buy_side.get_order(order_id) {
            if order.trader != trader {
                return Err("Not order owner".to_string());
            }
            let mut order = self.buy_side.remove_order(order_id)
                .ok_or("Order not found")?;
            order.status = OrderStatus::Cancelled;
            return Ok(order);
        }
        
        // 从卖单簿查找
        if let Some(order) = self.sell_side.get_order(order_id) {
            if order.trader != trader {
                return Err("Not order owner".to_string());
            }
            let mut order = self.sell_side.remove_order(order_id)
                .ok_or("Order not found")?;
            order.status = OrderStatus::Cancelled;
            return Ok(order);
        }
        
        Err("Order not found".to_string())
    }
    
    /// 订单匹配引擎（FIFO，确定性）
    fn match_order(&mut self, taker_order: &mut Order) -> Result<Vec<Trade>, String> {
        let mut trades = Vec::new();
        
        // 选择对手方订单簿
        let opposite_side = match taker_order.side {
            OrderSide::Buy => &mut self.sell_side,
            OrderSide::Sell => &mut self.buy_side,
        };
        
        // 获取可匹配的价格层级
        let mut matched_order_ids = Vec::with_capacity(64);
        
        // 根据Taker方向选择匹配顺序
        let price_levels: Vec<u128> = match taker_order.side {
            OrderSide::Buy => {
                // 买单：从最低卖价开始匹配
                opposite_side.orders.keys().copied().collect()
            }
            OrderSide::Sell => {
                // 卖单：从最高买价开始匹配
                opposite_side.orders.keys().rev().copied().collect()
            }
        };
        
        for price in price_levels {
            // 检查价格是否匹配
            let can_match = match taker_order.side {
                OrderSide::Buy => taker_order.price >= price,
                OrderSide::Sell => taker_order.price <= price,
            };
            
            if !can_match {
                break;
            }
            
            // 获取该价格层级的订单（FIFO）
            if let Some(order_ids) = opposite_side.orders.get(&price).cloned() {
                if matched_order_ids.capacity() < order_ids.len() { matched_order_ids.reserve(order_ids.len() - matched_order_ids.capacity()); }
                for maker_order_id in order_ids {
                    if taker_order.is_fully_filled() {
                        break;
                    }
                    
                    if let Some(maker_order) = opposite_side.get_order_mut(maker_order_id) {
                        // 计算成交数量
                        let taker_remaining = taker_order.remaining_quantity();
                        let maker_remaining = maker_order.remaining_quantity();
                        let trade_quantity = taker_remaining.min(maker_remaining);
                        
                        // 执行成交
                        taker_order.filled_quantity += trade_quantity;
                        maker_order.filled_quantity += trade_quantity;
                        
                        // 更新订单状态
                        if taker_order.is_fully_filled() {
                            taker_order.status = OrderStatus::Filled;
                        } else {
                            taker_order.status = OrderStatus::PartiallyFilled;
                        }
                        
                        if maker_order.is_fully_filled() {
                            maker_order.status = OrderStatus::Filled;
                            matched_order_ids.push(maker_order_id);
                        } else {
                            maker_order.status = OrderStatus::PartiallyFilled;
                        }
                        
                        // 创建成交记录
                        let trade = Trade {
                            id: self.next_trade_id,
                            pair: self.pair.clone(),
                            maker_order_id,
                            taker_order_id: taker_order.id,
                            maker: maker_order.trader,
                            taker: taker_order.trader,
                            side: taker_order.side.clone(),
                            price: maker_order.price,  // 使用Maker价格
                            quantity: trade_quantity,
                            timestamp: taker_order.timestamp,
                        };
                        
                        self.next_trade_id += 1;
                        trades.push(trade.clone());
                        self.trades.push(trade);
                    }
                }
            }
            
            if taker_order.is_fully_filled() {
                break;
            }
        }
        
        // 移除已完全成交的订单
        for order_id in matched_order_ids {
            opposite_side.remove_order(order_id);
        }
        
        Ok(trades)
    }
    
    /// 获取最佳买价
    pub fn best_bid(&self) -> Option<u128> {
        self.buy_side.orders.keys().rev().next().copied()
    }
    
    /// 获取最佳卖价
    pub fn best_ask(&self) -> Option<u128> {
        self.sell_side.orders.keys().next().copied()
    }
    
    /// 获取订单簿深度
    pub fn get_depth(&self, levels: usize) -> (Vec<(u128, u128)>, Vec<(u128, u128)>) {
        let mut bids = Vec::new();
        let mut asks = Vec::new();
        
        // 获取买单深度（从高到低）
        for (&price, order_ids) in self.buy_side.orders.iter().rev().take(levels) {
            let total_quantity: u128 = order_ids.iter()
                .filter_map(|&id| self.buy_side.order_details.get(&id))
                .map(|o| o.remaining_quantity())
                .sum();
            bids.push((price, total_quantity));
        }
        
        // 获取卖单深度（从低到高）
        for (&price, order_ids) in self.sell_side.orders.iter().take(levels) {
            let total_quantity: u128 = order_ids.iter()
                .filter_map(|&id| self.sell_side.order_details.get(&id))
                .map(|o| o.remaining_quantity())
                .sum();
            asks.push((price, total_quantity));
        }
        
        (bids, asks)
    }
    
    /// 获取所有开放订单
    pub fn get_open_orders(&self, trader: Option<[u8; 20]>) -> Vec<Order> {
        let mut orders = Vec::new();
        
        // 收集买单
        for order in self.buy_side.order_details.values() {
            if order.status == OrderStatus::Open || order.status == OrderStatus::PartiallyFilled {
                if trader.is_none() || trader == Some(order.trader) {
                    orders.push(order.clone());
                }
            }
        }
        
        // 收集卖单
        for order in self.sell_side.order_details.values() {
            if order.status == OrderStatus::Open || order.status == OrderStatus::PartiallyFilled {
                if trader.is_none() || trader == Some(order.trader) {
                    orders.push(order.clone());
                }
            }
        }
        
        orders
    }
    
    /// 获取最近的成交记录
    pub fn get_recent_trades(&self, limit: usize) -> Vec<Trade> {
        self.trades.iter()
            .rev()
            .take(limit)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_create_trading_pair() {
        let pair = TradingPair::new("BTC", "USDT");
        assert_eq!(pair.symbol(), "BTC/USDT");
    }
    
    #[test]
    fn test_order_matching_basic() {
        let pair = TradingPair::new("BTC", "USDT");
        let mut orderbook = OrderBook::new(pair);
        
        let alice = [1u8; 20];
        let bob = [2u8; 20];
        
        // Alice下卖单：1 BTC @ 50000 USDT
        let (_order_id1, trades1) = orderbook.create_order(
            alice,
            OrderSide::Sell,
            OrderType::Limit,
            50000,
            1,
            1000,
            1,
        ).unwrap();
        
        assert_eq!(trades1.len(), 0);  // 没有匹配
        assert_eq!(orderbook.best_ask(), Some(50000));
        
        // Bob下买单：1 BTC @ 50000 USDT（匹配）
        let (_order_id2, trades2) = orderbook.create_order(
            bob,
            OrderSide::Buy,
            OrderType::Limit,
            50000,
            1,
            1001,
            1,
        ).unwrap();
        
        assert_eq!(trades2.len(), 1);  // 产生1笔成交
        assert_eq!(trades2[0].price, 50000);
        assert_eq!(trades2[0].quantity, 1);
        assert_eq!(trades2[0].maker, alice);
        assert_eq!(trades2[0].taker, bob);
    }
    
    #[test]
    fn test_partial_fill() {
        let pair = TradingPair::new("ETH", "USDT");
        let mut orderbook = OrderBook::new(pair);
        
        let alice = [1u8; 20];
        let bob = [2u8; 20];
        
        // Alice卖5 ETH @ 3000
        orderbook.create_order(
            alice,
            OrderSide::Sell,
            OrderType::Limit,
            3000,
            5,
            1000,
            1,
        ).unwrap();
        
        // Bob买2 ETH @ 3000（部分成交）
        let (_order_id, trades) = orderbook.create_order(
            bob,
            OrderSide::Buy,
            OrderType::Limit,
            3000,
            2,
            1001,
            1,
        ).unwrap();
        
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].quantity, 2);  // 只成交2 ETH
        
        // Alice的订单应该还剩3 ETH
        let depth = orderbook.get_depth(10);
        assert_eq!(depth.1[0].1, 3);  // 卖单还有3 ETH
    }
    
    #[test]
    fn test_price_priority() {
        let pair = TradingPair::new("BTC", "USDT");
        let mut orderbook = OrderBook::new(pair);
        
        let alice = [1u8; 20];
        let bob = [2u8; 20];
        let charlie = [3u8; 20];
        
        // 创建多个卖单，不同价格
        orderbook.create_order(alice, OrderSide::Sell, OrderType::Limit, 50000, 1, 1000, 1).unwrap();
        orderbook.create_order(bob, OrderSide::Sell, OrderType::Limit, 49000, 1, 1001, 1).unwrap();
        orderbook.create_order(charlie, OrderSide::Sell, OrderType::Limit, 51000, 1, 1002, 1).unwrap();
        
        assert_eq!(orderbook.best_ask(), Some(49000));  // 最低价格优先
    }
    
    #[test]
    fn test_cancel_order() {
        let pair = TradingPair::new("BTC", "USDT");
        let mut orderbook = OrderBook::new(pair);
        
        let alice = [1u8; 20];
        
        let (order_id, _) = orderbook.create_order(
            alice,
            OrderSide::Buy,
            OrderType::Limit,
            50000,
            1,
            1000,
            1,
        ).unwrap();
        
        assert_eq!(orderbook.best_bid(), Some(50000));
        
        // 取消订单
        let cancelled = orderbook.cancel_order(order_id, alice).unwrap();
        assert_eq!(cancelled.status, OrderStatus::Cancelled);
        assert_eq!(orderbook.best_bid(), None);
    }
}

