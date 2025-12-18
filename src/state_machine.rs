use crate::{account::AccountManager, dex::DexEngine};

#[derive(Clone, Debug)]
pub enum Operation {
    CreateOffer { trader: [u8;20], base: String, quote: String, side: String, order_type: String, price: u128, quantity: u128, timestamp: u64, nonce: u64 },
    CancelOffer { trader: [u8;20], order_id: u64 },
    UpdateMargin { trader: [u8;20], amount: i128 },
    OpenPosition { trader: [u8;20], symbol: String, side: String, size: u128, price: u128, leverage: u32, timestamp: u64 },
    ClosePosition { trader: [u8;20], position_id: u64, price: u128, timestamp: u64 },
    Transfer { from: [u8;20], to: [u8;20], amount: u128 },
    SubmitPrice { symbol: String, price: u128, timestamp: u64, oracle: [u8;20], signature: Vec<u8> },
    LiquidatePosition { position_id: u64, price: u128, timestamp: u64 },
    TransferAsset { from: [u8;20], to: [u8;20], asset: String, amount: u128 },
    CreateVault { vault_id: u128, leader: [u8;20], name: String },
    DepositVault { user: [u8;20], vault_id: u128, amount_usdc: u128 },
    WithdrawVault { user: [u8;20], vault_id: u128, burn_shares: u128 },
}

pub async fn apply_operation(op: Operation, accounts: &AccountManager, dex: &DexEngine) -> Result<(), String> {
    match op {
        Operation::CreateOffer { trader, base, quote, side, order_type, price, quantity, timestamp, nonce } => {
            let pair = crate::orderbook::TradingPair::new(&base, &quote);
            let side = if side.eq_ignore_ascii_case("buy") { crate::orderbook::OrderSide::Buy } else { crate::orderbook::OrderSide::Sell };
            let otype = if order_type.eq_ignore_ascii_case("limit") { crate::orderbook::OrderType::Limit } else { crate::orderbook::OrderType::Market };
            dex.create_order(trader, pair, side, otype, price, quantity, timestamp, nonce).await.map(|_| ())
        }
        Operation::CancelOffer { trader, order_id } => {
            dex.cancel_order_by_id(order_id, trader).await.map(|_| ())
        }
        Operation::UpdateMargin { trader, amount } => {
            dex.update_margin(trader, amount).await.map(|_| ())
        }
        Operation::OpenPosition { trader, symbol, side, size, price, leverage, timestamp } => {
            let side = if side.eq_ignore_ascii_case("long") { crate::derivatives::PositionSide::Long } else { crate::derivatives::PositionSide::Short };
            dex.open_position(trader, symbol, side, size, price, leverage, timestamp).await.map(|_| ())
        }
        Operation::ClosePosition { trader, position_id, price, timestamp } => {
            dex.close_position(trader, position_id, price, timestamp).await.map(|_| ())
        }
        Operation::Transfer { from, to, amount } => {
            accounts.transfer(&from, &to, amount).await
        }
        Operation::TransferAsset { from, to, asset, amount } => {
            // BIE基础币应该使用balance字段，不是assets
            if asset.eq_ignore_ascii_case("BIE") {
                accounts.transfer(&from, &to, amount).await
            } else {
                accounts.transfer_asset(&from, &to, &asset, amount).await
            }
        }
        Operation::CreateVault { vault_id, leader, name } => {
            let vm = crate::vaults::VaultManager::new(accounts.mpt());
            vm.create_vault(vault_id, leader, name).await
        }
        Operation::DepositVault { user, vault_id, amount_usdc } => {
            let vm = crate::vaults::VaultManager::new(accounts.mpt());
            vm.deposit(accounts, user, vault_id, amount_usdc).await.map(|_| ())
        }
        Operation::WithdrawVault { user, vault_id, burn_shares } => {
            let vm = crate::vaults::VaultManager::new(accounts.mpt());
            vm.withdraw(accounts, user, vault_id, burn_shares).await.map(|_| ())
        }
        Operation::SubmitPrice { symbol, price, timestamp, oracle, signature } => {
            dex.submit_price(symbol, price, timestamp, oracle, signature).await.map(|_| ())
        }
        Operation::LiquidatePosition { position_id, price, timestamp } => {
            dex.liquidate_position(position_id, price, timestamp).await
        }
    }
}

pub async fn apply_batch(ops: Vec<Operation>, accounts: &AccountManager, dex: &DexEngine) {
    use tracing::info;
    
    info!("🔄 apply_batch called with {} operations", ops.len());
    
    for (i, op) in ops.iter().enumerate() {
        info!("  Operation {}: {:?}", i + 1, op);
        match apply_operation(op.clone(), accounts, dex).await {
            Ok(_) => info!("  ✅ Operation {} succeeded", i + 1),
            Err(e) => info!("  ❌ Operation {} failed: {}", i + 1, e),
        }
    }
    
    // 自动清算触发：在批次结束后根据最新价格进行检查
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let _ = dex.process_liquidations(now).await;
    
    info!("✅ apply_batch completed");
}
