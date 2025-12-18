/// RocksDB Integration Test
/// 测试完整的持久化流程
use bie_node::{Database, Account, Block, Transaction};
use std::collections::HashMap;
use tempfile::TempDir;

#[test]
fn test_full_block_commit_cycle() {
    // 创建临时数据库
    let temp_dir = TempDir::new().unwrap();
    let db = Database::open(temp_dir.path()).unwrap();
    
    // 创建测试账户
    let alice = [1u8; 20];
    let bob = [2u8; 20];
    
    let mut alice_account = Account {
        address: alice,
        balance: 1000,
        nonce: 0,
        code: vec![],
        assets: HashMap::new(),
        is_insured: false,
    };
    
    let mut bob_account = Account {
        address: bob,
        balance: 500,
        nonce: 0,
        code: vec![],
        assets: HashMap::new(),
        is_insured: false,
    };
    
    // 创建交易
    let tx = Transaction {
        from: alice,
        to: Some(bob),
        input: vec![],
        value: 100,
        gas_limit: 21000,
        gas: 21000,
        gas_price: 1,
        data: vec![],
    };
    
    // 更新账户状态（模拟执行）
    alice_account.balance -= 100;
    alice_account.nonce += 1;
    bob_account.balance += 100;
    
    // 创建区块
    let block = Block {
        height: 1,
        timestamp: 1234567890,
        previous_hash: [0u8; 32],
        state_root: [0u8; 32],
        transactions_root: [0u8; 32],
        transactions: vec![tx.clone()],
        proposer: alice,
        signatures: vec![],
        txs: vec![tx.clone()],
    };
    
    // 准备状态更新
    let mut state_updates = HashMap::new();
    state_updates.insert(alice, alice_account.clone());
    state_updates.insert(bob, bob_account.clone());
    
    // 计算交易哈希
    let tx_hash = vec![0xabu8; 32];
    let transactions = vec![(tx_hash.clone(), tx.clone())];
    
    // 提交区块（原子操作）
    db.commit_block(&block, state_updates, transactions).unwrap();
    
    // 验证：检查最新高度
    assert_eq!(db.get_latest_height().unwrap(), 1);
    
    // 验证：检查区块是否存储
    let stored_block = db.get_block(1).unwrap().unwrap();
    assert_eq!(stored_block.height, 1);
    assert_eq!(stored_block.transactions.len(), 1);
    
    // 验证：检查账户状态是否更新
    let stored_alice = db.get_account(&alice).unwrap().unwrap();
    assert_eq!(stored_alice.balance, 900);
    assert_eq!(stored_alice.nonce, 1);
    
    let stored_bob = db.get_account(&bob).unwrap().unwrap();
    assert_eq!(stored_bob.balance, 600);
    
    // 验证：检查交易是否存储
    let stored_tx = db.get_transaction(&tx_hash).unwrap().unwrap();
    assert_eq!(stored_tx.value, 100);
    
    println!("✅ All assertions passed!");
}

#[test]
fn test_multiple_blocks() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::open(temp_dir.path()).unwrap();
    
    let alice = [1u8; 20];
    
    // 提交多个区块
    for height in 1..=10 {
        let account = Account {
            address: alice,
            balance: height as u128 * 100,
            nonce: height,
            code: vec![],
            assets: HashMap::new(),
            is_insured: false,
        };
        
        let block = Block {
            height,
            timestamp: height,
            previous_hash: [0u8; 32],
            state_root: [0u8; 32],
            transactions_root: [0u8; 32],
            transactions: vec![],
            proposer: alice,
            signatures: vec![],
            txs: vec![],
        };
        
        let mut state_updates = HashMap::new();
        state_updates.insert(alice, account);
        
        db.commit_block(&block, state_updates, vec![]).unwrap();
    }
    
    // 验证最新高度
    assert_eq!(db.get_latest_height().unwrap(), 10);
    
    // 验证所有区块都存储了
    for height in 1..=10 {
        let block = db.get_block(height).unwrap().unwrap();
        assert_eq!(block.height, height);
    }
    
    // 验证账户状态是最新的
    let account = db.get_account(&alice).unwrap().unwrap();
    assert_eq!(account.balance, 1000);
    assert_eq!(account.nonce, 10);
    
    println!("✅ Multiple blocks test passed!");
}

#[test]
fn test_rollback() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::open(temp_dir.path()).unwrap();
    
    let alice = [1u8; 20];
    
    // 提交10个区块
    for height in 1..=10 {
        let account = Account {
            address: alice,
            balance: height as u128 * 100,
            nonce: height,
            code: vec![],
            assets: HashMap::new(),
            is_insured: false,
        };
        
        let block = Block {
            height,
            timestamp: height,
            previous_hash: [0u8; 32],
            state_root: [0u8; 32],
            transactions_root: [0u8; 32],
            transactions: vec![],
            proposer: alice,
            signatures: vec![],
            txs: vec![],
        };
        
        let mut state_updates = HashMap::new();
        state_updates.insert(alice, account);
        
        db.commit_block(&block, state_updates, vec![]).unwrap();
    }
    
    assert_eq!(db.get_latest_height().unwrap(), 10);
    
    // 回滚到高度5
    db.rollback_to_height(5).unwrap();
    
    // 验证最新高度
    assert_eq!(db.get_latest_height().unwrap(), 5);
    
    // 验证区块5存在
    assert!(db.get_block(5).unwrap().is_some());
    
    // 验证区块6-10被删除
    for height in 6..=10 {
        assert!(db.get_block(height).unwrap().is_none());
    }
    
    println!("✅ Rollback test passed!");
}

#[test]
fn test_persistence_across_reopens() {
    let temp_dir = TempDir::new().unwrap();
    let db_path = temp_dir.path();
    
    let alice = [1u8; 20];
    let account = Account {
        address: alice,
        balance: 1000,
        nonce: 1,
        code: vec![],
        assets: HashMap::new(),
        is_insured: false,
    };
    
    // 第一次打开数据库
    {
        let db = Database::open(db_path).unwrap();
        let block = Block {
            height: 1,
            timestamp: 123,
            previous_hash: [0u8; 32],
            state_root: [0u8; 32],
            transactions_root: [0u8; 32],
            transactions: vec![],
            proposer: alice,
            signatures: vec![],
            txs: vec![],
        };
        
        let mut state_updates = HashMap::new();
        state_updates.insert(alice, account.clone());
        
        db.commit_block(&block, state_updates, vec![]).unwrap();
        db.flush().unwrap();
    }
    
    // 第二次打开数据库（模拟重启）
    {
        let db = Database::open(db_path).unwrap();
        
        // 验证数据仍然存在
        assert_eq!(db.get_latest_height().unwrap(), 1);
        
        let stored_account = db.get_account(&alice).unwrap().unwrap();
        assert_eq!(stored_account.balance, 1000);
        assert_eq!(stored_account.nonce, 1);
        
        let stored_block = db.get_block(1).unwrap().unwrap();
        assert_eq!(stored_block.height, 1);
    }
    
    println!("✅ Persistence across reopens test passed!");
}

#[test]
fn test_get_all_accounts() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::open(temp_dir.path()).unwrap();
    
    // 创建多个账户
    let mut accounts = HashMap::new();
    for i in 0..10 {
        let mut address = [0u8; 20];
        address[19] = i;
        
        let account = Account {
            address,
            balance: i as u128 * 100,
            nonce: i,
            code: vec![],
            assets: HashMap::new(),
            is_insured: false,
        };
        
        accounts.insert(address, account.clone());
        db.put_account(&account).unwrap();
    }
    
    // 获取所有账户
    let all_accounts = db.get_all_accounts().unwrap();
    
    // 验证数量
    assert_eq!(all_accounts.len(), 10);
    
    // 验证每个账户
    for (address, account) in accounts {
        let stored = all_accounts.get(&address).unwrap();
        assert_eq!(stored.balance, account.balance);
        assert_eq!(stored.nonce, account.nonce);
    }
    
    println!("✅ Get all accounts test passed!");
}

#[test]
fn test_concurrent_operations() {
    use std::sync::Arc;
    use std::thread;
    
    let temp_dir = TempDir::new().unwrap();
    let db = Arc::new(Database::open(temp_dir.path()).unwrap());
    
    let mut handles = vec![];
    
    // 启动多个线程同时写入
    for i in 0..5 {
        let db_clone = Arc::clone(&db);
        let handle = thread::spawn(move || {
            let mut address = [0u8; 20];
            address[19] = i;
            
            let account = Account {
                address,
                balance: i as u128 * 100,
                nonce: i,
                code: vec![],
                assets: HashMap::new(),
                is_insured: false,
            };
            
            db_clone.put_account(&account).unwrap();
        });
        handles.push(handle);
    }
    
    // 等待所有线程完成
    for handle in handles {
        handle.join().unwrap();
    }
    
    // 验证所有账户都被写入
    let all_accounts = db.get_all_accounts().unwrap();
    assert_eq!(all_accounts.len(), 5);
    
    println!("✅ Concurrent operations test passed!");
}

#[test]
fn test_stats() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::open(temp_dir.path()).unwrap();
    
    // 添加一些数据
    let alice = [1u8; 20];
    let account = Account {
        address: alice,
        balance: 1000,
        nonce: 1,
        code: vec![],
        assets: HashMap::new(),
        is_insured: false,
    };
    
    let block = Block {
        height: 1,
        timestamp: 123,
        previous_hash: [0u8; 32],
        state_root: [0u8; 32],
        transactions_root: [0u8; 32],
        transactions: vec![],
        proposer: alice,
        signatures: vec![],
        txs: vec![],
    };
    
    let mut state_updates = HashMap::new();
    state_updates.insert(alice, account);
    
    db.commit_block(&block, state_updates, vec![]).unwrap();
    
    // 获取统计信息
    let stats = db.get_stats().unwrap();
    
    println!("{}", stats);
    assert!(stats.contains("Latest Height: 1"));
    assert!(stats.contains("Accounts Count: 1"));
    
    println!("✅ Stats test passed!");
}
