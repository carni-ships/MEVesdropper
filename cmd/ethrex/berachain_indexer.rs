//! Berachain Data Indexer
//!
//! This module provides a SQLite-based indexer for Berachain-specific on-chain data:
//! - BGT (Bera Governance Token) events
//! - Staking events
//! - Governance events
//!
//! It integrates with the RPC sync loop to index blocks as they are synced.

use std::path::Path;
use std::sync::Arc;

use ethrex_common::H160;
use libsql::{Builder, Connection};
use tokio::sync::Mutex;
use tracing::{debug, error, info};

/// Berachain contract addresses for event indexing
pub mod addresses {
    use ethrex_common::H160;

    // BGT - Bera Governance Token
    pub const BGT_MAINNET: H160 = H160([
        0x65, 0x6b, 0x95, 0xE5, 0x50, 0xC0, 0x79, 0xa9, 0xff, 0xe5, 0x48, 0xbd, 0x40, 0x85,
        0xc7, 0x24, 0x18, 0xCe, 0xb1, 0xdB,
    ]);
    pub const BGT_BEPOLIA: H160 = H160([
        0x65, 0x6b, 0x95, 0xE5, 0x50, 0xC0, 0x79, 0xa9, 0xff, 0xe5, 0x48, 0xbd, 0x40, 0x85,
        0xc7, 0x24, 0x18, 0xCe, 0xb1, 0xdB,
    ]);

    // StakingPoolFactory
    pub const STAKING_FACTORY_MAINNET: H160 = H160([
        0xb7, 0x9b, 0x43, 0xdB, 0xA8, 0x21, 0xCb, 0x67, 0x75, 0x12, 0x76, 0xCe, 0x05, 0x0f,
        0xF4, 0x11, 0x14, 0x45, 0xfB, 0x99,
    ]);
    pub const STAKING_FACTORY_BEPOLIA: H160 = H160([
        0x17, 0x6c, 0x08, 0x1E, 0x95, 0xC8, 0x2C, 0xA6, 0x8D, 0xEa, 0x20, 0xCA, 0x41, 0x9C,
        0x75, 0x06, 0xaa, 0x06, 0x3C, 0x24,
    ]);

    // Governance
    pub const GOVERNANCE_MAINNET: H160 = H160([
        0x4f, 0x4A, 0x5c, 0x21, 0x94, 0xB8, 0xe8, 0x56, 0xb7, 0xa0, 0x5B, 0x34, 0x8F,
        0x6b, 0xA3, 0x97, 0x8F, 0xB6, 0xf6, 0xD5,
    ]);
    pub const GOVERNANCE_BEPOLIA: H160 = H160([
        0x4f, 0x4A, 0x5c, 0x21, 0x94, 0xB8, 0xe8, 0x56, 0xb7, 0xa0, 0x5B, 0x34, 0x8F,
        0x6b, 0xA3, 0x97, 0x8F, 0xB6, 0xf6, 0xD5,
    ]);

    /// Helper to get addresses based on chain ID
    pub fn get_addresses(chain_id: u64) -> Vec<H160> {
        match chain_id {
            80094 => vec![BGT_MAINNET, STAKING_FACTORY_MAINNET, GOVERNANCE_MAINNET],
            80069 => vec![BGT_BEPOLIA, STAKING_FACTORY_BEPOLIA, GOVERNANCE_BEPOLIA],
            _ => vec![],
        }
    }

    /// Check if an address is a known Berachain contract
    pub fn is_berachain_contract(address: H160, chain_id: u64) -> Option<ContractType> {
        let addrs = get_addresses(chain_id);
        if addrs.contains(&address) {
            if address == BGT_MAINNET || (chain_id == 80069 && address == BGT_BEPOLIA) {
                Some(ContractType::BGT)
            } else if address == STAKING_FACTORY_MAINNET
                || (chain_id == 80069 && address == STAKING_FACTORY_BEPOLIA)
            {
                Some(ContractType::Staking)
            } else if address == GOVERNANCE_MAINNET
                || (chain_id == 80069 && address == GOVERNANCE_BEPOLIA)
            {
                Some(ContractType::Governance)
            } else {
                None
            }
        } else {
            None
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ContractType {
        BGT,
        Staking,
        Governance,
    }
}

/// Indexer for Berachain-specific on-chain data
#[derive(Debug)]
pub struct BerachainIndexer {
    write_conn: Arc<Mutex<Connection>>,
    read_conn: Connection,
    chain_id: u64,
}

impl BerachainIndexer {
    /// Creates a new indexer with the given database path
    pub async fn new<P: AsRef<Path>>(db_path: P, chain_id: u64) -> Result<Self, IndexerError> {
        let db_path = db_path.as_ref();

        // Create directory if it doesn't exist
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| IndexerError::IoError(e))?;
        }

        // Build database using local builder (async)
        let db = Builder::new_local(db_path)
            .build()
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;

        let write_conn = db.connect().map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        let read_conn = db.connect().map_err(|e| IndexerError::DatabaseError(e.to_string()))?;

        let indexer = Self {
            write_conn: Arc::new(Mutex::new(write_conn)),
            read_conn,
            chain_id,
        };

        indexer.init_schema().await?;

        info!(
            "Berachain indexer initialized for chain_id {} at {:?}",
            chain_id,
            db_path
        );

        Ok(indexer)
    }

    /// Initializes the database schema
    async fn init_schema(&self) -> Result<(), IndexerError> {
        let schema = r#"
            CREATE TABLE IF NOT EXISTS bgt_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                block_number INTEGER NOT NULL,
                block_hash TEXT NOT NULL,
                transaction_hash TEXT NOT NULL,
                log_index INTEGER NOT NULL,
                address TEXT NOT NULL,
                topic0 TEXT NOT NULL,
                topic1 TEXT,
                topic2 TEXT,
                topic3 TEXT,
                data TEXT,
                UNIQUE(block_number, transaction_hash, log_index)
            );

            CREATE TABLE IF NOT EXISTS staking_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                block_number INTEGER NOT NULL,
                block_hash TEXT NOT NULL,
                transaction_hash TEXT NOT NULL,
                log_index INTEGER NOT NULL,
                address TEXT NOT NULL,
                topic0 TEXT NOT NULL,
                topic1 TEXT,
                topic2 TEXT,
                topic3 TEXT,
                data TEXT,
                UNIQUE(block_number, transaction_hash, log_index)
            );

            CREATE TABLE IF NOT EXISTS governance_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                block_number INTEGER NOT NULL,
                block_hash TEXT NOT NULL,
                transaction_hash TEXT NOT NULL,
                log_index INTEGER NOT NULL,
                address TEXT NOT NULL,
                topic0 TEXT NOT NULL,
                topic1 TEXT,
                topic2 TEXT,
                topic3 TEXT,
                data TEXT,
                UNIQUE(block_number, transaction_hash, log_index)
            );

            CREATE INDEX IF NOT EXISTS idx_bgt_block ON bgt_events(block_number);
            CREATE INDEX IF NOT EXISTS idx_staking_block ON staking_events(block_number);
            CREATE INDEX IF NOT EXISTS idx_governance_block ON governance_events(block_number);

            CREATE TABLE IF NOT EXISTS indexed_blocks (
                block_number INTEGER PRIMARY KEY,
                indexed_at INTEGER NOT NULL DEFAULT (strftime('%s', 'now'))
            );
        "#;

        let conn = self.write_conn.lock().await;
        conn.execute_batch(schema)
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;

        Ok(())
    }

    /// Indexes raw logs for a specific address category
    pub async fn index_logs(
        &self,
        block_number: u64,
        block_hash: &str,
        logs: &[RawLog],
    ) -> Result<usize, IndexerError> {
        let mut total_count = 0;

        for log in logs {
            // Determine which table this address belongs to
            let table_name = if let Some(contract_type) =
                addresses::is_berachain_contract(log.address, self.chain_id)
            {
                match contract_type {
                    addresses::ContractType::BGT => "bgt_events",
                    addresses::ContractType::Staking => "staking_events",
                    addresses::ContractType::Governance => "governance_events",
                }
            } else {
                continue;
            };

            let conn = self.write_conn.lock().await;
            let result = conn.execute(
                &format!(
                    "INSERT OR IGNORE INTO {} (block_number, block_hash, transaction_hash, log_index, address, topic0, topic1, topic2, topic3, data) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    table_name
                ),
                [
                    block_number.to_string(),
                    block_hash.to_string(),
                    log.tx_hash.clone(),
                    log.log_index.to_string(),
                    format!("{:?}", log.address),
                    log.topics.first().cloned().unwrap_or_default(),
                    log.topics.get(1).cloned().unwrap_or_default(),
                    log.topics.get(2).cloned().unwrap_or_default(),
                    log.topics.get(3).cloned().unwrap_or_default(),
                    hex::encode(&log.data),
                ],
            ).await;

            match result {
                Ok(_) => total_count += 1,
                Err(e) => {
                    // Ignore duplicate key errors (UNIQUE constraint)
                    let err_str = e.to_string();
                    if !err_str.contains("UNIQUE constraint") && !err_str.contains("duplicate key") {
                        error!("Failed to index log: {}", e);
                    }
                }
            }
        }

        // Mark block as indexed
        if total_count > 0 {
            let conn = self.write_conn.lock().await;
            conn.execute(
                "INSERT OR IGNORE INTO indexed_blocks (block_number) VALUES (?)",
                [block_number.to_string()],
            )
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        }

        Ok(total_count)
    }

    /// Checks if a block has already been indexed
    pub async fn is_block_indexed(&self, block_number: u64) -> Result<bool, IndexerError> {
        let conn = &self.read_conn;
        let stmt = conn
            .prepare("SELECT 1 FROM indexed_blocks WHERE block_number = ?")
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        let mut rows = stmt
            .query([block_number])
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        let exists = rows
            .next()
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?
            .is_some();
        Ok(exists)
    }

    /// Gets the count of indexed events
    pub async fn get_event_count(&self, event_type: &str) -> Result<u64, IndexerError> {
        let conn = &self.read_conn;
        let query = format!("SELECT COUNT(*) FROM {}", event_type);
        let stmt = conn
            .prepare(&query)
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        let mut rows = stmt
            .query(())
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        let row = rows
            .next()
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?
            .ok_or_else(|| IndexerError::DatabaseError("No row returned".to_string()))?;
        let count: i64 = row
            .get(0)
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        Ok(count as u64)
    }

    /// Gets the latest indexed block number
    pub async fn get_latest_indexed_block(&self) -> Result<Option<u64>, IndexerError> {
        let conn = &self.read_conn;
        let stmt = conn
            .prepare("SELECT MAX(block_number) FROM indexed_blocks")
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        let mut rows = stmt
            .query(())
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        let row = rows
            .next()
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        match row {
            Some(r) => {
                let count: Option<i64> = r
                    .get(0)
                    .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
                Ok(count.map(|v| v as u64))
            }
            None => Ok(None),
        }
    }

    /// Gets events by type within a block range
    pub async fn get_events_by_block_range(
        &self,
        event_type: &str,
        from_block: u64,
        to_block: u64,
    ) -> Result<Vec<IndexedEvent>, IndexerError> {
        let conn = &self.read_conn;
        let query = format!(
            "SELECT block_number, block_hash, transaction_hash, log_index, address, topic0, topic1, topic2, topic3, data FROM {} WHERE block_number >= ? AND block_number <= ? ORDER BY block_number, log_index",
            event_type
        );
        let stmt = conn
            .prepare(&query)
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        let mut rows = stmt
            .query([from_block.to_string(), to_block.to_string()])
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;

        let mut events = Vec::new();
        while let Some(row) = rows
            .next()
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?
        {
            let block_number: i64 = row
                .get(0)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
            let block_hash: String = row
                .get(1)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
            let tx_hash: String = row
                .get(2)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
            let log_index: i64 = row
                .get(3)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
            let address: String = row
                .get(4)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
            let topic0: String = row
                .get(5)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
            let topic1: Option<String> = row
                .get(6)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
            let topic2: Option<String> = row
                .get(7)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
            let topic3: Option<String> = row
                .get(8)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
            let data: Option<String> = row
                .get(9)
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;

            events.push(IndexedEvent {
                block_number: block_number as u64,
                block_hash,
                transaction_hash: tx_hash,
                log_index: log_index as u64,
                address,
                topic0,
                topic1,
                topic2,
                topic3,
                data: data.map(|d| hex::decode(d).unwrap_or_default()).unwrap_or_default(),
            });
        }
        Ok(events)
    }

    /// Gets the indexer statistics
    pub async fn get_stats(&self) -> Result<IndexerStats, IndexerError> {
        Ok(IndexerStats {
            bgt_events: self.get_event_count("bgt_events").await?,
            staking_events: self.get_event_count("staking_events").await?,
            governance_events: self.get_event_count("governance_events").await?,
            latest_indexed_block: self.get_latest_indexed_block().await?,
        })
    }

    /// Backfills events for a range of blocks using an RPC client
    /// Returns the number of events indexed
    pub async fn backfill_range<F>(
        &self,
        from_block: u64,
        to_block: u64,
        eth_client: &ethrex_rpc::clients::eth::EthClient,
        mut progress_callback: F,
    ) -> Result<u64, IndexerError>
    where
        F: FnMut(u64, u64), // (current_block, total_blocks)
    {
        use ethrex_common::U256;
        use ethrex_rpc::types::receipt::RpcLog;

        let total_blocks = to_block.saturating_sub(from_block).saturating_add(1);
        let mut total_indexed = 0u64;

        for block_num in from_block..=to_block {
            // Check if already indexed
            if self.is_block_indexed(block_num).await? {
                debug!("Block {} already indexed, skipping", block_num);
                progress_callback(block_num, total_blocks);
                continue;
            }

            // Fetch block hash first
            let block = eth_client
                .get_block_by_number(
                    ethrex_rpc::types::block_identifier::BlockIdentifier::Number(block_num),
                    false,
                )
                .await
                .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;

            let block_hash = format!("{:?}", block.hash);

            // Fetch logs for each Berachain contract address
            let addresses_list = addresses::get_addresses(self.chain_id);
            let block_param = U256::from(block_num);

            for address in addresses_list {
                let logs: Vec<RpcLog> = eth_client
                    .get_logs(block_param, block_param, address, vec![])
                    .await
                    .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;

                if logs.is_empty() {
                    continue;
                }

                let raw_logs: Vec<RawLog> = logs
                    .into_iter()
                    .map(|log| RawLog {
                        address: H160(log.log.address.0),
                        tx_hash: format!("{:?}", log.transaction_hash),
                        log_index: log.log_index,
                        topics: log.log.topics.iter().map(|t| format!("{:?}", t)).collect(),
                        data: log.log.data.to_vec(),
                    })
                    .collect();

                let count = self
                    .index_logs(block_num, &block_hash, &raw_logs)
                    .await?;
                total_indexed += count as u64;
            }

            progress_callback(block_num, total_blocks);
        }

        Ok(total_indexed)
    }
}

/// Statistics about the indexer
#[derive(Debug, Clone, serde::Serialize)]
pub struct IndexerStats {
    pub bgt_events: u64,
    pub staking_events: u64,
    pub governance_events: u64,
    pub latest_indexed_block: Option<u64>,
}

/// An indexed event retrieved from the database
#[derive(Debug, Clone, serde::Serialize)]
pub struct IndexedEvent {
    pub block_number: u64,
    pub block_hash: String,
    pub transaction_hash: String,
    pub log_index: u64,
    pub address: String,
    pub topic0: String,
    pub topic1: Option<String>,
    pub topic2: Option<String>,
    pub topic3: Option<String>,
    pub data: Vec<u8>,
}

/// Raw log structure for indexing
#[derive(Debug, Clone)]
pub struct RawLog {
    pub address: H160,
    pub tx_hash: String,
    pub log_index: u64,
    pub topics: Vec<String>,
    pub data: Vec<u8>,
}

/// Errors that can occur during indexing
#[derive(Debug, thiserror::Error)]
pub enum IndexerError {
    #[error("Database error: {0}")]
    DatabaseError(String),

    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),

    #[error("Block not found: {0}")]
    BlockNotFound(u64),
}
