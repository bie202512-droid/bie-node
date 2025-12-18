use std::sync::Arc;
use tokio::sync::mpsc;
use dashmap::DashMap;
use tonic::transport::Channel;
use tracing::{info, warn};

pub mod bie {
    tonic::include_proto!("bie");
}

use crate::bft_consensus::{VoteMessage, ProposalMessage, ConsensusPhase};

#[derive(Clone, Debug)]
pub struct PeerInfo {
    pub address: String,
    pub node_id: [u8; 20],
    pub client: Option<bie::bie_node_client::BieNodeClient<Channel>>,
    pub last_seen: std::time::Instant,
}

pub struct P2PNetwork {
    // 本节点地址
    node_address: [u8; 20],
    
    // 对等节点列表
    peers: Arc<DashMap<[u8; 20], PeerInfo>>,
    
    // 消息通道
    consensus_tx: mpsc::UnboundedSender<NetworkMessage>,
    
    // 已知节点地址（用于发现）
    bootstrap_nodes: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum NetworkMessage {
    Proposal(ProposalMessage),
    Vote(VoteMessage),
    SyncRequest(u64, u64),
    SyncResponse(Vec<crate::evm::Block>),
}

impl P2PNetwork {
    pub fn new(
        node_address: [u8; 20],
        bootstrap_nodes: Vec<String>,
        consensus_tx: mpsc::UnboundedSender<NetworkMessage>,
    ) -> Self {
        Self {
            node_address,
            peers: Arc::new(DashMap::new()),
            consensus_tx,
            bootstrap_nodes,
        }
    }
    
    // 启动网络层
    pub async fn start(self: Arc<Self>) {
        info!("Starting P2P network layer");
        
        // 启动节点发现
        let network = self.clone();
        tokio::spawn(async move {
            network.discover_peers().await;
        });
        
        // 启动心跳检测
        let network = self.clone();
        tokio::spawn(async move {
            network.heartbeat_loop().await;
        });
    }
    
    // 节点发现
    async fn discover_peers(&self) {
        info!("Discovering peers from bootstrap nodes");
        
        for addr in &self.bootstrap_nodes {
            match self.connect_to_peer(addr.clone()).await {
                Ok(client) => {
                    info!("Connected to bootstrap node: {}", addr);
                    // 简化的节点ID生成
                    let node_id = self.generate_node_id(addr);
                    self.peers.insert(node_id, PeerInfo {
                        address: addr.clone(),
                        node_id,
                        client: Some(client),
                        last_seen: std::time::Instant::now(),
                    });
                }
                Err(e) => {
                    warn!("Failed to connect to {}: {}", addr, e);
                }
            }
        }
    }
    
    // 连接到对等节点
    async fn connect_to_peer(&self, addr: String) -> Result<bie::bie_node_client::BieNodeClient<Channel>, tonic::transport::Error> {
        let addr = if !addr.starts_with("http://") && !addr.starts_with("https://") {
            format!("http://{}", addr)
        } else {
            addr
        };
        
        bie::bie_node_client::BieNodeClient::connect(addr).await
    }
    
    // 生成节点ID（简化版）
    fn generate_node_id(&self, addr: &str) -> [u8; 20] {
        use sha3::{Digest, Keccak256};
        let mut hasher = Keccak256::new();
        hasher.update(addr.as_bytes());
        let result = hasher.finalize();
        let mut id = [0u8; 20];
        id.copy_from_slice(&result[..20]);
        id
    }
    
    // 心跳循环
    async fn heartbeat_loop(&self) {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        
        loop {
            interval.tick().await;
            
            // 检查并移除不活跃的节点
            let now = std::time::Instant::now();
            let mut to_remove = Vec::new();
            
            for entry in self.peers.iter() {
                let (node_id, peer) = entry.pair();
                if now.duration_since(peer.last_seen) > std::time::Duration::from_secs(120) {
                    to_remove.push(*node_id);
                }
            }
            
            for node_id in to_remove {
                info!("Removing inactive peer: {:?}", node_id);
                self.peers.remove(&node_id);
            }
            
            let peer_count = self.peers.len();
            info!("Active peers: {}", peer_count);
            
            // 如果没有连接到足够的节点，尝试重新发现
            if peer_count < self.bootstrap_nodes.len() {
                info!("Insufficient peers ({}), attempting reconnection...", peer_count);
                for addr in &self.bootstrap_nodes {
                    let node_id = self.generate_node_id(addr);
                    // 检查是否已经连接
                    if !self.peers.contains_key(&node_id) {
                        match self.connect_to_peer(addr.clone()).await {
                            Ok(client) => {
                                info!("✅ Reconnected to bootstrap node: {}", addr);
                                self.peers.insert(node_id, PeerInfo {
                                    address: addr.clone(),
                                    node_id,
                                    client: Some(client),
                                    last_seen: std::time::Instant::now(),
                                });
                            }
                            Err(e) => {
                                warn!("❌ Failed to reconnect to {}: {}", addr, e);
                            }
                        }
                    }
                }
            }
        }
    }
    
    // 广播提案
    pub async fn broadcast_proposal(&self, proposal: &ProposalMessage) {
        info!("Broadcasting proposal for height {}, view {}", proposal.height, proposal.view);
        
        let message = bie::ConsensusMessage {
            view: proposal.view,
            height: proposal.height,
            r#type: bie::MessageType::Proposal as i32,
            block_hash: proposal.block_hash.to_vec(),
            block_data: self.serialize_block(&proposal.block),
            sender: proposal.proposer.to_vec(),
            signature: proposal.signature.clone(),
            votes: vec![],
        };
        
        self.broadcast_consensus_message(message).await;
    }
    
    // 广播投票
    pub async fn broadcast_vote(&self, vote: &VoteMessage) {
        let msg_type = match vote.phase {
            ConsensusPhase::Prepare => bie::MessageType::Prepare,
            ConsensusPhase::PreCommit => bie::MessageType::Precommit,
            ConsensusPhase::Commit => bie::MessageType::Commit,
            _ => return,
        };
        
        let message = bie::ConsensusMessage {
            view: vote.view,
            height: vote.height,
            r#type: msg_type as i32,
            block_hash: vote.block_hash.to_vec(),
            block_data: vec![],
            sender: vote.validator.to_vec(),
            signature: vote.signature.clone(),
            votes: vec![],
        };
        
        self.broadcast_consensus_message(message).await;
    }

    pub async fn broadcast_operation(&self, req: bie::SubmitOpRequest) {
        for entry in self.peers.iter() {
            let client_opt = &entry.value().client;
            if let Some(client) = client_opt {
                let mut client = client.clone();
                let request = tonic::Request::new(req.clone());
                match client.broadcast_operation(request).await {
                    Ok(_) => {},
                    Err(e) => warn!("broadcast_operation failed: {}", e),
                }
            }
        }
    }
    
    // 广播共识消息
    async fn broadcast_consensus_message(&self, message: bie::ConsensusMessage) {
        for entry in self.peers.iter() {
            let client_opt = &entry.value().client;
            if let Some(client) = client_opt {
                let mut client = client.clone();
                let req = tonic::Request::new(message.clone());
                match client.send_consensus(req).await {
                    Ok(_) => {},
                    Err(e) => warn!("send_consensus failed: {}", e),
                }
            }
        }
    }
    
    // 序列化区块（简化版）
    pub fn serialize_block(&self, block: &crate::evm::Block) -> Vec<u8> {
        // 简化的序列化
        serde_json::to_vec(block).unwrap_or_default()
    }
    
    // 反序列化区块（简化版）
    pub fn deserialize_block(&self, data: &[u8]) -> Option<crate::evm::Block> {
        serde_json::from_slice(data).ok()
    }
    
    // 请求区块同步
    pub async fn request_sync(&self, from_height: u64, to_height: u64) -> Vec<crate::evm::Block> {
        info!("Requesting block sync from {} to {}", from_height, to_height);
        // Minimal RPC set: return empty set
        Vec::new()
    }
    
    // 获取连接的对等节点数量
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }
    
    // 添加对等节点
    pub async fn add_peer(&self, addr: String) {
        match self.connect_to_peer(addr.clone()).await {
            Ok(client) => {
                let node_id = self.generate_node_id(&addr);
                self.peers.insert(node_id, PeerInfo {
                    address: addr.clone(),
                    node_id,
                    client: Some(client),
                    last_seen: std::time::Instant::now(),
                });
                info!("Added peer: {}", addr);
            }
            Err(e) => {
                warn!("Failed to add peer {}: {}", addr, e);
            }
        }
    }
    
    // 更新节点最后活跃时间
    pub fn update_peer_activity(&self, node_id: [u8; 20]) {
        if let Some(mut peer) = self.peers.get_mut(&node_id) {
            peer.last_seen = std::time::Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_node_id_generation() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let network = P2PNetwork::new([0u8; 20], vec![], tx);
        
        let id1 = network.generate_node_id("127.0.0.1:8080");
        let id2 = network.generate_node_id("127.0.0.1:8080");
        let id3 = network.generate_node_id("127.0.0.1:8081");
        
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
    }
    
    #[test]
    fn test_peer_count() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let network = P2PNetwork::new([0u8; 20], vec![], tx);
        
        assert_eq!(network.peer_count(), 0);
    }
}
