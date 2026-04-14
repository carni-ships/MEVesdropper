//! Light Tx Gossip Client
//!
//! A minimal P2P client that connects to Ethereum nodes and receives
//! transaction gossip. Designed for light clients that only care about
//! pending transactions.

use crate::Discv5Light;
use crate::error::Error;
use crate::handler::TransactionHandler;
use crate::rlpx::RLPxConnection;
use crate::types::{ForkId, H256, NetworkConfig, Node};
use secp256k1::SecretKey;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{RwLock, broadcast};
use tokio::time::timeout;

/// Berachain chain configuration
pub const BERACHAIN_CHAIN_ID: u64 = 0x6E9E0B2; // 800000850 in decimal
pub const BERACHAIN_NETWORK_ID: u64 = BERACHAIN_CHAIN_ID;

/// Client for light transaction gossip
pub struct LightTxGossipClient {
    config: ClientConfig,
    discv5: Discv5Light,
    connections: Arc<RwLock<Vec<RLPxConnection>>>,
    handler: Arc<dyn TransactionHandler>,
    secret_key: SecretKey,
    shutdown_flag: Arc<AtomicBool>,
    shutdown_tx: broadcast::Sender<()>,
}

impl LightTxGossipClient {
    /// Create a new light tx gossip client
    pub async fn new(
        config: ClientConfig,
        handler: Arc<dyn TransactionHandler>,
    ) -> Result<Self, Error> {
        let secret_key = config.secret_key.clone();
        let discv5 = Discv5Light::new(&config.network, None).await?;
        let (shutdown_tx, _) = broadcast::channel(1);

        Ok(Self {
            config,
            discv5,
            connections: Arc::new(RwLock::new(Vec::new())),
            handler,
            secret_key,
            shutdown_flag: Arc::new(AtomicBool::new(false)),
            shutdown_tx,
        })
    }

    /// Connect to bootnodes and start receiving transactions
    pub async fn start(&mut self) -> Result<(), Error> {
        // Add bootnodes
        for enode in &self.config.bootnodes {
            if let Ok(node) = Node::from_enode_url(enode) {
                self.discv5.add_bootnode(node).await?;
            }
        }

        // Connect to all bootnodes
        self.connect_to_bootnodes().await?;

        // Start message loop for each connection
        let connections = self.connections.clone();
        let _handler = self.handler.clone();
        let shutdown_flag = self.shutdown_flag.clone();
        let mut shutdown_rx = self.shutdown_tx.subscribe();

        tokio::spawn(async move {
            loop {
                // Check for shutdown signal
                if shutdown_flag.load(Ordering::Relaxed) {
                    tracing::info!("P2P client shutting down...");
                    break;
                }

                let mut connections_guard = connections.write().await;
                for conn in connections_guard.iter_mut() {
                    if let Err(e) = timeout(Duration::from_millis(100), conn.recv_message()).await {
                        // Timeout is OK, continue
                        let _ = e;
                    }
                }
                drop(connections_guard);

                // Small sleep to prevent busy loop
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        });

        Ok(())
    }

    /// Signal the client to shut down gracefully
    pub fn shutdown(&self) {
        self.shutdown_flag.store(true, Ordering::Relaxed);
    }

    /// Connect to all configured bootnodes
    pub async fn connect_to_bootnodes(&mut self) -> Result<(), Error> {
        use crate::types::H256;
        let nodes = self.discv5.get_discovered_nodes().await?;

        tracing::info!("Attempting to connect to {} bootnodes...", nodes.len());
        for node in nodes {
            tracing::info!("Trying bootnode: {}", node.node_id());
            match RLPxConnection::connect(&node, self.handler.clone(), &self.secret_key).await {
                Ok(mut conn) => {
                    // Send ETH Status message after connecting
                    // Using genesis_hash=0 and best_block=0 for now as light client
                    // In production, would fetch actual values from the chain
                    let genesis_hash = H256::zero();
                    if let Err(e) = conn.send_eth_status(
                        self.config.chain_id,
                        genesis_hash,
                        &self.config.fork_id,
                        0, // best_block - light client sends 0
                    ).await {
                        tracing::warn!("Failed to send status to {}: {}", node, e);
                        continue;
                    }
                    tracing::info!("Connected to {} and sent ETH Status", node);
                    self.connections.write().await.push(conn);
                }
                Err(e) => {
                    tracing::warn!("Failed to connect to {}: {}", node, e);
                }
            }
        }

        Ok(())
    }

    /// Broadcast transactions to all connected peers
    pub async fn broadcast(&self, txs: Vec<ethrex_common::types::Transaction>) -> Result<(), Error> {
        let mut connections = self.connections.write().await;
        for conn in connections.iter_mut() {
            if let Err(e) = conn.send_transactions(txs.clone()).await {
                tracing::warn!("Failed to broadcast to peer: {}", e);
            }
        }
        Ok(())
    }

    /// Get number of connected peers
    pub async fn peer_count(&self) -> usize {
        self.connections.read().await.len()
    }

    /// Disconnect from all peers gracefully
    pub async fn disconnect_all(&mut self) -> Result<(), Error> {
        let mut connections = self.connections.write().await;
        for conn in connections.iter_mut() {
            let _ = conn.disconnect().await;
        }
        connections.clear();
        Ok(())
    }
}

/// Client configuration
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Network configuration
    pub network: NetworkConfig,
    /// Secret key for identity
    pub secret_key: SecretKey,
    /// Bootnode enode URLs
    pub bootnodes: Vec<String>,
    /// Fork ID for the chain
    pub fork_id: ForkId,
    /// Chain ID
    pub chain_id: u64,
    /// Network ID
    pub network_id: u64,
    /// Genesis hash (for ForkId computation)
    pub genesis_hash: H256,
}

impl ClientConfig {
    /// Create configuration for Berachain mainnet
    pub fn berachain(secret_key: SecretKey) -> Self {
        Self {
            network: NetworkConfig::default(),
            secret_key,
            bootnodes: vec![
                "enode://ce9c87cfe089f6811d26c96913fa3ec10b938d9017fc6246684c74a33679ee34ceca9447180fb509e37bf2b706c2877a82085d34bfd83b5b520ee1288b0fc32f@35.198.109.49:30303".to_string(),
                "enode://6a35d56cb29734fff7d687908147b24c34dbcbbe97f7415222846a3d11ed4a5ad75dd714700e708b46e44e8fe89ec1b31f111ca49a4a5b9dd2fda1d4f46b158a@34.141.15.100:30303".to_string(),
            ],
            fork_id: ForkId::default(),
            genesis_hash: H256::zero(),
            chain_id: BERACHAIN_CHAIN_ID,
            network_id: BERACHAIN_NETWORK_ID,
        }
    }

    /// Create configuration for Berachain Bepolia testnet
    pub fn bepolia(secret_key: SecretKey) -> Self {
        // Bepolia bootnodes
        let bootnodes = vec![
            "enode://5c0d582c19ea9f19928cfd6b7e156372d051b5720f67a444c38b671b8119bb097abfd1e4b868a389ab4a65bb9b405ef837df0ae195c0f32a33c61c39ca54e8ab@34.107.71.151:30303".to_string(),
            "enode://59aec227e87f4cd7c0a24c6cb0f870ef77abcc0c6d640f5a536c597a206b3505f7963f6459c265952b7bed3c3f260edf8a1412bbdb05f0e59d6bd612dc4bf077@34.141.48.88:30303".to_string(),
            "enode://47f41b9ab5a45e880a78330d2ae3f95a61f5cb41f203bbc9c9ff0e37778fc6c7fd46a6ee103e65ac36df8c024075a33f535a03cd8d800800c27fa2699fa0182b@34.47.28.251:30303".to_string(),
            "enode://fe6d2429b582de7daf387c6e5436f05d9185965267b72b8b6b4924125b50afdad765a820213d73d2afbfe64a721160a1a94750b4874ed97ccbe97c51443d1c42@34.95.21.165:30303".to_string(),
        ];

        // Bepolia chain ID
        let chain_id = 80069;
        let network_id = chain_id;

        // Genesis hash will be set by caller via set_genesis_hash()
        // For now, use a placeholder - this should be updated before connecting
        let genesis_hash = H256::zero();

        // ForkId will be computed properly once genesis_hash is set
        // For bepolia at current time (April 2026), all forks are passed so fork_next=0
        let fork_id = ForkId::default();

        Self {
            network: NetworkConfig::default(),
            secret_key,
            bootnodes,
            fork_id,
            genesis_hash,
            chain_id,
            network_id,
        }
    }

    /// Set the genesis hash and recompute ForkId if needed
    pub fn set_genesis_hash(&mut self, genesis_hash: H256) {
        self.genesis_hash = genesis_hash;
        // Note: ForkId computation requires ChainConfig which we don't have here.
        // The caller should compute ForkId properly after setting genesis_hash.
    }

    /// Set a custom ForkId (for proper chain-specific ForkId)
    pub fn set_fork_id(&mut self, fork_id: ForkId) {
        self.fork_id = fork_id;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_client_config_berachain() {
        // Use a valid secret key (32 bytes that represent a valid scalar)
        let secret = [
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08,
            0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10,
            0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18,
            0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20,
        ];
        let key = SecretKey::from_slice(&secret).unwrap();
        let config = ClientConfig::berachain(key);
        assert_eq!(config.chain_id, BERACHAIN_CHAIN_ID);
        assert_eq!(config.network_id, BERACHAIN_NETWORK_ID);
        assert!(!config.bootnodes.is_empty());
    }
}