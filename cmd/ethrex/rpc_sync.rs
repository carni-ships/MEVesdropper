//! RPC-based synchronization
//!
//! This module provides RPC-based block synchronization as an alternative to P2P sync.
//! It fetches blocks from a public RPC endpoint and executes them locally.

use std::sync::Arc;
use std::time::Duration;

use ethrex_blockchain::Blockchain;
use ethrex_common::{H160, H256};
use ethrex_rpc::clients::eth::EthClient;
use ethrex_rpc::types::block_identifier::BlockIdentifier;
use ethrex_rpc::types::receipt::RpcLog;
use ethrex_storage::Store;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};

use crate::berachain_indexer::{BerachainIndexer, RawLog};

/// Configuration for RPC-based synchronization.
#[derive(Debug, Clone)]
pub struct RpcSyncConfig {
    /// RPC endpoint URL
    pub rpc_url: String,
    /// Polling interval for checking new blocks (milliseconds)
    pub poll_interval_ms: u64,
    /// Batch size for fetching blocks
    pub batch_size: u64,
    /// Block number to start syncing from (0 = genesis)
    pub from_block: u64,
}

impl Default for RpcSyncConfig {
    fn default() -> Self {
        Self {
            rpc_url: "https://bepolia.rpc.berachain.com/".to_string(),
            poll_interval_ms: 2000,
            batch_size: 10,
            from_block: 0,
        }
    }
}

/// RPC-based sync provider.
///
/// This syncer fetches blocks from a public RPC endpoint instead of using P2P.
/// It continuously polls for new blocks and executes them locally.
pub struct RpcSyncer {
    config: RpcSyncConfig,
    store: Store,
    blockchain: Arc<Blockchain>,
    eth_client: EthClient,
    cancel_token: CancellationToken,
    indexer: Option<Arc<BerachainIndexer>>,
    chain_id: u64,
}

impl RpcSyncer {
    /// Creates a new RPC syncer.
    pub async fn new(
        config: RpcSyncConfig,
        store: Store,
        blockchain: Arc<Blockchain>,
        cancel_token: CancellationToken,
        indexer: Option<Arc<BerachainIndexer>>,
        chain_id: u64,
    ) -> Result<Self, RpcSyncError> {
        let rpc_url = config.rpc_url.parse().map_err(|e| {
            RpcSyncError::InvalidUrl(format!("Failed to parse RPC URL '{}': {}", config.rpc_url, e))
        })?;

        let eth_client = EthClient::new(rpc_url)?;

        Ok(Self {
            config,
            store,
            blockchain,
            eth_client,
            cancel_token,
            indexer,
            chain_id,
        })
    }

    /// Starts the RPC sync loop.
    pub async fn start_sync(mut self) {
        info!(
            "Starting RPC sync with endpoint: {}, poll_interval: {}ms",
            self.config.rpc_url, self.config.poll_interval_ms
        );

        loop {
            if self.cancel_token.is_cancelled() {
                info!("RPC syncer cancelled, shutting down");
                break;
            }

            match self.sync_once().await {
                Ok(()) => {
                    // Sleep before next poll
                    sleep(Duration::from_millis(self.config.poll_interval_ms)).await;
                }
                Err(e) => {
                    error!("RPC sync error: {}", e);
                    // Back off on error
                    sleep(Duration::from_secs(5)).await;
                }
            }
        }
    }

    /// Performs one sync iteration.
    async fn sync_once(&mut self) -> Result<(), RpcSyncError> {
        // Get current head from local store
        let local_head = self.store.get_latest_block_number().await?;

        // Get current head from RPC
        let remote_head = self.eth_client.get_block_number().await?.as_u64();

        // Determine starting block: use from_block if set and local_head is before it
        let effective_start = if self.config.from_block > 0 && local_head < self.config.from_block {
            self.config.from_block
        } else {
            local_head + 1
        };

        debug!(
            "RPC sync: local_head={}, remote_head={}, from_block={}, effective_start={}",
            local_head, remote_head, self.config.from_block, effective_start
        );

        if effective_start > remote_head {
            // Already up to date (or waiting for remote to progress past from_block)
            debug!("RPC sync: waiting (effective_start={}, remote={})", effective_start, remote_head);
            return Ok(());
        }

        // Calculate how many blocks to sync
        let blocks_to_sync = (remote_head - effective_start + 1).min(self.config.batch_size);
        let start_block = effective_start;
        let end_block = start_block + blocks_to_sync - 1;

        info!(
            "RPC sync: syncing blocks {} to {} ({} blocks)",
            start_block, end_block, blocks_to_sync
        );

        // Fetch and execute blocks
        let mut current_block = start_block;
        while current_block <= end_block {
            let block_hash = match self.fetch_block_hash(current_block).await {
                Ok(Some(hash)) => hash,
                Ok(None) => {
                    warn!("Block {} not found on RPC", current_block);
                    break;
                }
                Err(e) => {
                    error!("Failed to fetch block {} hash: {}", current_block, e);
                    return Err(e);
                }
            };

            match self.sync_block(current_block, block_hash).await {
                Ok(()) => {
                    debug!("Synced block {}", current_block);
                    current_block += 1;
                }
                Err(e) => {
                    error!("Failed to sync block {}: {}", current_block, e);
                    return Err(e);
                }
            }
        }

        // Update fork choice to the latest synced block
        if current_block > start_block {
            let last_synced = current_block - 1;
            if let Some(hash) = self.fetch_block_hash(last_synced).await? {
                self.store
                    .forkchoice_update(vec![], last_synced, hash, None, None)
                    .await
                    .map_err(RpcSyncError::StoreError)?;
                info!("RPC sync: fork choice updated to block {}", last_synced);
            }
        }

        Ok(())
    }

    /// Fetches the block hash for a given block number.
    async fn fetch_block_hash(&self, block_number: u64) -> Result<Option<H256>, RpcSyncError> {
        let block = self
            .eth_client
            .get_block_by_number(BlockIdentifier::Number(block_number), false)
            .await
            .map_err(RpcSyncError::EthClientError)?;

        Ok(Some(block.hash))
    }

    /// Syncs a single block by fetching it from RPC and executing it.
    async fn sync_block(
        &mut self,
        block_number: u64,
        block_hash: H256,
    ) -> Result<(), RpcSyncError> {
        // Fetch the full block with transactions
        let rpc_block = self
            .eth_client
            .get_block_by_number(BlockIdentifier::Number(block_number), true)
            .await
            .map_err(RpcSyncError::EthClientError)?;

        // Convert RPC block to Block type
        let block: ethrex_common::types::Block = rpc_block
            .try_into()
            .map_err(|e: String| RpcSyncError::BlockConversionError(e))?;

        // Verify hash matches
        let computed_hash = block.hash();
        if computed_hash != block_hash {
            return Err(RpcSyncError::BlockHashMismatch {
                expected: block_hash,
                actual: computed_hash,
            });
        }

        // Add block to blockchain (executes and stores)
        self.blockchain
            .add_block_pipeline(block.clone(), None)
            .map_err(RpcSyncError::BlockchainError)?;

        // Store block components
        self.store
            .add_block(block)
            .await
            .map_err(RpcSyncError::StoreError)?;

        // Index Berachain events if indexer is configured
        if let Some(ref indexer) = self.indexer {
            self.index_block_logs(block_number, block_hash, indexer)
                .await
                .map_err(RpcSyncError::IndexerError)?;
        }

        Ok(())
    }

    /// Fetches and indexes logs for Berachain contracts in a block.
    async fn index_block_logs(
        &self,
        block_number: u64,
        block_hash: H256,
        indexer: &Arc<BerachainIndexer>,
    ) -> Result<usize, crate::berachain_indexer::IndexerError> {
        use crate::berachain_indexer::addresses::get_addresses;

        let addresses = get_addresses(self.chain_id);
        if addresses.is_empty() {
            return Ok(0);
        }

        let mut all_raw_logs = Vec::new();
        let block_param = ethrex_common::U256::from(block_number);

        // Fetch logs for each Berachain contract address
        for address in addresses {
            let logs: Vec<RpcLog> = self
                .eth_client
                .get_logs(block_param, block_param, address, vec![])
                .await
                .map_err(|e| crate::berachain_indexer::IndexerError::DatabaseError(e.to_string()))?;

            for log in logs {
                let raw_log = RawLog {
                    address: H160(log.log.address.0),
                    tx_hash: format!("{:?}", log.transaction_hash),
                    log_index: log.log_index,
                    topics: log.log.topics.iter().map(|t| format!("{:?}", t)).collect(),
                    data: log.log.data.to_vec(),
                };
                all_raw_logs.push(raw_log);
            }
        }

        if all_raw_logs.is_empty() {
            return Ok(0);
        }

        let block_hash_str = format!("{:?}", block_hash);
        let count = indexer
            .index_logs(block_number, &block_hash_str, &all_raw_logs)
            .await?;

        debug!(
            "Indexed {} logs for block {} (chain_id={})",
            count, block_number, self.chain_id
        );

        Ok(count)
    }
}

/// Errors that can occur during RPC sync.
#[derive(Debug, thiserror::Error)]
pub enum RpcSyncError {
    #[error("Invalid RPC URL: {0}")]
    InvalidUrl(String),

    #[error("EthClient error: {0}")]
    EthClientError(#[from] ethrex_rpc::clients::EthClientError),

    #[error("Block hash mismatch: expected {expected}, got {actual}")]
    BlockHashMismatch { expected: H256, actual: H256 },

    #[error("Block conversion error: {0}")]
    BlockConversionError(String),

    #[error("Blockchain error: {0}")]
    BlockchainError(#[from] ethrex_blockchain::error::ChainError),

    #[error("Store error: {0}")]
    StoreError(#[from] ethrex_storage::error::StoreError),

    #[error("RLP decode error: {0}")]
    RlpDecodeError(#[from] ethrex_rlp::error::RLPDecodeError),

    #[error("Indexer error: {0}")]
    IndexerError(#[from] crate::berachain_indexer::IndexerError),
}
