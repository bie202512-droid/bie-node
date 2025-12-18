# BIE L1 MVP 架构文档

## 🏗️ 系统架构图

```
┌─────────────────────────────────────────────────────────────────────┐
│                          BIE L1 Blockchain                           │
├─────────────────────────────────────────────────────────────────────┤
│                                                                       │
│  ┌─────────────────────────────────────────────────────────────┐   │
│  │                    Consensus Layer                           │   │
│  │  ┌────────────────────────────────────────────────────────┐ │   │
│  │  │  BFT Consensus (bft_consensus.rs)                      │ │   │
│  │  │  • 23 Accounting Nodes                                 │ │   │
│  │  │  • 200ms Block Time                                    │ │   │
│  │  │  • Quorum: 2f+1 = 16 nodes                            │ │   │
│  │  │  • Phases: Proposal → Prepare → PreCommit → Commit   │ │   │
│  │  └────────────────────────────────────────────────────────┘ │   │
│  └──────────────────────┬──────────────────────────────────────┘   │
│                         │ Commit Trigger                            │
│                         ▼                                            │
│  ┌─────────────────────────────────────────────────────────────┐   │
│  │                   Execution Layer                            │   │
│  │  ┌────────────────────────────────────────────────────────┐ │   │
│  │  │  Executor (executor.rs) ✨NEW                         │ │   │
│  │  │  • process_block(Block) → ExecutionResult             │ │   │
│  │  │  • Transaction Routing                                 │ │   │
│  │  │  • Zero-Gas Check (balance > 0)                       │ │   │
│  │  │  • State Root Computation                             │ │   │
│  │  └────────────────────────────────────────────────────────┘ │   │
│  └──────────┬──────────────────────────┬─────────────────────────┘   │
│             │                          │                             │
│             ▼                          ▼                             │
│  ┌───────────────────────┐  ┌──────────────────────────┐           │
│  │  State Management     │  │  DEX Engine              │           │
│  │  (account.rs) ✨      │  │  (dex.rs)                │           │
│  │                       │  │                          │           │
│  │  Account {            │  │  • OrderBook             │           │
│  │    address            │  │  • Order Matching        │           │
│  │    balance            │  │  • Trade Execution       │           │
│  │    nonce              │  │  • Derivatives           │           │
│  │    assets: Map        │  │  • Oracle                │           │
│  │    is_insured ✨      │  │                          │           │
│  │  }                    │  │  Insurance Hook ✨       │           │
│  │                       │  │  if is_insured:          │           │
│  │  • create_account     │  │    fee = 0.02%           │           │
│  │  • transfer           │  │  else:                   │           │
│  │  • transfer_asset     │  │    fee = 0.04%           │           │
│  │  • toggle_insurance   │  │                          │           │
│  └───────────────────────┘  └──────────────────────────┘           │
│             ▲                                                        │
│             │ Initialize                                             │
│  ┌──────────┴──────────────────────────────────────────────────┐   │
│  │  Genesis Loader (genesis.rs) ✨NEW                          │   │
│  │  • Load from genesis.json                                    │   │
│  │  • Default DevNet config                                     │   │
│  │  • Initialize accounts with assets & insurance status        │   │
│  └─────────────────────────────────────────────────────────────┘   │
│                                                                       │
└─────────────────────────────────────────────────────────────────────┘
```

## 📊 数据流图

### 区块提交流程

```
[Mempool] ──→ [BFT Proposal] ──→ [Prepare] ──→ [PreCommit] ──→ [Commit]
                                                                    │
                                                                    ▼
                                                         ┌──────────────────┐
                                                         │ Executor.        │
                                                         │ process_block()  │
                                                         └────────┬─────────┘
                                                                  │
                    ┌─────────────────────────────────────────────┴─────────┐
                    │                                                         │
                    ▼                                                         ▼
         ┌──────────────────┐                                  ┌────────────────────┐
         │ Transfer         │                                  │ PlaceOrder         │
         │ (原生代币)        │                                  │ (DEX交易)          │
         └────────┬─────────┘                                  └──────────┬─────────┘
                  │                                                       │
                  ▼                                                       ▼
      ┌─────────────────────┐                           ┌──────────────────────────┐
      │ AccountManager.     │                           │ 1. 检查is_insured        │
      │ transfer()          │                           │ 2. 创建订单               │
      │ • 扣除from余额      │                           │ 3. 匹配订单               │
      │ • 增加to余额        │                           │ 4. 计算费用               │
      │                     │                           │    if insured: 0.02%     │
      └─────────────────────┘                           │    else: 0.04%           │
                                                        │ 5. 扣除费用               │
                                                        │ 6. 更新余额               │
                                                        └──────────────────────────┘
```

### Genesis初始化流程

```
[Node Start]
     │
     ▼
[Check genesis.json exists?]
     │
     ├──[Yes]──→ [Load from file]
     │                  │
     │                  ▼
     │          [Parse JSON]
     │                  │
     └──[No]───→ [Generate default config]
                        │
                        ▼
                 [Save to genesis.json]
                        │
                        ▼
         ┌──────────────────────────────┐
         │  GenesisConfig.apply()       │
         │  For each account:           │
         │  1. Create account           │
         │  2. Set balance              │
         │  3. Set is_insured           │
         │  4. Set asset balances       │
         └──────────────┬───────────────┘
                        │
                        ▼
              [Genesis Complete]
                        │
                        ▼
             [Start BFT Consensus]
```

## 🔑 关键数据结构

### Account (account.rs)

```rust
pub struct Account {
    pub address: [u8; 20],           // 账户地址
    pub balance: u128,                // 原生代币余额
    pub nonce: u64,                   // 交易计数器
    pub code: Vec<u8>,                // 合约代码（未来扩展）
    pub assets: HashMap<String, u128>, // 多资产余额 ✨
    pub is_insured: bool,             // FloatSafe保险状态 ✨
}
```

### Transaction (evm.rs)

```rust
pub struct Transaction {
    pub from: [u8; 20],               // 发送方
    pub to: Option<[u8; 20]>,         // 接收方（可选）
    pub input: Vec<u8>,               // 交易数据（包含函数选择器）
    pub gas: u64,                     // Gas限制
    pub gas_price: u64,               // Gas价格
    pub value: u64,                   // 转账金额
    pub data: Vec<u8>,                // 额外数据
}
```

### ExecutionResult (executor.rs)

```rust
pub struct ExecutionResult {
    pub state_root: [u8; 32],         // 新的状态根
    pub gas_used: u64,                // 使用的Gas
    pub success: bool,                // 执行是否成功
    pub logs: Vec<String>,            // 执行日志
}
```

### GenesisConfig (genesis.rs)

```rust
pub struct GenesisConfig {
    pub accounts: Vec<GenesisAccount>,
    pub chain_id: u64,
    pub timestamp: u64,
}

pub struct GenesisAccount {
    pub address: String,              // hex格式
    pub balance: u128,                // 原生余额
    pub is_insured: bool,             // 保险状态 ✨
    pub assets: HashMap<String, u128>, // 资产余额 ✨
}
```

## 🔐 交易编码规范

### 函数选择器（前4字节）

| 选择器 | 十六进制 | 交易类型 |
|--------|----------|----------|
| `[0x01, 0x00, 0x00, 0x00]` | 0x01000000 | PlaceOrder |
| `[0x02, 0x00, 0x00, 0x00]` | 0x02000000 | CancelOrder |
| `[0x03, 0x00, 0x00, 0x00]` | 0x03000000 | ToggleInsurance |
| `[0x04, 0x00, 0x00, 0x00]` | 0x04000000 | TransferAsset |

### PlaceOrder编码格式

```
Offset  | Length | Field
--------|--------|------------------
0-4     | 4      | Selector (0x01000000)
4-5     | 1      | Side (0=Buy, 1=Sell)
5-21    | 16     | Price (u128, little-endian)
21-37   | 16     | Quantity (u128, little-endian)
37-69   | 32     | Base asset (UTF-8, null-padded)
69-101  | 32     | Quote asset (UTF-8, null-padded)
```

### TransferAsset编码格式

```
Offset  | Length | Field
--------|--------|------------------
0-4     | 4      | Selector (0x04000000)
4-20    | 16     | Amount (u128, little-endian)
20-68   | 48     | Asset name (UTF-8, null-padded)
```

## 🚦 执行流程（Executor）

```rust
// 1. 区块处理入口
pub async fn process_block(&self, block: Block) -> ExecutionResult {
    for tx in block.txs {
        execute_transaction(tx).await?;
    }
    compute_state_root().await
}

// 2. 交易执行
async fn execute_transaction(&self, tx: &Transaction) -> Result<String, String> {
    // 2.1 零Gas检查
    if get_balance(&tx.from).await == 0 {
        return Err("Zero balance");
    }
    
    // 2.2 解析交易类型
    let tx_type = parse_tx_type(tx);
    
    // 2.3 路由到处理器
    match tx_type {
        TxType::Transfer => handle_transfer(tx).await,
        TxType::PlaceOrder => handle_place_order(tx).await, // ✨保险钩子在这里
        TxType::CancelOrder => handle_cancel_order(tx).await,
        TxType::ToggleInsurance => handle_toggle_insurance(tx).await,
        TxType::TransferAsset => handle_transfer_asset(tx).await,
        _ => Ok("Unknown tx"),
    }
}

// 3. PlaceOrder处理（保险钩子）
async fn handle_place_order(&self, tx: &Transaction) -> Result<String, String> {
    // 解码订单参数
    let (side, price, quantity, base, quote) = decode_order_params(&tx.input)?;
    
    // 检查保险状态 ✨
    let account = self.account_manager.get_account(&tx.from).await?;
    let is_insured = account.is_insured;
    
    // 创建订单并匹配
    let (order_id, trades) = self.dex_engine.create_order(...).await?;
    
    // 对每笔成交应用费用 ✨
    for trade in trades {
        let fee_rate = if is_insured { 0.0002 } else { 0.0004 };
        let fee = calculate_fee(trade, fee_rate);
        
        info!("💰 Fee: {} (insured: {}, rate: {:.2}%)", 
            fee, is_insured, fee_rate * 100.0);
        
        // 扣除费用
        self.account_manager.transfer(&tx.from, &FEE_POOL, fee).await?;
    }
    
    Ok(format!("Order #{} executed", order_id))
}
```

## 🔄 状态管理

### 内存模型（MVP）

```
BftNode {
    account_manager: Arc<AccountManager> {
        accounts: Arc<RwLock<HashMap<[u8;20], Account>>>
                                        └──> 内存存储
    },
    
    dex_engine: Arc<DexEngine> {
        orderbooks: Arc<RwLock<HashMap<String, OrderBook>>>
                                       └──> 内存存储
    }
}
```

### 持久化（未来）

```
AccountManager {
    accounts: Arc<RwLock<HashMap<...>>>,  // 内存缓存
    storage: MptStore,                     // 持久化层 → RocksDB
}

保存流程:
  account_manager.transfer()
      ↓
  更新内存 HashMap
      ↓
  save_account() → storage.put()
      ↓
  写入 RocksDB
```

## 📈 性能特性

### 并发模型

```
Tokio异步运行时
    ↓
┌───────────────────────────────────┐
│  BFT Consensus Loop (主线程)      │
│  • 200ms interval                 │
│  • propose_block()                │
│  • commit_block()                 │
└────────────┬──────────────────────┘
             │
             ▼
┌────────────────────────────────────┐
│  Executor (同步执行)               │
│  • 串行处理交易                    │
│  • 确保确定性                      │
│  • 无竞态条件                      │
└────────────────────────────────────┘
```

### 锁策略

```
AccountManager {
    accounts: RwLock<HashMap>
    
    读操作:  read().await  → 多读者并发
    写操作:  write().await → 独占锁
}

DexEngine {
    orderbooks: RwLock<HashMap>
    
    读深度:  read().await  → 快速
    下单:    write().await → 独占（确保订单ID唯一）
}
```

## 🎯 MVP约束和权衡

| 特性 | MVP实现 | 生产环境 | 原因 |
|------|---------|----------|------|
| 存储 | 内存HashMap | RocksDB | 快速原型，重启丢失状态可接受 |
| 共识 | 单节点+强制出块 | 多节点BFT | 简化测试，避免网络复杂性 |
| 签名验证 | 简化版 | 完整ECDSA | 专注核心逻辑，安全性后续补充 |
| Gas机制 | 零Gas检查 | 完整Gas计费 | 简化设计，只验证账户活跃 |
| 桥接 | Genesis mint | Hyperlane桥 | Mock外部依赖，专注内部逻辑 |

## 🔬 测试策略

### 测试金字塔

```
                    ┌───────────────┐
                    │ 演示程序       │  mvp_demo.rs
                    │ (可视化)       │
                    └───────────────┘
                    ┌───────────────────┐
                    │ 集成测试           │  mvp_test.rs
                    │ (端到端场景)        │  • Genesis初始化
                    │                   │  • 订单撮合
                    │                   │  • 保险验证
                    └───────────────────┘
         ┌──────────────────────────────────────┐
         │ 单元测试                              │  各模块的tests
         │ (模块级别)                             │  • account_test
         │                                       │  • genesis_test
         │                                       │  • executor_test
         └──────────────────────────────────────┘
```

### 测试覆盖率

- ✅ Genesis加载和应用
- ✅ 账户创建（带/不带保险）
- ✅ 资产转账
- ✅ 订单下单和撮合
- ✅ 保险费率计算
- ✅ 保险状态切换
- ✅ Executor区块处理
- ✅ 交易类型路由

## 🚀 部署架构

### DevNet模式

```
┌──────────────────────────────────┐
│  单节点                           │
│  • DEV_AUTO_COMMIT=1             │
│  • 强制出块（跳过法定人数）        │
│  • 端口: 50051 (gRPC)            │
│  • 存储: bie-devnet-state/       │
│  • Genesis: genesis.json         │
└──────────────────────────────────┘
```

### 未来：多节点TestNet

```
┌──────────┐  ┌──────────┐  ┌──────────┐
│ Node 1   │  │ Node 2   │  │ Node 3   │  ...  (23 nodes)
│ :50051   │──│ :50052   │──│ :50053   │
└──────────┘  └──────────┘  └──────────┘
     │             │             │
     └─────────────┴─────────────┘
               │
         [P2P Gossip]
               │
     ┌─────────▼────────────┐
     │  BFT Consensus       │
     │  • 法定人数: 16      │
     │  • 拜占庭容错: 7     │
     └──────────────────────┘
```

## 📖 模块依赖关系

```
main.rs
  ├─> genesis.rs ✨
  │    └─> account.rs ✨
  │
  ├─> bft_consensus.rs
  │    └─> evm.rs (Block, Transaction)
  │
  ├─> executor.rs ✨
  │    ├─> account.rs ✨
  │    ├─> dex.rs
  │    └─> evm.rs
  │
  ├─> dex.rs
  │    ├─> orderbook.rs
  │    ├─> derivatives.rs
  │    └─> oracle.rs
  │
  └─> state_machine.rs
       ├─> account.rs
       └─> dex.rs
```

**图例：**
- ✨ = MVP新增或修改
- → = 依赖关系
- ├─ = 直接依赖
- └─ = 间接依赖

---

## 🎓 总结

BIE L1 MVP采用**分层架构**设计：

1. **共识层**：BFT保证区块最终性
2. **执行层**：Executor路由和执行交易
3. **状态层**：Account/DEX管理链上状态
4. **初始化层**：Genesis配置启动状态

**核心创新：FloatSafe保险**在执行层通过`is_insured`标志实现差异化费率，体现了原生保险机制的优势。

整个系统确保**确定性**、**可重放性**和**拜占庭容错**，为未来扩展到生产环境奠定了坚实基础。

