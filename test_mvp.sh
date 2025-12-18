#!/bin/bash

# BIE L1 MVP 测试脚本

set -e

echo "╔═══════════════════════════════════════════════════════════╗"
echo "║              BIE L1 MVP - Test Suite                      ║"
echo "╚═══════════════════════════════════════════════════════════╝"
echo ""

echo "📋 运行测试计划："
echo "  1. 单元测试"
echo "  2. MVP集成测试"
echo "  3. MVP演示程序"
echo ""
echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
echo ""

# 1. 运行单元测试
echo "🧪 [1/3] 运行单元测试..."
echo ""
cargo test --lib --release -- --nocapture
echo ""
echo "✅ 单元测试完成"
echo ""

# 2. 运行MVP集成测试
echo "🧪 [2/3] 运行MVP集成测试..."
echo ""
cargo test --test mvp_test --release -- --nocapture
echo ""
echo "✅ MVP集成测试完成"
echo ""

# 3. 运行演示程序
echo "🎬 [3/3] 运行MVP演示程序..."
echo ""
cargo run --example mvp_demo --release
echo ""

echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
echo ""
echo "✅ 所有测试完成！"
echo ""
echo "💡 下一步："
echo "   • 启动DevNet: ./run_devnet.sh"
echo "   • 查看文档: cat MVP_QUICKSTART.md"
echo ""

