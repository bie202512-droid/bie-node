use crate::evm::Block;
use sha3::{Digest, Keccak256};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use k256::ecdsa::{SigningKey, Signature, signature::Signer};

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

// 质押金额: 100万 BIE (整数)
pub const STAKE_AMOUNT: u64 = 1_000_000;

// 每块奖励: 8 BIE (整数)
pub const BLOCK_REWARD: u64 = 8;

// 区块时间: 2秒 = 2000毫秒
pub const BLOCK_TIME_MS: u64 = 2000;

// 奖励分配比例 (根据节点说明.pdf: 55:35:10)
pub const REWARD_RATIO_ACCOUNTING: u64 = 55;          // 记账节点 55%
pub const REWARD_RATIO_ECOSYSTEM: u64 = 35;           // 生态节点 35%
pub const REWARD_RATIO_CANDIDATE_ECOSYSTEM: u64 = 10; // 候选生态节点 10%

#[derive(Clone, Debug, PartialEq)]
pub enum NodeType {
    Accounting,           // 记账节点
    Ecosystem,            // 生态节点
    CandidateAccounting,  // 候选记账节点
    CandidateEcosystem,   // 候选生态节点
    Committee,            // 委员会成员
}

#[derive(Clone, Debug)]
pub struct Validator { 
    pub address: [u8; 20], 
    pub stake: u64,
    pub node_type: NodeType,
    pub public_key: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConsensusPhase {
    Proposal,
    Prepare,
    PreCommit,
    Commit,
    ViewChange,
}

#[derive(Clone, Debug)]
pub struct VoteMessage {
    pub validator: [u8; 20],
    pub signature: Vec<u8>,
    pub view: u64,
    pub height: u64,
    pub block_hash: [u8; 32],
    pub phase: ConsensusPhase,
}

#[derive(Clone, Debug)]
pub struct ProposalMessage {
    pub view: u64,
    pub height: u64,
    pub block: Block,
    pub block_hash: [u8; 32],
    pub proposer: [u8; 20],
    pub signature: Vec<u8>,
}

pub struct BftConsensus {
    // 验证者集合
    validators: Arc<RwLock<Vec<Validator>>>,
    
    // 当前视图和高度
    current_view: Arc<RwLock<u64>>,
    current_height: Arc<RwLock<u64>>,
    
    // 当前阶段
    current_phase: Arc<RwLock<ConsensusPhase>>,
    
    // 投票收集
    prepare_votes: Arc<RwLock<HashMap<[u8; 32], Vec<VoteMessage>>>>,
    precommit_votes: Arc<RwLock<HashMap<[u8; 32], Vec<VoteMessage>>>>,
    commit_votes: Arc<RwLock<HashMap<[u8; 32], Vec<VoteMessage>>>>,
    
    // 当前提案
    current_proposal: Arc<RwLock<Option<ProposalMessage>>>,
    
    // 本节点信息
    node_address: [u8; 20],
    signing_key: SigningKey,
    
    // 已提交的区块
    committed_blocks: Arc<RwLock<HashMap<u64, ([u8; 32], Block)>>>,
    
    // 拜占庭容错参数
    quorum_size: usize, // 2f + 1
}

impl BftConsensus {
    pub fn new(node_address: [u8; 20], signing_key: SigningKey) -> Self {
        // 初始化23个记账节点
        let mut validators = Vec::new();
        
        for i in 0..ACCOUNTING_NODES {
            let mut address = [0u8; 20];
            address[0] = 1; // 记账节点前缀
            address[19] = i as u8;
            
            // 生成模拟公钥（实际应该从配置加载）
            let public_key = vec![0u8; 33]; // 简化的公钥
            
            validators.push(Validator { 
                address, 
                stake: STAKE_AMOUNT,
                node_type: NodeType::Accounting,
                public_key,
            });
        }
        
        let total_validators = validators.len();
        // 拜占庭容错: 需要 2f + 1 个节点，其中 f 是容忍的故障节点数
        // 对于 23 个节点: f = 7, quorum = 16
        let f = (total_validators - 1) / 3;
        let quorum_size = 2 * f + 1;
        
        Self {
            validators: Arc::new(RwLock::new(validators)),
            current_view: Arc::new(RwLock::new(0)),
            current_height: Arc::new(RwLock::new(0)),
            current_phase: Arc::new(RwLock::new(ConsensusPhase::Proposal)),
            prepare_votes: Arc::new(RwLock::new(HashMap::new())),
            precommit_votes: Arc::new(RwLock::new(HashMap::new())),
            commit_votes: Arc::new(RwLock::new(HashMap::new())),
            current_proposal: Arc::new(RwLock::new(None)),
            node_address,
            signing_key,
            committed_blocks: Arc::new(RwLock::new(HashMap::new())),
            quorum_size,
        }
    }
    
    // 计算区块哈希
    pub fn compute_block_hash(block: &Block) -> [u8; 32] {
        let mut hasher = Keccak256::new();
        
        // 简化的区块哈希计算
        hasher.update(&block.height.to_le_bytes());
        hasher.update(&block.timestamp.to_le_bytes());
        hasher.update(&block.previous_hash);
        hasher.update(&block.transactions.len().to_le_bytes());
        for tx in &block.transactions {
            hasher.update(&tx.from);
            if let Some(to) = &tx.to {
                hasher.update(to);
            }
            hasher.update(&tx.input);
        }
        
        let result = hasher.finalize();
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&result);
        hash
    }
    
    // 签名消息
    fn sign_message(&self, data: &[u8]) -> Vec<u8> {
        let signature: Signature = self.signing_key.sign(data);
        signature.to_bytes().to_vec()
    }
    
    // 验证签名
    fn verify_signature(&self, _data: &[u8], signature: &[u8], public_key: &[u8]) -> bool {
        if signature.len() != 64 || public_key.len() < 33 {
            return false;
        }
        
        // 简化的签名验证（实际应该使用真实的公钥验证）
        // TODO: 实现完整的ECDSA验证
        true
    }
    
    // 获取当前领导者
    pub async fn get_leader(&self) -> [u8; 20] {
        let view = *self.current_view.read().await;
        let validators = self.validators.read().await;
        let idx = (view as usize) % validators.len();
        validators[idx].address
    }
    
    // 检查是否是领导者
    pub async fn is_leader(&self) -> bool {
        let leader = self.get_leader().await;
        leader == self.node_address
    }
    
    // 阶段1: 提出区块提案
    pub async fn propose_block(&self, mempool: &crate::mempool::Mempool) -> Option<ProposalMessage> {
        if !self.is_leader().await {
            return None;
        }
        
        let view = *self.current_view.read().await;
        let height = *self.current_height.read().await;
        
        // 创建区块
        let block = Block::new(height, mempool.txs.clone(), self.node_address);
        
        let block_hash = Self::compute_block_hash(&block);
        
        // 创建签名数据
        let mut sign_data = Vec::new();
        sign_data.extend_from_slice(&view.to_le_bytes());
        sign_data.extend_from_slice(&height.to_le_bytes());
        sign_data.extend_from_slice(&block_hash);
        
        let signature = self.sign_message(&sign_data);
        
        let proposal = ProposalMessage {
            view,
            height,
            block,
            block_hash,
            proposer: self.node_address,
            signature,
        };
        
        // 保存当前提案
        *self.current_proposal.write().await = Some(proposal.clone());
        *self.current_phase.write().await = ConsensusPhase::Proposal;
        
        Some(proposal)
    }
    
    // 阶段2: 处理提案并投Prepare票
    pub async fn handle_proposal(&self, proposal: ProposalMessage) -> Option<VoteMessage> {
        let current_view = *self.current_view.read().await;
        let current_height = *self.current_height.read().await;
        
        // 验证提案
        if proposal.view != current_view || proposal.height != current_height {
            return None;
        }
        
        // 验证提案者是当前领导者
        let leader = self.get_leader().await;
        if proposal.proposer != leader {
            return None;
        }
        
        // 验证区块哈希
        let computed_hash = Self::compute_block_hash(&proposal.block);
        if computed_hash != proposal.block_hash {
            return None;
        }
        
        // 保存提案
        *self.current_proposal.write().await = Some(proposal.clone());
        *self.current_phase.write().await = ConsensusPhase::Prepare;
        
        // 创建Prepare投票
        let vote = self.create_vote(proposal.block_hash, ConsensusPhase::Prepare).await;
        
        Some(vote)
    }
    
    // 创建投票
    async fn create_vote(&self, block_hash: [u8; 32], phase: ConsensusPhase) -> VoteMessage {
        let view = *self.current_view.read().await;
        let height = *self.current_height.read().await;
        
        let mut sign_data = Vec::new();
        sign_data.extend_from_slice(&view.to_le_bytes());
        sign_data.extend_from_slice(&height.to_le_bytes());
        sign_data.extend_from_slice(&block_hash);
        sign_data.push(match phase {
            ConsensusPhase::Prepare => 1,
            ConsensusPhase::PreCommit => 2,
            ConsensusPhase::Commit => 3,
            _ => 0,
        });
        
        let signature = self.sign_message(&sign_data);
        
        VoteMessage {
            validator: self.node_address,
            signature,
            view,
            height,
            block_hash,
            phase,
        }
    }
    
    // 处理Prepare投票
    pub async fn handle_prepare_vote(&self, vote: VoteMessage) -> bool {
        if vote.phase != ConsensusPhase::Prepare {
            return false;
        }
        
        let current_view = *self.current_view.read().await;
        let current_height = *self.current_height.read().await;
        
        if vote.view != current_view || vote.height != current_height {
            return false;
        }
        
        // 添加投票
        let mut votes = self.prepare_votes.write().await;
        let vote_list = votes.entry(vote.block_hash).or_insert_with(Vec::new);
        
        // 检查是否已经投过票
        if vote_list.iter().any(|v| v.validator == vote.validator) {
            return false;
        }
        
        vote_list.push(vote);
        
        // 检查是否达到法定人数
        vote_list.len() >= self.quorum_size
    }
    
    // 进入PreCommit阶段
    pub async fn advance_to_precommit(&self, block_hash: [u8; 32]) -> Option<VoteMessage> {
        *self.current_phase.write().await = ConsensusPhase::PreCommit;
        Some(self.create_vote(block_hash, ConsensusPhase::PreCommit).await)
    }
    
    // 处理PreCommit投票
    pub async fn handle_precommit_vote(&self, vote: VoteMessage) -> bool {
        if vote.phase != ConsensusPhase::PreCommit {
            return false;
        }
        
        let current_view = *self.current_view.read().await;
        let current_height = *self.current_height.read().await;
        
        if vote.view != current_view || vote.height != current_height {
            return false;
        }
        
        let mut votes = self.precommit_votes.write().await;
        let vote_list = votes.entry(vote.block_hash).or_insert_with(Vec::new);
        
        if vote_list.iter().any(|v| v.validator == vote.validator) {
            return false;
        }
        
        vote_list.push(vote);
        vote_list.len() >= self.quorum_size
    }
    
    // 进入Commit阶段
    pub async fn advance_to_commit(&self, block_hash: [u8; 32]) -> Option<VoteMessage> {
        *self.current_phase.write().await = ConsensusPhase::Commit;
        Some(self.create_vote(block_hash, ConsensusPhase::Commit).await)
    }

    pub async fn has_prepare_quorum(&self, block_hash: [u8;32]) -> bool {
        let votes = self.prepare_votes.read().await;
        votes.get(&block_hash).map(|v| v.len() >= self.quorum_size).unwrap_or(false)
    }

    pub async fn has_precommit_quorum(&self, block_hash: [u8;32]) -> bool {
        let votes = self.precommit_votes.read().await;
        votes.get(&block_hash).map(|v| v.len() >= self.quorum_size).unwrap_or(false)
    }

    pub async fn has_commit_quorum(&self, block_hash: [u8;32]) -> bool {
        let votes = self.commit_votes.read().await;
        votes.get(&block_hash).map(|v| v.len() >= self.quorum_size).unwrap_or(false)
    }
    
    // 处理Commit投票
    pub async fn handle_commit_vote(&self, vote: VoteMessage) -> bool {
        if vote.phase != ConsensusPhase::Commit {
            return false;
        }
        
        let current_view = *self.current_view.read().await;
        let current_height = *self.current_height.read().await;
        
        if vote.view != current_view || vote.height != current_height {
            return false;
        }
        
        let mut votes = self.commit_votes.write().await;
        let vote_list = votes.entry(vote.block_hash).or_insert_with(Vec::new);
        
        if vote_list.iter().any(|v| v.validator == vote.validator) {
            return false;
        }
        
        vote_list.push(vote);
        vote_list.len() >= self.quorum_size
    }
    
    // 提交区块
    pub async fn commit_block(&self) -> Option<Block> {
        let proposal = self.current_proposal.read().await.clone()?;
        let height = *self.current_height.read().await;
        
        // 保存已提交的区块
        let mut committed = self.committed_blocks.write().await;
        committed.insert(height, (proposal.block_hash, proposal.block.clone()));
        
        // 清理投票
        self.prepare_votes.write().await.clear();
        self.precommit_votes.write().await.clear();
        self.commit_votes.write().await.clear();
        
        // 进入下一个高度
        *self.current_height.write().await += 1;
        *self.current_phase.write().await = ConsensusPhase::Proposal;
        *self.current_proposal.write().await = None;
        
        Some(proposal.block)
    }
    
    // 获取所有记账节点
    pub async fn get_accounting_nodes(&self) -> Vec<Validator> {
        let validators = self.validators.read().await;
        validators.iter()
            .filter(|v| v.node_type == NodeType::Accounting)
            .cloned()
            .collect()
    }
    
    // 计算区块奖励
    pub fn calculate_block_reward(&self) -> u64 {
        BLOCK_REWARD
    }
    
    // 获取当前高度
    pub async fn get_current_height(&self) -> u64 {
        *self.current_height.read().await
    }
    
    // 获取当前视图
    pub async fn get_current_view(&self) -> u64 {
        *self.current_view.read().await
    }
    
    // 视图变更
    pub async fn trigger_view_change(&self) {
        let mut view = self.current_view.write().await;
        *view += 1;
        *self.current_phase.write().await = ConsensusPhase::ViewChange;
        
        // 清理当前提案和投票
        *self.current_proposal.write().await = None;
        self.prepare_votes.write().await.clear();
        self.precommit_votes.write().await.clear();
        self.commit_votes.write().await.clear();
    }
    
    // 获取法定人数大小
    pub fn get_quorum_size(&self) -> usize {
        self.quorum_size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[tokio::test]
    async fn test_bft_initialization() {
        let signing_key = SigningKey::random(&mut rand::thread_rng());
        let node_address = [1u8; 20];
        let consensus = BftConsensus::new(node_address, signing_key);
        
        assert_eq!(consensus.get_accounting_nodes().await.len(), ACCOUNTING_NODES);
        assert_eq!(consensus.get_current_height().await, 0);
        assert_eq!(consensus.get_current_view().await, 0);
    }
    
    #[tokio::test]
    async fn test_quorum_calculation() {
        let signing_key = SigningKey::random(&mut rand::thread_rng());
        let node_address = [1u8; 20];
        let consensus = BftConsensus::new(node_address, signing_key);
        
        // 对于23个节点，f=7, quorum=2f+1=15
        // 但实际上为了安全，我们需要至少15个节点
        assert_eq!(consensus.get_quorum_size(), 15);
    }
    
    #[test]
    fn test_block_hash() {
        let block = Block::new(1, vec![], [0u8; 20]);
        let hash1 = BftConsensus::compute_block_hash(&block);
        let hash2 = BftConsensus::compute_block_hash(&block);
        assert_eq!(hash1, hash2);
    }
}

