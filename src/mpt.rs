use rlp::{Decodable, Encodable};
use sha3::{Digest, Keccak256};
use sled::Db;

#[derive(Clone)]
pub struct MptStore {
    db: Db,
}

#[derive(Clone)]
pub struct StateChange {
    pub key: Vec<u8>,
    pub value: Vec<u8>,
}

impl MptStore {
    pub fn open(path: &str) -> Self {
        let db = sled::open(path).unwrap();
        Self { db }
    }
    pub fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        let h = keccak(key);
        self.db.get(h).unwrap().map(|v| v.to_vec())
    }
    pub fn put(&self, key: &[u8], value: &[u8]) {
        let h = keccak(key);
        self.db.insert(h, value.to_vec()).unwrap();
    }
    pub fn apply(&self, changes: Vec<StateChange>) {
        let mut batch = sled::Batch::default();
        for c in changes {
            let h = keccak(&c.key);
            batch.insert(h, c.value);
        }
        self.db.apply_batch(batch).unwrap();
        let _ = self.db.flush();
    }

    pub fn snapshot(&self, to_path: &str) {
        let snap = sled::open(to_path).unwrap();
        let mut batch = sled::Batch::default();
        for item in self.db.iter() {
            let kv = item.unwrap();
            batch.insert(kv.0, kv.1);
        }
        snap.apply_batch(batch).unwrap();
        let _ = snap.flush();
    }

    pub fn restore(&self, from_path: &str) {
        let src = sled::open(from_path).unwrap();
        let mut batch = sled::Batch::default();
        for item in src.iter() {
            let kv = item.unwrap();
            batch.insert(kv.0, kv.1);
        }
        self.db.clear().unwrap();
        self.db.apply_batch(batch).unwrap();
        let _ = self.db.flush();
    }
}

pub fn keccak(data: &[u8]) -> Vec<u8> {
    let mut hasher = Keccak256::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

pub trait TrieCodec: Encodable + Decodable {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn put_get_roundtrip() {
        let store = MptStore::open("test-state");
        store.put(b"key", b"value");
        let v = store.get(b"key").unwrap();
        assert_eq!(v, b"value");
    }
}