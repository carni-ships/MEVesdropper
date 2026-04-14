//! Discv5 (V5 Discovery Protocol) for peer discovery
//!
//! This is a minimal implementation for light clients.
//! For initial connectivity, it uses a static list of bootnodes.
//! Full implementation would handle:
//! - ENR (Ethereum Node Records)
//! - Kademlia DHT
//! - Session encryption

use crate::error::Error;
use crate::types::{Node, NetworkConfig};
use std::sync::Arc;
use tokio::sync::RwLock;

/// Discv5 light client handle for peer discovery
#[allow(dead_code)]
pub struct Discv5Light {
    config: NetworkConfig,
    bootnodes: Arc<RwLock<Vec<Node>>>,
    local_enr: Option<Vec<u8>>,
}

impl Discv5Light {
    /// Create a new Discv5 light client
    pub async fn new(
        config: &NetworkConfig,
        local_enr: Option<&[u8]>,
    ) -> Result<Self, Error> {
        Ok(Self {
            config: config.clone(),
            bootnodes: Arc::new(RwLock::new(Vec::new())),
            local_enr: local_enr.map(|b| b.to_vec()),
        })
    }

    /// Add a bootnode to query
    pub async fn add_bootnode(&mut self, node: Node) -> Result<(), Error> {
        self.bootnodes.write().await.push(node);
        Ok(())
    }

    /// Add multiple bootnodes
    pub async fn add_bootnodes(&mut self, nodes: impl IntoIterator<Item = Node>) -> Result<(), Error> {
        self.bootnodes.write().await.extend(nodes);
        Ok(())
    }

    /// Query for nodes near a target ID (Kademlia lookup)
    /// For minimal implementation, returns bootnodes if no lookup has been done
    pub async fn lookup(&self, _target: &[u8; 32]) -> Result<Vec<Node>, Error> {
        // Minimal implementation: return bootnodes
        // Full discv5 would perform Kademlia lookup
        let bootnodes = self.bootnodes.read().await;
        if bootnodes.is_empty() {
            Err(Error::Discovery("No bootnodes configured".into()))
        } else {
            Ok(bootnodes.clone())
        }
    }

    /// Get all discovered nodes (including bootnodes)
    pub async fn get_discovered_nodes(&self) -> Result<Vec<Node>, Error> {
        Ok(self.bootnodes.read().await.clone())
    }

    /// Get the local node ID if ENR was provided
    pub fn local_node_id(&self) -> Option<&[u8; 32]> {
        // If we had a full ENR implementation, we'd parse and return the local node ID
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_discv5_bootnode() {
        let config = NetworkConfig::default();
        let mut discv5 = Discv5Light::new(&config, None).await.unwrap();

        let node = Node::from_enode_url(
            "enode://\
            6a35d56cb29734fff7d687908147b24c34dbcbbe97f7415222846a3d11ed4a5ad\
            75dd714700e708b46e44e8fe89ec1b31f111ca49a4a5b9dd2fda1d4f46b158a\
            @34.141.15.100:30303"
        ).unwrap();

        discv5.add_bootnode(node).await.unwrap();

        let nodes = discv5.get_discovered_nodes().await.unwrap();
        assert_eq!(nodes.len(), 1);
    }
}
