#!/bin/bash

# BIE L1 DevNet 启动脚本

set -e

echo "╔═══════════════════════════════════════════════════════════╗"
echo "║           BIE L1 DevNet - MVP Launcher                    ║"
echo "╚═══════════════════════════════════════════════════════════╝"
echo ""

# 检查是否已编译
if [ ! -f "target/release/bie-node" ]; then
    echo "⚙️  正在编译项目..."
    cargo build --release
    echo "✅ 编译完成"
else
    echo "✅ 使用已编译的二进制文件"
fi

echo ""
echo "🌱 配置Genesis..."

# 如果没有genesis.json，使用示例配置
if [ ! -f "genesis.json" ]; then
    if [ -f "genesis.example.json" ]; then
        echo "📄 复制示例Genesis配置..."
        cp genesis.example.json genesis.json
    else
        echo "💡 将使用默认DevNet配置"
    fi
fi

echo ""
echo "🚀 启动BIE DevNet节点..."
echo ""
echo "配置："
echo "  • 模式: DevNet (强制出块)"
echo "  • 端口: 50051 (gRPC)"
echo "  • 出块时间: 200ms"
echo "  • 共识: BFT (23节点)"
echo ""
echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
echo ""

# 启动节点（强制出块模式）
DEV_AUTO_COMMIT=1 \
NODE_NUMBER=1 \
GRPC_PORT=50051 \
STATE_PATH="bie-devnet-state" \
RUST_LOG=info \
cargo run --release

echo ""
echo "✅ DevNet已停止"

