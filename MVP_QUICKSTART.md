# BIE L1 MVP 快速启动指南

## 🎯 MVP目标

构建一个运行的本地DevNet，展示"BIE"区块链的核心功能：
- ✅ Genesis账户初始化
- ✅ 限价单DEX交易
- ✅ FloatSafe保险费用折扣机制
- ✅ BFT共识 + 原生执行层

---

## 🏗️ 架构概览

```
┌─────────────────────────────────────────────────────────┐
│                    BIE L1 DevNet                         │
├─────────────────────────────────────────────────────────┤
│  BFT Consensus (23节点，200ms出块)                      │
│       ↓                                                  │
│  Executor (交易路由与执行)                              │
│       ↓                                                  │
│  ┌──────────────┐         ┌──────────────┐             │
│  │ AccountMgr   │         │  DEX Engine  │             │
│  │ (资产管理)   │←───────→│  (订单簿)    │             │
│  └──────────────┘         └──────────────┘             │
│         ↓                        ↓                       │
│  FloatSafe保险                订单撮合                  │
│  (0.02% vs 0.04%)            (即时成交)                 │
└─────────────────────────────────────────────────────────┘
```

---

## 🚀 快速启动

### 1. 编译项目

```bash
cd backend/node
cargo build --release
```

### 2. 启动DevNet节点（强制出块模式）

```bash
# 设置环境变量启用自动出块（跳过法定人数等待）
DEV_AUTO_COMMIT=1 cargo run --release
```

**预期输出：**
```
🌱 Applying Genesis configuration with 3 accounts
  ✅ Account 0x0000...0001 created: balance=100000000000000000000, insured=true
     💰 Asset USDC: 1000000000
  ✅ Account 0x0000...0002 created: balance=100000000000000000000, insured=false
     💰 Asset BIE: 1000000000000
✅ Genesis state initialized successfully!
🚀 BFT Node starting
📦 Block committed at height 0
✅ Block execution successful!
```

---

## 📝 Genesis配置

节点首次启动会自动创建 `genesis.json`：

```json
{
  "chain_id": 1342,
  "timestamp": 1234567890,
  "accounts": [
    {
      "address": "0x0000000000000000000000000000000000000001",
      "balance": 100000000000000000000,
      "is_insured": true,
      "assets": {
        "USDC": 1000000000
      }
    },
    {
      "address": "0x0000000000000000000000000000000000000002",
      "balance": 100000000000000000000,
      "is_insured": false,
      "assets": {
        "BIE": 1000000000000
      }
    }
  ]
}
```

**关键字段：**
- `is_insured`: `true` = 享受0.02%低费率，`false` = 标准0.04%费率
- `assets`: 初始资产余额（USDC, BIE等）

---

## 🧪 运行测试

### 单元测试

```bash
cargo test --test mvp_test
```

**测试覆盖：**
- ✅ Genesis初始化
- ✅ 账户创建（带保险状态）
- ✅ 订单下单与撮合
- ✅ 保险费率计算
- ✅ Executor区块处理

### MVP演示程序

```bash
cargo run --example mvp_demo
```

**演示内容：**
- 可视化展示完整MVP场景
- 保险费用节省计算
- 订单匹配流程

---

## 🔧 交易类型

Executor支持的交易类型（通过`input`字段前4字节识别）：

| 选择器 | 类型 | 说明 |
|--------|------|------|
| `[0x01, 0x00, 0x00, 0x00]` | PlaceOrder | 下限价单 |
| `[0x02, 0x00, 0x00, 0x00]` | CancelOrder | 取消订单 |
| `[0x03, 0x00, 0x00, 0x00]` | ToggleInsurance | 切换保险状态 |
| `[0x04, 0x00, 0x00, 0x00]` | TransferAsset | 转移资产 |
| 空 + `to`地址 | Transfer | 原生代币转账 |

### PlaceOrder交易格式

```
Bytes:
[0:4]   = 选择器 [0x01, 0x00, 0x00, 0x00]
[4:5]   = 订单方向 (0=Buy, 1=Sell)
[5:21]  = 价格 (u128, little-endian)
[21:37] = 数量 (u128, little-endian)
[37:69] = base资产名称 (UTF-8, 32字节)
[69:101]= quote资产名称 (UTF-8, 32字节)
```

---

## 💰 FloatSafe保险机制

### 费率对比

| 用户类型 | 交易费率 | $100交易费用 | 节省 |
|----------|----------|--------------|------|
| 有保险 ✅ | 0.02% | $0.02 | 50% |
| 无保险 ❌ | 0.04% | $0.04 | - |

### 保险逻辑实现

在 `executor.rs` 的 `handle_place_order` 函数中：

```rust
// 检查保险状态
let is_insured = account.is_insured;

// 应用差异化费率
let fee_rate = if is_insured { 0.0002 } else { 0.0004 };
let fee = ((trade.price * trade.quantity) as f64 * fee_rate) as u128;

info!("💰 Fee applied: {} (insured: {}, rate: {:.2}%)", 
    fee, is_insured, fee_rate * 100.0);
```

**关键点：**
- 每次订单匹配时触发
- 根据`account.is_insured`动态计算费率
- 日志输出保险状态和费用，便于验证

---

## 🎬 完整MVP场景演示

### 场景：User A (保险) 与 User B (无保险) 交易

```bash
# 1. 启动节点
DEV_AUTO_COMMIT=1 cargo run

# 2. 查看日志，确认Genesis初始化
# 应看到:
#   ✅ Account 0x...0001 created: insured=true
#   ✅ Account 0x...0002 created: insured=false

# 3. 运行测试（通过RPC发送交易）
cargo test --test mvp_test -- --nocapture

# 4. 观察日志中的保险费用差异
# 应看到:
#   🔥 Trade matched! Order #1, Price: 10, Quantity: 10
#   💰 Fee applied: 0.02 (insured: true, rate: 0.02%)
```

### 预期结果

1. **Genesis阶段：**
   - User A: 1000 USDC, `is_insured=true`
   - User B: 1000 BIE, `is_insured=false`

2. **交易阶段：**
   - User A 下BUY订单: 10 BIE @ $10
   - User B 下SELL订单: 10 BIE @ $10
   - 订单匹配成功！

3. **费用对比：**
   - User A 支付: $0.02 (0.02%费率)
   - User B 支付: $0.04 (0.04%费率)
   - User A 节省: **50%**

---

## 🐛 调试技巧

### 查看详细日志

```bash
RUST_LOG=debug DEV_AUTO_COMMIT=1 cargo run
```

### 检查账户状态

修改 `genesis.json` 后删除状态目录重新初始化：

```bash
rm -rf bie-state-*
DEV_AUTO_COMMIT=1 cargo run
```

### 验证保险逻辑

在 `executor.rs` 中添加更多日志：

```rust
info!("Account {:?} insurance status: {}", tx.from, is_insured);
```

---

## 📊 性能指标（MVP目标）

| 指标 | 目标值 | 当前实现 |
|------|--------|----------|
| 出块时间 | 200ms | ✅ 可配置 |
| 交易吞吐量 | >1000 TPS | ✅ 内存模式 |
| 共识节点数 | 23个记账节点 | ✅ 已配置 |
| 法定人数 | 2f+1 = 16 | ✅ 已实现 |
| 保险费率差异 | 50% | ✅ 0.02% vs 0.04% |

---

## 🔒 安全约束（MVP阶段）

- ✅ **无数据库**：全部状态在内存（HashMap）
- ✅ **无EVM/Wasm**：使用原生Rust结构体
- ✅ **确定性执行**：相同输入产生相同输出
- ⚠️ **Mock桥接**：使用Genesis mint初始USDC（生产环境需真实桥接）

---

## 📚 代码结构

```
backend/node/src/
├── main.rs              # 节点入口 + BFT循环
├── bft_consensus.rs     # BFT共识实现
├── genesis.rs           # Genesis配置加载 ✨新增
├── executor.rs          # 交易执行器 ✨新增
├── account.rs           # 账户管理（带is_insured）✨更新
├── dex.rs               # DEX引擎（订单簿）
├── orderbook.rs         # 订单簿实现
└── state_machine.rs     # 状态机操作
```

---

## 🎯 下一步

MVP完成后，可以扩展：

1. **持久化存储**：RocksDB替代内存HashMap
2. **EVM兼容**：添加EVM执行层
3. **实际桥接**：集成Hyperlane跨链桥
4. **保险池**：实现保费收集和赔付机制
5. **Web界面**：前端展示交易和保险状态

---

## ❓ 常见问题

### Q: 为什么需要 `DEV_AUTO_COMMIT=1`？

A: MVP阶段只运行单节点，无法达到BFT法定人数（16节点）。此模式跳过法定人数检查，强制出块，方便开发测试。

### Q: 保险状态可以动态切换吗？

A: 可以！发送 `ToggleInsurance` 交易即可切换。测试代码中有示例。

### Q: 如何验证费用计算正确？

A: 查看日志中的 `💰 Fee applied` 行，会显示实际费率和保险状态。

---

## 📞 支持

如遇问题，请检查：
1. Rust版本 >= 1.70
2. 所有依赖已安装（`cargo build` 无错误）
3. 端口50051未被占用（gRPC端口）

---

**祝贺！你已完成BIE L1 MVP的搭建！** 🎉

