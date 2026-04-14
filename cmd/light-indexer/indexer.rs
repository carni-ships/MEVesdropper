//! Light Indexer - SQLite-based event indexer
//!
//! Standalone indexer module that doesn't depend on Ethrex blockchain/storage.
//! Uses libsql (SQLite) for storage.

use std::path::Path;
use std::sync::Arc;

use ethrex_common::H160;
use libsql::{Builder, Connection};
use tokio::sync::Mutex;
use tracing::{error, info};

/// Berachain contract addresses
pub fn get_addresses(chain_id: u64) -> Vec<H160> {
    match chain_id {
        80094 => vec![
            // BGT
            H160([
                0x65, 0x6b, 0x95, 0xE5, 0x50, 0xC0, 0x79, 0xa9, 0xff, 0xe5, 0x48, 0xbd, 0x40,
                0x85, 0xc7, 0x24, 0x18, 0xCe, 0xb1, 0xdB,
            ]),
            // Staking
            H160([
                0xb7, 0x9b, 0x43, 0xdB, 0xA8, 0x21, 0xCb, 0x67, 0x75, 0x12, 0x76, 0xCe,
                0x05, 0x0f, 0xF4, 0x11, 0x14, 0x45, 0xfB, 0x99,
            ]),
            // Governance
            H160([
                0x4f, 0x4A, 0x5c, 0x21, 0x94, 0xB8, 0xe8, 0x56, 0xb7, 0xa0, 0x5B, 0x34,
                0x8F, 0x6b, 0xA3, 0x97, 0x8F, 0xB6, 0xf6, 0xD5,
            ]),
        ],
        80069 => vec![
            // BGT (same address)
            H160([
                0x65, 0x6b, 0x95, 0xE5, 0x50, 0xC0, 0x79, 0xa9, 0xff, 0xe5, 0x48, 0xbd, 0x40,
                0x85, 0xc7, 0x24, 0x18, 0xCe, 0xb1, 0xdB,
            ]),
            // Staking (bepolia)
            H160([
                0x17, 0x6c, 0x08, 0x1E, 0x95, 0xC8, 0x2C, 0xA6, 0x8D, 0xEa, 0x20, 0xCA,
                0x41, 0x9C, 0x75, 0x06, 0xaa, 0x06, 0x3C, 0x24,
            ]),
            // Governance (same address)
            H160([
                0x4f, 0x4A, 0x5c, 0x21, 0x94, 0xB8, 0xe8, 0x56, 0xb7, 0xa0, 0x5B, 0x34,
                0x8F, 0x6b, 0xA3, 0x97, 0x8F, 0xB6, 0xf6, 0xD5,
            ]),
        ],
        _ => vec![],
    }
}

/// Raw log for indexing
#[derive(Debug, Clone)]
pub struct RawLog {
    pub address: H160,
    pub tx_hash: String,
    pub log_index: u64,
    pub topics: Vec<String>,
    pub data: Vec<u8>,
}

/// Indexer statistics
#[derive(Debug, Clone, serde::Serialize)]
pub struct IndexerStats {
    pub bgt_events: u64,
    pub staking_events: u64,
    pub governance_events: u64,
    pub latest_indexed_block: Option<u64>,
}

/// Light Indexer
pub struct LightIndexer {
    write_conn: Arc<Mutex<Connection>>,
    read_conn: Connection,
    chain_id: u64,
}

impl LightIndexer {
    pub async fn new<P: AsRef<Path>>(db_path: P, chain_id: u64) -> Result<Self, IndexerError> {
        let db_path = db_path.as_ref();

        // Create directory if needed
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| IndexerError::IoError(e))?;
        }

        let db = Builder::new_local(db_path)
            .build()
            .await
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;

        let write_conn = db
            .connect()
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
        let read_conn = db
            .connect()
            .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;

        let indexer = Self {
            write_conn: Arc::new(Mutex::new(write_conn)),
            read_conn,
            chain_id,
        };

        indexer.init_schema().await?;

        info!("Light indexer initialized for chain_id {}", chain_id);

        Ok(indexer)
    }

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

    fn get_table_name(&self, address: H160) -> Option<&'static str> {
        let addresses = get_addresses(self.chain_id);
        if !addresses.contains(&address) {
            return None;
        }

        // Compare by first few bytes to determine type
        match address.0[19] {
            // Simplified matching based on last byte (for demo - real impl would check full address)
            0xDB => Some("bgt_events"),     // BGT address ends with DB
            0x99 => Some("staking_events"), // Staking ends with 99
            0xD5 => Some("governance_events"), // Governance ends with D5
            _ => None,
        }
    }

    pub async fn index_logs(
        &self,
        block_number: u64,
        block_hash: &str,
        logs: &[RawLog],
    ) -> Result<usize, IndexerError> {
        let mut total_count = 0;

        for log in logs {
            let table_name = match self.get_table_name(log.address) {
                Some(name) => name,
                None => continue,
            };

            let conn = self.write_conn.lock().await;
            let result = conn
                .execute(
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
                )
                .await;

            match result {
                Ok(_) => total_count += 1,
                Err(e) => {
                    let err_str = e.to_string();
                    if !err_str.contains("UNIQUE constraint") {
                        error!("Failed to index log: {}", e);
                    }
                }
            }
        }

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
                let block: Option<i64> = r
                    .get(0)
                    .map_err(|e| IndexerError::DatabaseError(e.to_string()))?;
                Ok(block.map(|v| v as u64))
            }
            None => Ok(None),
        }
    }

    pub async fn get_stats(&self) -> Result<IndexerStats, IndexerError> {
        let bgt_events = self.get_event_count("bgt_events").await?;
        let staking_events = self.get_event_count("staking_events").await?;
        let governance_events = self.get_event_count("governance_events").await?;
        let latest_indexed_block = self.get_latest_indexed_block().await?;

        Ok(IndexerStats {
            bgt_events,
            staking_events,
            governance_events,
            latest_indexed_block,
        })
    }

    async fn get_event_count(&self, table: &str) -> Result<u64, IndexerError> {
        let conn = &self.read_conn;
        let query = format!("SELECT COUNT(*) FROM {}", table);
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
}

#[derive(Debug, thiserror::Error)]
pub enum IndexerError {
    #[error("Database error: {0}")]
    DatabaseError(String),

    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
}
