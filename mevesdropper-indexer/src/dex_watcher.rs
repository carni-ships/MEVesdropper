//! DEX Watcher - Monitor DEX pools for arbitrage opportunities

use std::collections::HashMap;
use tracing::info;

/// A DEX pool to watch
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct DexPool {
    pub address: String,
    pub token0: String,
    pub token1: String,
    pub fee_bps: u32,
}

/// DEX Watcher state
pub struct DexWatcher {
    pools: HashMap<String, DexPool>,
    http_client: reqwest::Client,
    rpc_url: String,
}

impl DexWatcher {
    /// Create a new DEX watcher
    pub fn new(rpc_url: &str) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| format!("Failed to create HTTP client: {}", e))?;

        Ok(Self {
            pools: HashMap::new(),
            http_client: client,
            rpc_url: rpc_url.trim_end_matches('/').to_string(),
        })
    }

    /// Add a pool to watch
    pub fn add_pool(&mut self, pool: DexPool) {
        info!("Adding pool to watch: {} ({}/{})", pool.address, pool.token0, pool.token1);
        self.pools.insert(pool.address.to_lowercase(), pool);
    }

    /// Get number of pools
    pub fn pool_count(&self) -> usize {
        self.pools.len()
    }

    /// Sync to latest block
    pub async fn sync_to_latest(&mut self) -> Result<u64, String> {
        #[derive(serde::Deserialize)]
        struct BlockResponse {
            result: String,
        }

        let response = self.http_client
            .post(&self.rpc_url)
            .json(&serde_json::json!({
                "jsonrpc": "2.0",
                "method": "eth_blockNumber",
                "params": [],
                "id": 1
            }))
            .send()
            .await
            .map_err(|e| format!("RPC request failed: {}", e))?;

        let block_response: BlockResponse = response
            .json()
            .await
            .map_err(|e| format!("Failed to parse response: {}", e))?;

        let block_number = u64::from_str_radix(
            block_response.result.trim_start_matches("0x"),
            16
        ).map_err(|e| format!("Failed to parse block number: {}", e))?;

        Ok(block_number)
    }
}
