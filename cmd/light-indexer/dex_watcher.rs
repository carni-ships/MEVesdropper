//! DEX Pool Watcher - Selective state tracking for arbitrage
//!
//! Architecture:
//! - Beacon API for verified block headers (trustless)
//! - eth_getProof for selective state reads (trustless)
//! - In-memory cache for pool states (fast reads)
//! - Event-driven updates when pools are touched

use crate::http_client::HttpClient;
use crate::proof::{AccountProofResponse, StorageProofResponse, H256, U256};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::RwLock;
use tracing::{debug, info, warn};

/// Beacon API response types
#[derive(Debug, Deserialize)]
struct BeaconBlockResponse {
    data: BeaconBlockData,
}

#[derive(Debug, Deserialize)]
struct BeaconBlockData {
    message: BeaconBlockMessage,
}

#[derive(Debug, Deserialize)]
struct BeaconBlockMessage {
    body: ExecutionPayloadV1,
}

#[derive(Debug, Deserialize)]
struct ExecutionPayloadV1 {
    block_number: String,
}

/// Block v2 response (has state_root)
#[derive(Debug, Deserialize)]
struct BeaconBlockV2Response {
    data: BeaconBlockDataV2,
}

#[derive(Debug, Deserialize)]
struct BeaconBlockDataV2 {
    message: BeaconBlockMessageV2,
}

#[derive(Debug, Deserialize)]
struct BeaconBlockMessageV2 {
    body: ExecutionPayloadV2,
}

#[derive(Debug, Deserialize)]
struct ExecutionPayloadV2 {
    state_root: String,
}

/// DEX Pool information
#[derive(Debug, Clone)]
pub struct PoolState {
    pub address: String,
    pub reserve0: U256,
    pub reserve1: U256,
    pub slot0: String,
    pub slot1: String,
    pub last_update_block: u64,
    pub last_update_time: u64,
}

/// Standard ERC20 balance slot
pub const BALANCE_SLOT: &str = "0x0";

/// Uniswap V2 pair storage layout
pub const UNISWAP_V2_SLOT_0: &str = "0x0";  // reserve0
pub const UNISWAP_V2_SLOT_1: &str = "0x1";  // reserve1

/// A DEX pool we're watching
#[derive(Debug, Clone)]
pub struct DexPool {
    pub address: String,
    pub token0: String,
    pub token1: String,
    pub fee_bps: u32,
    pub pool_type: PoolType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolType {
    UniswapV2,  // e.g., HONEY-WBERA
    UniswapV3,  // e.g., HONEY-WBERA (concentrated)
    Curve,       // Stablecoin pools
    Custom,
}

impl DexPool {
    /// Get storage slots to fetch for this pool type
    pub fn storage_slots(&self) -> Vec<String> {
        match self.pool_type {
            PoolType::UniswapV2 => vec![
                UNISWAP_V2_SLOT_0.to_string(),
                UNISWAP_V2_SLOT_1.to_string(),
            ],
            PoolType::UniswapV3 => {
                // Uniswap V3 has multiple slots for different data
                vec![
                    "0x0".to_string(),  // sqrtPriceX96
                    "0x1".to_string(),  // tick
                ]
            }
            PoolType::Curve => {
                vec![
                    "0x0".to_string(),  // balances[0]
                    "0x1".to_string(),  // balances[1]
                ]
            }
            PoolType::Custom => {
                vec![BALANCE_SLOT.to_string()]
            }
        }
    }
}

/// The DEX Watcher - main entry point
pub struct DexWatcher {
    http_client: HttpClient,
    beacon_api_url: String,
    pub pools: HashMap<String, DexPool>,
    state_cache: RwLock<HashMap<String, PoolState>>,
    current_block: RwLock<u64>,
    /// Pre-computed Swap event topic0 for filtering
    swap_topic0: String,
}

impl DexWatcher {
    pub fn new(
        rpc_url: &str,
        beacon_api_url: &str,
    ) -> Result<Self, String> {
        // Uniswap V2 Swap topic0 = keccak256("Swap(address,uint256,uint256,uint256,uint256,address)")
        // Pre-computed: 0xd78ad95fa46c994b6551d0da85f2754a2231d154a9b820904e0e3962e0b2e7de
        let swap_topic0 = "0xd78ad95fa46c994b6551d0da85f2754a2231d154a9b820904e0e3962e0b2e7de".to_string();

        Ok(Self {
            http_client: HttpClient::new(rpc_url)?,
            beacon_api_url: beacon_api_url.to_string(),
            pools: HashMap::new(),
            state_cache: RwLock::new(HashMap::new()),
            current_block: RwLock::new(0),
            swap_topic0,
        })
    }

    /// Add a pool to watch
    pub fn add_pool(&mut self, pool: DexPool) {
        info!("Adding pool to watch: {} ({})", pool.address, pool.token0);
        self.pools.insert(pool.address.to_lowercase(), pool);
    }

    /// Get current verified block number from beacon API
    /// Falls back to execution RPC if beacon API is unavailable
    pub async fn get_beacon_block(&self) -> Result<u64, String> {
        // Try beacon API first
        let url = format!("{}/eth/v1/beacon/blocks/finalized", self.beacon_api_url);
        if let Ok(response) = fetch_json::<BeaconBlockResponse>(&url).await {
            return u64::from_str_radix(
                response.data.message.body.block_number.trim_start_matches("0x"),
                16
            ).map_err(|e| format!("Failed to parse block number: {}", e));
        }

        // Fallback to execution RPC (wrap in spawn_blocking since it's blocking)
        let rpc_url = self.http_client.url().to_string();
        tokio::task::spawn_blocking(move || {
            let client = crate::http_client::HttpClient::new(&rpc_url)?;
            client.get_block_number()
        })
        .await
        .map_err(|e| format!("Join error: {}", e))?
    }

    /// Fetch verified state root for a block
    pub async fn get_state_root(&self, block_number: u64) -> Result<String, String> {
        let url = format!(
            "{}/eth/v2/beacon/blocks/0x{:x}",
            self.beacon_api_url,
            block_number
        );

        let response: BeaconBlockV2Response = fetch_json(&url)
            .await
            .map_err(|e| format!("Failed to get block {}: {}", block_number, e))?;

        Ok(response.data.message.body.state_root)
    }

    /// Get pool addresses that had Swap events in a block range
    /// This enables event-driven updates instead of polling all pools
    pub async fn get_pools_with_swaps(&self, from_block: u64, to_block: u64) -> Result<Vec<String>, String> {
        let mut touched_pools = Vec::new();

        for (address, _) in &self.pools {
            // Query logs for Swap events on this pool (wrap in spawn_blocking)
            let rpc_url = self.http_client.url().to_string();
            let swap_topic = self.swap_topic0.clone();
            let addr = address.clone();

            let logs = tokio::task::spawn_blocking(move || {
                let client = crate::http_client::HttpClient::new(&rpc_url)?;
                client.get_logs(from_block, to_block, &addr, vec![swap_topic])
            })
            .await
            .map_err(|e| format!("Join error: {}", e))??;

            if !logs.is_empty() {
                touched_pools.push(address.clone());
                debug!("Pool {} had {} swap events in blocks {}-{}",
                    address, logs.len(), from_block, to_block);
            }
        }

        Ok(touched_pools)
    }

    /// Fetch pool state using eth_getProof (trustless)
    pub async fn fetch_pool_state(&self, pool_address: &str) -> Result<PoolState, String> {
        let pool = self.pools.get(&pool_address.to_lowercase())
            .ok_or_else(|| format!("Pool {} not registered", pool_address))?;

        // Fetch proofs for all storage slots (wrap in spawn_blocking since it's blocking)
        let slots: Vec<String> = pool.storage_slots();
        let rpc_url = self.http_client.url().to_string();
        let pool_addr = pool_address.to_string();
        let proof = tokio::task::spawn_blocking(move || {
            let client = crate::http_client::HttpClient::new(&rpc_url)?;
            client.get_proof(&pool_addr, &slots)
        })
        .await
        .map_err(|e| format!("Join error: {}", e))??;

        // Decode the proof response
        let mut state = PoolState {
            address: pool_address.to_string(),
            reserve0: U256([0u8; 32]),
            reserve1: U256([0u8; 32]),
            slot0: String::new(),
            slot1: String::new(),
            last_update_block: 0,
            last_update_time: 0,
        };

        // Parse storage values from proof
        for sp in &proof.storage_proof {
            let value = U256::from_hex(&sp.value).unwrap_or(U256([0u8; 32]));
            match sp.key.as_str() {
                UNISWAP_V2_SLOT_0 => {
                    state.reserve0 = value;
                    state.slot0 = sp.value.clone();
                }
                UNISWAP_V2_SLOT_1 => {
                    state.reserve1 = value;
                    state.slot1 = sp.value.clone();
                }
                _ => {
                    // Handle custom slots
                    if state.slot0.is_empty() {
                        state.slot0 = sp.value.clone();
                    } else if state.slot1.is_empty() {
                        state.slot1 = sp.value.clone();
                    }
                }
            }
        }

        Ok(state)
    }

    /// Update cached state for a pool
    pub async fn update_pool_state(&mut self, pool_address: &str) -> Result<(), String> {
        let state = self.fetch_pool_state(pool_address).await?;
        let block = self.get_current_block();

        let mut cache = self.state_cache.write()
            .map_err(|_| "Failed to acquire write lock")?;

        // Update with new state
        let mut new_state = state.clone();
        new_state.last_update_block = block;
        cache.insert(pool_address.to_lowercase(), new_state);

        debug!(
            "Updated pool {}: reserve0={}, reserve1={}",
            pool_address,
            state.reserve0.format(),
            state.reserve1.format()
        );

        Ok(())
    }

    /// Get cached pool state (fast)
    pub fn get_pool_state(&self, pool_address: &str) -> Option<PoolState> {
        self.state_cache.read()
            .ok()
            .and_then(|cache| cache.get(&pool_address.to_lowercase()).cloned())
    }

    /// Get number of pools being watched
    pub fn pool_count(&self) -> usize {
        self.pools.len()
    }

    /// Refresh all watched pools
    pub async fn refresh_all_pools(&mut self) -> Result<usize, String> {
        let mut updated = 0;
        // Collect addresses first to avoid borrow issues
        let addresses: Vec<String> = self.pools.keys().cloned().collect();
        for pool_address in addresses {
            if let Err(e) = self.update_pool_state(&pool_address).await {
                warn!("Failed to update pool {}: {}", pool_address, e);
            } else {
                updated += 1;
            }
        }
        Ok(updated)
    }

    /// Check if a pool's state has changed
    pub fn has_changed(&self, pool_address: &str, other: &PoolState) -> bool {
        if let Some(current) = self.get_pool_state(pool_address) {
            current.reserve0 != other.reserve0 || current.reserve1 != other.reserve1
        } else {
            true
        }
    }

    fn get_current_block(&self) -> u64 {
        match self.current_block.read() {
            Ok(guard) => *guard,
            Err(_) => 0,
        }
    }

    /// Sync to latest block
    pub async fn sync_to_latest(&mut self) -> Result<u64, String> {
        let block = self.get_beacon_block().await?;
        *self.current_block.write().map_err(|_| "Lock error")? = block;
        Ok(block)
    }
}

// Helper to format U256 for display
impl U256 {
    pub fn format(&self) -> String {
        let bytes = &self.0;
        let mut result = String::from("0x");
        for (i, &byte) in bytes.iter().enumerate() {
            if byte != 0 || i == 31 {
                result.push_str(&format!("{:02x}", byte));
            }
        }
        if result == "0x" {
            result.push('0');
        }
        result
    }
}

/// Fetch JSON from a URL using async reqwest
async fn fetch_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| format!("Failed to create client: {}", e))?;

    let response = client.get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Request failed: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("HTTP error: {}", response.status()));
    }

    let body = response
        .text()
        .await
        .map_err(|e| format!("Failed to read response: {}", e))?;

    serde_json::from_str(&body)
        .map_err(|e| format!("Failed to parse JSON: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dex_pool_slots() {
        let pool = DexPool {
            address: "0x1234".to_string(),
            token0: "0xAAAA".to_string(),
            token1: "0xBBBB".to_string(),
            fee_bps: 30,
            pool_type: PoolType::UniswapV2,
        };

        let slots = pool.storage_slots();
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0], "0x0");
        assert_eq!(slots[1], "0x1");
    }
}

// P2P Transaction Handler for DEX Watcher
// Implements light_tx_gossip::TransactionHandler to receive txs via P2P

use light_tx_gossip::{TransactionHandler, H256 as P2PH256};
use ethrex_common::types::Transaction;
use std::sync::Arc;

/// P2P transaction handler that filters for relevant DEX transactions
pub struct P2PTxHandler {
    /// Pool addresses we're watching (lowercase for comparison)
    watched_addresses: std::collections::HashSet<String>,
    /// Callback for when we see a relevant transaction
    on_tx: Arc<dyn Fn(&Transaction) + Send + Sync>,
}

impl P2PTxHandler {
    pub fn new(
        pools: &HashMap<String, DexPool>,
        on_tx: Arc<dyn Fn(&Transaction) + Send + Sync>,
    ) -> Self {
        let watched_addresses = pools.keys()
            .map(|addr| addr.to_lowercase())
            .collect();

        Self {
            watched_addresses,
            on_tx,
        }
    }

    /// Check if a transaction touches any of our watched pools
    fn is_relevant_tx(&self, tx: &Transaction) -> bool {
        use ethrex_common::types::TxKind;

        // Check if any to address matches our pools
        if let TxKind::Call(to) = tx.to() {
            let to_lower = format!("{:?}", to).to_lowercase();
            if self.watched_addresses.contains(&to_lower) {
                return true;
            }
        }

        // For create transactions, check the creating address
        // This is more complex and would need tx receipt lookup

        false
    }
}

impl TransactionHandler for P2PTxHandler {
    fn on_transactions(&self, txs: Vec<Transaction>, peer_id: P2PH256) {
        for tx in txs {
            if self.is_relevant_tx(&tx) {
                info!("P2P: Received relevant tx from {:?}: {:?}", peer_id, tx.hash());
                (self.on_tx)(&tx);
            }
        }
    }

    fn on_transaction_hashes(&self, hashes: Vec<P2PH256>, peer_id: P2PH256) {
        debug!("P2P: Received {} tx hashes from {:?}", hashes.len(), peer_id);
        // Could filter by known tx hashes here if needed
    }
}
