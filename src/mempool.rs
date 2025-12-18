use crate::evm::Transaction;
use crate::state_machine::Operation;
use sha3::{Digest, Keccak256};
use std::collections::HashSet;

#[derive(Clone)]
pub struct Mempool {
    pub txs: Vec<Transaction>,
}

impl Mempool {
    pub fn new() -> Self { Self { txs: Vec::new() } }
    pub fn push(&mut self, tx: Transaction) { self.txs.push(tx); }
    pub fn clear(&mut self) { self.txs.clear(); }
}

#[derive(Clone)]
pub struct OpMempool {
    pub ops: Vec<Operation>,
    pub seen: HashSet<[u8;32]>,
}

impl OpMempool {
    pub fn new() -> Self { Self { ops: Vec::new(), seen: HashSet::new() } }
    pub fn push(&mut self, op: Operation) { self.ops.push(op); }
    pub fn push_dedup(&mut self, op: Operation) -> bool {
        let h = Self::hash_operation(&op);
        if self.seen.insert(h) {
            self.ops.push(op);
            true
        } else {
            false
        }
    }
    pub fn drain(&mut self) -> Vec<Operation> {
        let out = self.ops.clone();
        self.ops.clear();
        self.seen.clear();
        out
    }

        fn hash_operation(op: &Operation) -> [u8;32] {
            let mut hasher = Keccak256::new();
            match op {
            Operation::CreateOffer { trader, base, quote, side, order_type, price, quantity, timestamp, nonce } => {
                hasher.update(b"CreateOffer");
                hasher.update(trader);
                hasher.update(base.as_bytes());
                hasher.update(quote.as_bytes());
                hasher.update(side.as_bytes());
                hasher.update(order_type.as_bytes());
                hasher.update(&price.to_le_bytes());
                hasher.update(&quantity.to_le_bytes());
                hasher.update(&timestamp.to_le_bytes());
                hasher.update(&nonce.to_le_bytes());
            }
            Operation::CancelOffer { trader, order_id } => {
                hasher.update(b"CancelOffer");
                hasher.update(trader);
                hasher.update(&order_id.to_le_bytes());
            }
            Operation::UpdateMargin { trader, amount } => {
                hasher.update(b"UpdateMargin");
                hasher.update(trader);
                hasher.update(&amount.to_le_bytes());
            }
            Operation::OpenPosition { trader, symbol, side, size, price, leverage, timestamp } => {
                hasher.update(b"OpenPosition");
                hasher.update(trader);
                hasher.update(symbol.as_bytes());
                hasher.update(side.as_bytes());
                hasher.update(&size.to_le_bytes());
                hasher.update(&price.to_le_bytes());
                hasher.update(&leverage.to_le_bytes());
                hasher.update(&timestamp.to_le_bytes());
            }
            Operation::ClosePosition { trader, position_id, price, timestamp } => {
                hasher.update(b"ClosePosition");
                hasher.update(trader);
                hasher.update(&position_id.to_le_bytes());
                hasher.update(&price.to_le_bytes());
                hasher.update(&timestamp.to_le_bytes());
            }
            Operation::Transfer { from, to, amount } => {
                hasher.update(b"Transfer");
                hasher.update(from);
                hasher.update(to);
                hasher.update(&amount.to_le_bytes());
            }
            Operation::SubmitPrice { symbol, price, timestamp, oracle, signature } => {
                hasher.update(b"SubmitPrice");
                hasher.update(symbol.as_bytes());
                hasher.update(&price.to_le_bytes());
                hasher.update(&timestamp.to_le_bytes());
                hasher.update(oracle);
                hasher.update(signature);
            }
            Operation::LiquidatePosition { position_id, price, timestamp } => {
                hasher.update(b"LiquidatePosition");
                hasher.update(&position_id.to_le_bytes());
                hasher.update(&price.to_le_bytes());
                hasher.update(&timestamp.to_le_bytes());
            }
            Operation::TransferAsset { from, to, asset, amount } => {
                hasher.update(b"TransferAsset");
                hasher.update(from);
                hasher.update(to);
                hasher.update(asset.as_bytes());
                hasher.update(&amount.to_le_bytes());
            }
            Operation::CreateVault { vault_id, leader, name } => {
                hasher.update(b"CreateVault");
                hasher.update(&vault_id.to_le_bytes());
                hasher.update(leader);
                hasher.update(name.as_bytes());
            }
            Operation::DepositVault { user, vault_id, amount_usdc } => {
                hasher.update(b"DepositVault");
                hasher.update(user);
                hasher.update(&vault_id.to_le_bytes());
                hasher.update(&amount_usdc.to_le_bytes());
            }
            Operation::WithdrawVault { user, vault_id, burn_shares } => {
                hasher.update(b"WithdrawVault");
                hasher.update(user);
                hasher.update(&vault_id.to_le_bytes());
                hasher.update(&burn_shares.to_le_bytes());
            }
            }
            let out = hasher.finalize();
            let mut h = [0u8;32];
            h.copy_from_slice(&out[..]);
            h
        }
}
