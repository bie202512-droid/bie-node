use serde::{Serialize, Deserialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Vault {
    pub vault_id: u128,
    pub leader: [u8; 20],
    pub name: String,
    pub total_deposited_usdc: u128,
    pub total_equity: u128,
    pub total_shares: u128,
    pub depositors: HashMap<[u8; 20], u128>,
}

impl Vault {
    pub fn share_price(&self) -> f64 {
        if self.total_shares == 0 || self.total_equity == 0 { return 1.0; }
        (self.total_equity as f64) / (self.total_shares as f64)
    }
}

pub struct VaultManager {
    storage: crate::mpt::MptStore,
    vaults: Arc<RwLock<HashMap<u128, Vault>>>,
}

impl VaultManager {
    pub fn new(storage: crate::mpt::MptStore) -> Self {
        Self { storage, vaults: Arc::new(RwLock::new(HashMap::new())) }
    }

    pub async fn create_vault(&self, vault_id: u128, leader: [u8; 20], name: String) -> Result<(), String> {
        let mut vmap = self.vaults.write().await;
        if vmap.contains_key(&vault_id) { return Err("vault exists".into()); }
        let _addr = Self::vault_address(vault_id);
        let acc = self.load_vault(vault_id);
        if acc.is_none() {
            let v = Vault { vault_id, leader, name, total_deposited_usdc: 0, total_equity: 0, total_shares: 0, depositors: HashMap::new() };
            vmap.insert(vault_id, v.clone());
            self.save_vault(&v);
            self.append_index(vault_id);
            Ok(())
        } else { Err("vault exists".into()) }
    }

    pub async fn deposit(&self, accounts: &crate::account::AccountManager, user: [u8; 20], vault_id: u128, amount_usdc: u128) -> Result<u128, String> {
        let mut vmap = self.vaults.write().await;
        let v = vmap.get(&vault_id).cloned().or_else(|| self.load_vault(vault_id)).ok_or("vault not found")?;
        let price = v.share_price();
        let shares = if v.total_shares == 0 { amount_usdc } else { ((amount_usdc as f64) / price) as u128 };
        let addr = Self::vault_address(vault_id);
        accounts.transfer_asset(&user, &addr, "USDT", amount_usdc).await?;
        let mut nv = v.clone();
        nv.total_deposited_usdc = nv.total_deposited_usdc.saturating_add(amount_usdc);
        nv.total_equity = nv.total_equity.saturating_add(amount_usdc);
        nv.total_shares = nv.total_shares.saturating_add(shares);
        let bal = nv.depositors.get(&user).cloned().unwrap_or(0);
        nv.depositors.insert(user, bal.saturating_add(shares));
        vmap.insert(vault_id, nv.clone());
        self.save_vault(&nv);
        Ok(shares)
    }

    pub async fn withdraw(&self, accounts: &crate::account::AccountManager, user: [u8; 20], vault_id: u128, burn_shares: u128) -> Result<u128, String> {
        let mut vmap = self.vaults.write().await;
        let v = vmap.get(&vault_id).cloned().or_else(|| self.load_vault(vault_id)).ok_or("vault not found")?;
        let user_shares = v.depositors.get(&user).cloned().unwrap_or(0);
        if user_shares < burn_shares { return Err("insufficient shares".into()); }
        let price = v.share_price();
        let usdc = ((burn_shares as f64) * price) as u128;
        let addr = Self::vault_address(vault_id);
        accounts.transfer_asset(&addr, &user, "USDT", usdc).await?;
        let mut nv = v.clone();
        nv.total_shares = nv.total_shares.saturating_sub(burn_shares);
        nv.total_equity = nv.total_equity.saturating_sub(usdc);
        nv.depositors.insert(user, user_shares.saturating_sub(burn_shares));
        vmap.insert(vault_id, nv.clone());
        self.save_vault(&nv);
        Ok(usdc)
    }

    pub async fn get_vault(&self, vault_id: u128) -> Option<Vault> {
        let vmap = self.vaults.read().await;
        vmap.get(&vault_id).cloned().or_else(|| self.load_vault(vault_id))
    }

    pub fn vault_address(vault_id: u128) -> [u8; 20] {
        use sha3::{Digest, Keccak256};
        let mut hasher = Keccak256::new();
        hasher.update(b"VAULT");
        hasher.update(&vault_id.to_le_bytes());
        let h = hasher.finalize();
        let mut out = [0u8;20]; out.copy_from_slice(&h[12..32]); out
    }

    fn save_vault(&self, v: &Vault) {
        let key = format!("vault/{}", v.vault_id);
        let val = serde_json::to_vec(v).unwrap();
        self.storage.put(key.as_bytes(), &val);
    }

    fn load_vault(&self, id: u128) -> Option<Vault> {
        let key = format!("vault/{}", id);
        self.storage.get(key.as_bytes()).and_then(|v| serde_json::from_slice(&v).ok())
    }

    fn append_index(&self, id: u128) {
        let key = b"vaults/list".to_vec();
        let mut list: Vec<u128> = self.storage.get(&key).and_then(|v| serde_json::from_slice(&v).ok()).unwrap_or_default();
        if !list.contains(&id) { list.push(id); }
        let _ = self.storage.put(&key, &serde_json::to_vec(&list).unwrap());
    }

    pub fn list_ids(&self) -> Vec<u128> {
        self.storage.get(b"vaults/list").and_then(|v| serde_json::from_slice(&v).ok()).unwrap_or_default()
    }
}
