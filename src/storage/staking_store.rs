// Staking and node management persistence
use serde::{Serialize, Deserialize};
use anyhow::{Result, Context};

use super::database::Database;

pub const CF_STAKING: &str = "cf_staking";
pub const CF_VOTES: &str = "cf_votes";
pub const CF_REWARDS: &str = "cf_rewards";

// ============== BIE 链配置常量 ==============
// 总产量: 10亿 BIE (18位小数)
pub const TOTAL_SUPPLY: u128 = 1_000_000_000_000_000_000_000_000_000; // 1,000,000,000 * 10^18

// 每块奖励: 8 BIE (18位小数)
pub const BLOCK_REWARD: u128 = 8_000_000_000_000_000_000; // 8 * 10^18

// 每年区块数: 126,144,000 / 8 = 15,768,000 块 (2秒一块)
pub const BLOCKS_PER_YEAR: u64 = 15_768_000;

// 节点数量限制
pub const MAX_ACCOUNTING_NODES: usize = 23;       // 记账节点数
pub const MAX_ECOSYSTEM_NODES: usize = 100;       // 生态节点数
pub const MAX_CANDIDATE_ECOSYSTEM_NODES: usize = 2000; // 候选生态节点数

// 质押金额: 100万 BIE (18位小数)
pub const REQUIRED_STAKE: u128 = 1_000_000_000_000_000_000_000_000; // 1,000,000 * 10^18

// 奖励分配比例 (基于100)
pub const ACCOUNTING_REWARD_RATIO: u128 = 55;     // 记账节点 55%
pub const ECOSYSTEM_REWARD_RATIO: u128 = 35;      // 生态节点 35%
pub const CANDIDATE_ECO_REWARD_RATIO: u128 = 10;  // 候选生态节点 10%

// 退出锁定期: 30天 (秒)
pub const EXIT_LOCK_PERIOD: u64 = 30 * 24 * 60 * 60; // 30 days

// 委员会成员数
pub const COMMITTEE_SIZE: usize = 7;

// 投票单位: 10 BIE (18位小数)
pub const VOTE_UNIT: u128 = 10_000_000_000_000_000_000; // 10 * 10^18

// 审核投票通过率
pub const APPROVAL_THRESHOLD: u8 = 50; // 50%

/// Node types matching Solidity enum
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum NodeType {
    None = 0,
    Accounting = 1,
    Ecosystem = 2,
    CandidateAccounting = 3,
    CandidateEcosystem = 4,
}

/// Staking information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StakingData {
    pub address: String,
    pub amount: u128,
    pub staked_at: u64,
    pub unstake_requested_at: u64,
    pub node_type: NodeType,
    pub node_info: String,
    pub approved: bool,
    pub votes_received: u128,
    pub pending_rewards: u128,
}

/// Vote record
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoteData {
    pub voter: String,
    pub candidate: String,
    pub amount: u128,
    pub timestamp: u64,
    pub tx_hash: Option<String>,
}

/// Reward distribution record
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewardData {
    pub node_address: String,
    pub block_number: u64,
    pub amount: u128,
    pub distributed_at: u64,
    pub claimed: bool,
    pub claimed_at: Option<u64>,
}

impl Database {
    /// Store staking info
    pub fn put_staking(&self, staking: &StakingData) -> Result<()> {
        let cf = self.cf_handle(CF_STAKING)?;
        let bytes = bincode::serialize(staking)
            .context("Failed to serialize staking")?;
        
        self.db.put_cf(cf, staking.address.as_bytes(), bytes)?;
        Ok(())
    }
    
    /// Get staking info
    pub fn get_staking(&self, address: &str) -> Result<Option<StakingData>> {
        let cf = self.cf_handle(CF_STAKING)?;
        
        match self.db.get_cf(cf, address.as_bytes())? {
            Some(bytes) => {
                let staking: StakingData = bincode::deserialize(&bytes)
                    .context("Failed to deserialize staking")?;
                Ok(Some(staking))
            }
            None => Ok(None),
        }
    }
    
    /// Get all staking records by type
    pub fn get_staking_by_type(&self, node_type: NodeType) -> Result<Vec<StakingData>> {
        let cf = self.cf_handle(CF_STAKING)?;
        
        let mut stakings = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (_, value) = item?;
            let staking: StakingData = bincode::deserialize(&value)
                .context("Failed to deserialize staking")?;
            
            if staking.node_type == node_type {
                stakings.push(staking);
            }
        }
        
        Ok(stakings)
    }
    
    /// Get all approved nodes
    pub fn get_approved_nodes(&self) -> Result<Vec<StakingData>> {
        let cf = self.cf_handle(CF_STAKING)?;
        
        let mut nodes = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (_, value) = item?;
            let staking: StakingData = bincode::deserialize(&value)
                .context("Failed to deserialize staking")?;
            
            if staking.approved {
                nodes.push(staking);
            }
        }
        
        Ok(nodes)
    }
    
    /// Store vote
    pub fn put_vote(&self, vote: &VoteData) -> Result<()> {
        let cf = self.cf_handle(CF_VOTES)?;
        
        let key = format!("{}_{}", vote.voter, vote.candidate);
        let bytes = bincode::serialize(vote)
            .context("Failed to serialize vote")?;
        
        self.db.put_cf(cf, key.as_bytes(), bytes)?;
        Ok(())
    }
    
    /// Get votes for candidate
    pub fn get_candidate_votes(&self, candidate: &str) -> Result<Vec<VoteData>> {
        let cf = self.cf_handle(CF_VOTES)?;
        
        let mut votes = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (key, value) = item?;
            let key_str = String::from_utf8_lossy(&key);
            
            if key_str.contains(candidate) {
                let vote: VoteData = bincode::deserialize(&value)
                    .context("Failed to deserialize vote")?;
                votes.push(vote);
            }
        }
        
        Ok(votes)
    }
    
    /// Store reward
    pub fn put_reward(&self, reward: &RewardData) -> Result<()> {
        let cf = self.cf_handle(CF_REWARDS)?;
        
        let key = format!("{}_{}", reward.node_address, reward.block_number);
        let bytes = bincode::serialize(reward)
            .context("Failed to serialize reward")?;
        
        self.db.put_cf(cf, key.as_bytes(), bytes)?;
        Ok(())
    }
    
    /// Get node rewards
    pub fn get_node_rewards(&self, node_address: &str) -> Result<Vec<RewardData>> {
        let cf = self.cf_handle(CF_REWARDS)?;
        
        let mut rewards = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (key, value) = item?;
            let key_str = String::from_utf8_lossy(&key);
            
            if key_str.starts_with(node_address) {
                let reward: RewardData = bincode::deserialize(&value)
                    .context("Failed to deserialize reward")?;
                rewards.push(reward);
            }
        }
        
        // 按区块号降序排序
        rewards.sort_by(|a, b| b.block_number.cmp(&a.block_number));
        Ok(rewards)
    }
    
    /// Update staking approval
    pub fn approve_node(&self, address: &str, new_node_type: NodeType) -> Result<()> {
        let mut staking = self.get_staking(address)?
            .ok_or_else(|| anyhow::anyhow!("Staking not found"))?;
        
        staking.approved = true;
        staking.node_type = new_node_type;
        
        self.put_staking(&staking)?;
        Ok(())
    }
    
    /// Calculate and distribute block rewards
    /// 
    /// 奖励分配规则 (根据节点说明.pdf):
    /// - 每块奖励: 8 BIE
    /// - 记账节点: 55% (均分给最多23个节点)
    /// - 生态节点: 35% (均分给最多100个节点)
    /// - 候选生态节点: 10% (均分给最多2000个节点)
    pub fn distribute_block_rewards(&self, block_number: u64) -> Result<Vec<RewardData>> {
        // 检查是否已经达到总产量上限
        let total_distributed = self.get_total_distributed_rewards()?;
        if total_distributed >= TOTAL_SUPPLY {
            tracing::warn!("⚠️ Total supply cap reached, no more rewards to distribute");
            return Ok(vec![]);
        }
        
        // 计算本块可分配的奖励（确保不超过总产量）
        let available_reward = std::cmp::min(BLOCK_REWARD, TOTAL_SUPPLY - total_distributed);
        if available_reward == 0 {
            return Ok(vec![]);
        }
        
        let mut rewards = Vec::new();
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        
        // 获取所有已批准的节点
        let mut accounting = self.get_approved_staking_by_type(NodeType::Accounting)?;
        let mut ecosystem = self.get_approved_staking_by_type(NodeType::Ecosystem)?;
        let mut candidate_eco = self.get_approved_staking_by_type(NodeType::CandidateEcosystem)?;
        
        // 按质押金额排序（降序），取前N个
        accounting.sort_by(|a, b| b.amount.cmp(&a.amount));
        accounting.truncate(MAX_ACCOUNTING_NODES); // 最多23个记账节点
        
        ecosystem.sort_by(|a, b| b.amount.cmp(&a.amount));
        ecosystem.truncate(MAX_ECOSYSTEM_NODES); // 最多100个生态节点
        
        candidate_eco.sort_by(|a, b| b.votes_received.cmp(&a.votes_received)); // 按投票数排序
        candidate_eco.truncate(MAX_CANDIDATE_ECOSYSTEM_NODES); // 最多2000个候选生态节点
        
        tracing::info!("🎁 Block {} rewards: accounting={}, ecosystem={}, candidate_eco={}", 
            block_number, accounting.len(), ecosystem.len(), candidate_eco.len());
        
        // 记账节点奖励（55%）
        if !accounting.is_empty() {
            let total = (available_reward * ACCOUNTING_REWARD_RATIO) / 100;
            let per_node = total / accounting.len() as u128;
            let remainder = total % accounting.len() as u128;
            
            for (i, node) in accounting.iter().enumerate() {
                // 第一个节点获得余数，确保不丢失任何代币
                let amount = if i == 0 { per_node + remainder } else { per_node };
                rewards.push(RewardData {
                    node_address: node.address.clone(),
                    block_number,
                    amount,
                    distributed_at: timestamp,
                    claimed: false,
                    claimed_at: None,
                });
            }
        }
        
        // 生态节点奖励（35%）
        if !ecosystem.is_empty() {
            let total = (available_reward * ECOSYSTEM_REWARD_RATIO) / 100;
            let per_node = total / ecosystem.len() as u128;
            let remainder = total % ecosystem.len() as u128;
            
            for (i, node) in ecosystem.iter().enumerate() {
                let amount = if i == 0 { per_node + remainder } else { per_node };
                rewards.push(RewardData {
                    node_address: node.address.clone(),
                    block_number,
                    amount,
                    distributed_at: timestamp,
                    claimed: false,
                    claimed_at: None,
                });
            }
        }
        
        // 候选生态节点奖励（10%）
        if !candidate_eco.is_empty() {
            let total = (available_reward * CANDIDATE_ECO_REWARD_RATIO) / 100;
            let per_node = total / candidate_eco.len() as u128;
            let remainder = total % candidate_eco.len() as u128;
            
            for (i, node) in candidate_eco.iter().enumerate() {
                let amount = if i == 0 { per_node + remainder } else { per_node };
                rewards.push(RewardData {
                    node_address: node.address.clone(),
                    block_number,
                    amount,
                    distributed_at: timestamp,
                    claimed: false,
                    claimed_at: None,
                });
            }
        }
        
        // 如果没有任何节点，奖励进入社区基金（或者可以销毁）
        if rewards.is_empty() {
            tracing::warn!("⚠️ No nodes to distribute rewards to for block {}", block_number);
        }
        
        // 保存所有奖励记录并更新节点的 pending_rewards
        for reward in &rewards {
            self.put_reward(reward)?;
            
            // 更新节点的 pending_rewards
            if let Ok(Some(mut staking)) = self.get_staking(&reward.node_address) {
                staking.pending_rewards += reward.amount;
                self.put_staking(&staking)?;
            }
        }
        
        let total_reward: u128 = rewards.iter().map(|r| r.amount).sum();
        tracing::info!("✅ Distributed {} BIE to {} nodes for block {}", 
            total_reward / 1_000_000_000_000_000_000, rewards.len(), block_number);
        
        Ok(rewards)
    }
    
    /// Get total distributed rewards (for supply cap check)
    pub fn get_total_distributed_rewards(&self) -> Result<u128> {
        let cf = self.cf_handle(CF_REWARDS)?;
        let mut total: u128 = 0;
        
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        for item in iter {
            let (_, value) = item?;
            let reward: RewardData = bincode::deserialize(&value)
                .context("Failed to deserialize reward")?;
            total = total.saturating_add(reward.amount);
        }
        
        Ok(total)
    }
    
    /// Get approved staking records by type
    pub fn get_approved_staking_by_type(&self, node_type: NodeType) -> Result<Vec<StakingData>> {
        let cf = self.cf_handle(CF_STAKING)?;
        
        let mut stakings = Vec::new();
        let iter = self.db.iterator_cf(cf, rocksdb::IteratorMode::Start);
        
        for item in iter {
            let (_, value) = item?;
            let staking: StakingData = bincode::deserialize(&value)
                .context("Failed to deserialize staking")?;
            
            // 只返回已批准且类型匹配的节点
            if staking.approved && staking.node_type == node_type {
                stakings.push(staking);
            }
        }
        
        Ok(stakings)
    }
    
    /// Get the top N accounting nodes by stake amount
    pub fn get_top_accounting_nodes(&self, limit: usize) -> Result<Vec<StakingData>> {
        let mut nodes = self.get_approved_staking_by_type(NodeType::Accounting)?;
        nodes.sort_by(|a, b| b.amount.cmp(&a.amount));
        nodes.truncate(limit);
        Ok(nodes)
    }
    
    /// Check if an address can become an accounting node
    pub fn can_become_accounting_node(&self, address: &str) -> Result<bool> {
        // 检查是否已经是节点
        if let Some(staking) = self.get_staking(address)? {
            if staking.approved {
                return Ok(false); // 已经是节点
            }
        }
        
        // 检查当前记账节点数量
        let current_count = self.get_approved_staking_by_type(NodeType::Accounting)?.len();
        if current_count >= MAX_ACCOUNTING_NODES {
            return Ok(false); // 已达上限
        }
        
        Ok(true)
    }
    
    /// Get network statistics
    pub fn get_network_stats(&self) -> Result<NetworkStats> {
        let accounting_count = self.get_approved_staking_by_type(NodeType::Accounting)?.len();
        let ecosystem_count = self.get_approved_staking_by_type(NodeType::Ecosystem)?.len();
        let candidate_eco_count = self.get_approved_staking_by_type(NodeType::CandidateEcosystem)?.len();
        let total_distributed = self.get_total_distributed_rewards()?;
        
        Ok(NetworkStats {
            accounting_nodes: accounting_count,
            max_accounting_nodes: MAX_ACCOUNTING_NODES,
            ecosystem_nodes: ecosystem_count,
            max_ecosystem_nodes: MAX_ECOSYSTEM_NODES,
            candidate_ecosystem_nodes: candidate_eco_count,
            max_candidate_ecosystem_nodes: MAX_CANDIDATE_ECOSYSTEM_NODES,
            total_distributed_rewards: total_distributed,
            total_supply: TOTAL_SUPPLY,
            block_reward: BLOCK_REWARD,
            remaining_supply: TOTAL_SUPPLY.saturating_sub(total_distributed),
        })
    }
}

/// Network statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkStats {
    pub accounting_nodes: usize,
    pub max_accounting_nodes: usize,
    pub ecosystem_nodes: usize,
    pub max_ecosystem_nodes: usize,
    pub candidate_ecosystem_nodes: usize,
    pub max_candidate_ecosystem_nodes: usize,
    pub total_distributed_rewards: u128,
    pub total_supply: u128,
    pub block_reward: u128,
    pub remaining_supply: u128,
}
