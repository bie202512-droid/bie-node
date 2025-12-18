use crate::evm::{Block, Transaction};

// ============== BIE 链配置常量 (根据节点说明.pdf) ==============
// 
// 总产量: 10亿 BIE
// 每年产量: 126,144,000 BIE
// 每块奖励: 8 BIE (2秒一块)
// 
// 奖励分配比例: 55:35:10
// - 记账节点: 55%
// - 生态节点: 35%
// - 候选生态节点: 10%

// 节点数量
pub const ACCOUNTING_NODES: usize = 23;           // 记账节点数
pub const ECOSYSTEM_NODES: usize = 100;           // 生态节点数
pub const CANDIDATE_ECOSYSTEM_NODES: usize = 2000; // 候选生态节点数
pub const COMMITTEE_MEMBERS: usize = 7;            // 委员会成员数

// 质押金额: 100万 BIE (整数，不含小数位)
pub const STAKE_AMOUNT: u64 = 1_000_000;

// 每块奖励: 8 BIE (整数，不含小数位)
pub const BLOCK_REWARD: u64 = 8;

// 区块时间: 2秒 = 2000毫秒
pub const BLOCK_TIME_MS: u64 = 2000;

// 奖励分配比例 (根据节点说明.pdf: 55:35:10)
pub const REWARD_RATIO_ACCOUNTING: u64 = 55;          // 记账节点 55%
pub const REWARD_RATIO_ECOSYSTEM: u64 = 35;           // 生态节点 35%
pub const REWARD_RATIO_CANDIDATE_ECOSYSTEM: u64 = 10; // 候选生态节点 10%

// 退出锁定期: 30天
pub const EXIT_LOCK_DAYS: u64 = 30;

// 投票单位: 10 BIE
pub const VOTE_UNIT: u64 = 10;

// 审核投票通过率
pub const APPROVAL_THRESHOLD: u64 = 50; // 50%

#[derive(Clone, Debug, PartialEq)]
pub enum NodeType {
    Accounting,           // 记账节点
    Ecosystem,            // 生态节点
    CandidateAccounting,  // 候选记账节点
    CandidateEcosystem,   // 候选生态节点
    Committee,            // 委员会成员
}

#[derive(Clone)]
pub struct Validator { 
    pub address: [u8;20], 
    pub stake: u64,
    pub node_type: NodeType,
}

#[derive(Clone)]
pub struct BftConsensus {
    validators: Vec<Validator>,
    idx: usize,
}

impl BftConsensus {
    pub fn new() -> Self {
        // 初始化23个记账节点（根据节点说明文档）
        let mut validators = Vec::new();
        
        // 创建23个记账节点
        for i in 0..ACCOUNTING_NODES {
            let mut address = [0u8; 20];
            address[0] = 1; // 记账节点前缀
            address[19] = i as u8;
            validators.push(Validator { 
                address, 
                stake: STAKE_AMOUNT,
                node_type: NodeType::Accounting,
            });
        }
        
        Self { validators, idx: 0 }
    }
    
    pub fn current(&self) -> &Validator { 
        &self.validators[self.idx % self.validators.len()] 
    }
    
    pub fn rotate(&mut self) { 
        self.idx = (self.idx + 1) % self.validators.len(); 
    }
    
    pub fn propose_block(&mut self, mempool: &super::mempool::Mempool, height: u64) -> Block {
        let leader_address = self.current().address;
        let txs: Vec<Transaction> = mempool.txs.clone();
        self.rotate();
        Block::new(height, txs, leader_address)
    }
    
    // 获取所有记账节点
    pub fn get_accounting_nodes(&self) -> Vec<&Validator> {
        self.validators.iter()
            .filter(|v| v.node_type == NodeType::Accounting)
            .collect()
    }
    
    // 计算区块奖励分配
    pub fn calculate_block_reward(&self) -> u64 {
        BLOCK_REWARD
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn rotation() {
        let mut c = BftConsensus::new();
        let a = c.current().address;
        c.rotate();
        let b = c.current().address;
        assert_ne!(a, b);
    }
    
    #[test]
    fn test_accounting_nodes_count() {
        let c = BftConsensus::new();
        assert_eq!(c.validators.len(), ACCOUNTING_NODES);
        assert_eq!(c.get_accounting_nodes().len(), ACCOUNTING_NODES);
    }
    
    #[test]
    fn test_node_stakes() {
        let c = BftConsensus::new();
        for validator in &c.validators {
            assert_eq!(validator.stake, STAKE_AMOUNT);
            assert_eq!(validator.node_type, NodeType::Accounting);
        }
    }
    
    #[test]
    fn test_block_reward() {
        let c = BftConsensus::new();
        assert_eq!(c.calculate_block_reward(), BLOCK_REWARD);
    }
}