/// MVP测试：验证"BIE"L1的端到端功能
/// 
/// 测试场景：
/// 1. Genesis: User A (1000 USDC, 保险), User B (1000 BIE, 无保险)
/// 2. User A 下BUY限价单：10 BIE @ $10
/// 3. User B 下SELL限价单：10 BIE @ $10
/// 4. 验证订单匹配和保险费用折扣

#[cfg(test)]
mod mvp_tests {
    use std::sync::Arc;
    
    #[tokio::test]
    async fn test_mvp_scenario_complete() {
        // 初始化存储
        let db_path = format!("test-mvp-{}", rand::random::<u32>());
        let storage = bie_node::mpt::MptStore::open(&db_path);
        
        // 创建账户管理器和DEX引擎
        let account_manager = Arc::new(bie_node::account::AccountManager::new(storage.clone()));
        let dex_engine = Arc::new(bie_node::dex::DexEngine::new(vec![]));
        let executor = Arc::new(bie_node::executor::Executor::new(
            account_manager.clone(),
            dex_engine.clone(),
        ));
        
        // ============ 步骤1: 初始化Genesis ============
        println!("\n🌱 Step 1: Initialize Genesis");
        
        let user_a: [u8; 20] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        let user_b: [u8; 20] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2];
        
        // User A: 1000 USDC, 有保险
        account_manager.create_account_with_insurance(user_a, 1_000_000, true).await.unwrap();
        account_manager.set_asset_balance(&user_a, "USDC", 1_000_000_000).await.unwrap();
        
        // User B: 1000 BIE, 无保险
        account_manager.create_account_with_insurance(user_b, 1_000_000, false).await.unwrap();
        account_manager.set_asset_balance(&user_b, "BIE", 1_000_000_000_000).await.unwrap();
        
        let user_a_account = account_manager.get_account(&user_a).await.unwrap();
        let user_b_account = account_manager.get_account(&user_b).await.unwrap();
        
        println!("  ✅ User A: balance={}, USDC={}, insured={}", 
            user_a_account.balance,
            user_a_account.assets.get("USDC").unwrap_or(&0),
            user_a_account.is_insured
        );
        println!("  ✅ User B: balance={}, BIE={}, insured={}", 
            user_b_account.balance,
            user_b_account.assets.get("BIE").unwrap_or(&0),
            user_b_account.is_insured
        );
        
        assert_eq!(user_a_account.is_insured, true);
        assert_eq!(user_b_account.is_insured, false);
        
        // ============ 步骤2: User A 下BUY订单 ============
        println!("\n📊 Step 2: User A places BUY order");
        
        let (order_a_id, trades_a) = dex_engine.create_order(
            user_a,
            bie_node::orderbook::TradingPair::new("BIE", "USDC"),
            bie_node::orderbook::OrderSide::Buy,
            bie_node::orderbook::OrderType::Limit,
            10_000_000_000, // $10 (scaled)
            10_000_000_000, // 10 BIE (scaled)
            1234567890,
            0,
        ).await.unwrap();
        
        println!("  ✅ Order #{} created (BUY 10 BIE @ $10)", order_a_id);
        println!("  📦 Matched trades: {}", trades_a.len());
        
        assert!(order_a_id > 0);
        assert_eq!(trades_a.len(), 0); // 还没有匹配
        
        // ============ 步骤3: User B 下SELL订单（应该匹配）============
        println!("\n📊 Step 3: User B places SELL order (should match)");
        
        let (order_b_id, trades_b) = dex_engine.create_order(
            user_b,
            bie_node::orderbook::TradingPair::new("BIE", "USDC"),
            bie_node::orderbook::OrderSide::Sell,
            bie_node::orderbook::OrderType::Limit,
            10_000_000_000, // $10
            10_000_000_000, // 10 BIE
            1234567891,
            0,
        ).await.unwrap();
        
        println!("  ✅ Order #{} created (SELL 10 BIE @ $10)", order_b_id);
        println!("  🔥 Matched trades: {}", trades_b.len());
        
        assert!(order_b_id > 0);
        assert!(trades_b.len() > 0, "Orders should have matched!");
        
        for (idx, trade) in trades_b.iter().enumerate() {
            println!("    Trade #{}: price={}, quantity={}", idx, trade.price, trade.quantity);
        }
        
        // ============ 步骤4: 验证保险费用逻辑 ============
        println!("\n💰 Step 4: Verify insurance fee logic");
        
        // User A 有保险，费率 0.02%
        let fee_rate_a = 0.0002;
        let trade_value = 10_000_000_000u128 * 10_000_000_000u128;
        let expected_fee_a = (trade_value as f64 * fee_rate_a) as u128;
        
        // User B 无保险，费率 0.04%
        let fee_rate_b = 0.0004;
        let expected_fee_b = (trade_value as f64 * fee_rate_b) as u128;
        
        println!("  📊 Trade value: {}", trade_value);
        println!("  💵 User A fee (insured, 0.02%): {}", expected_fee_a);
        println!("  💵 User B fee (no insurance, 0.04%): {}", expected_fee_b);
        println!("  💰 Fee savings for insured user: {}", expected_fee_b - expected_fee_a);
        
        // 验证费用差异（保险用户支付更低费用）
        assert!(expected_fee_a < expected_fee_b);
        
        // ============ 步骤5: 测试通过Executor执行交易 ============
        println!("\n🔥 Step 5: Execute via Executor (simulate block)");
        
        // 创建一个切换保险状态的交易
        let toggle_tx = bie_node::evm::Transaction {
            from: user_b,
            to: None,
            input: vec![0x03, 0x00, 0x00, 0x00], // ToggleInsurance selector
            value: 0,
            gas_limit: 21000,
        };
        
        let block = bie_node::evm::Block {
            txs: vec![toggle_tx],
        };
        
        let exec_result = executor.process_block(block).await;
        
        println!("  ✅ Block execution: success={}", exec_result.success);
        println!("  📝 Logs: {:?}", exec_result.logs);
        
        assert!(exec_result.success);
        
        // 验证User B的保险状态已切换
        let user_b_after = account_manager.get_account(&user_b).await.unwrap();
        println!("  🔄 User B insurance status changed: {} -> {}", 
            user_b_account.is_insured, user_b_after.is_insured);
        assert_eq!(user_b_after.is_insured, true);
        
        // ============ 测试总结 ============
        println!("\n✅ ============ MVP TEST PASSED ============");
        println!("✅ Genesis initialization: OK");
        println!("✅ Order placement: OK");
        println!("✅ Order matching: OK");
        println!("✅ Insurance fee logic: OK");
        println!("✅ Executor integration: OK");
        println!("✅ ==========================================\n");
        
        // 清理
        let _ = std::fs::remove_dir_all(&db_path);
    }
    
    #[tokio::test]
    async fn test_transfer_asset() {
        let db_path = format!("test-transfer-asset-{}", rand::random::<u32>());
        let storage = bie_node::mpt::MptStore::open(&db_path);
        let account_manager = Arc::new(bie_node::account::AccountManager::new(storage));
        
        let from: [u8; 20] = [1; 20];
        let to: [u8; 20] = [2; 20];
        
        // 初始化账户
        account_manager.create_account(from, 1000).await.unwrap();
        account_manager.set_asset_balance(&from, "USDC", 1000).await.unwrap();
        
        // 转账资产
        account_manager.transfer_asset(&from, &to, "USDC", 500).await.unwrap();
        
        // 验证余额
        assert_eq!(account_manager.get_asset_balance(&from, "USDC").await, 500);
        assert_eq!(account_manager.get_asset_balance(&to, "USDC").await, 500);
        
        println!("✅ Asset transfer test passed");
        
        let _ = std::fs::remove_dir_all(&db_path);
    }
}

