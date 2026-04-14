//! Generic Event Indexer
//!
//! Config-driven event indexing - add contracts via config file, no code changes.

use crate::config::IndexerConfig;
use crate::events::{decode_log, EventSignature};
use crate::http_client::HttpClient;
use crate::http_client::RpcLog;
use std::collections::HashMap;
use tracing::{info, warn};

/// Manages event signatures for all contracts
pub struct EventRegistry {
    /// Map: address -> (contract_name, events)
    contracts: HashMap<String, (String, HashMap<String, EventSignature>)>,
}

impl EventRegistry {
    /// Build registry from config
    pub fn from_config(config: &IndexerConfig) -> Result<Self, RegistryError> {
        let mut contracts = HashMap::new();

        for contract in &config.contracts {
            let mut events = HashMap::new();

            for event_config in &contract.events {
                let sig = Self::build_event_signature(event_config)?;
                events.insert(event_config.name.clone(), sig);
            }

            contracts.insert(
                contract.address.to_lowercase(),
                (contract.name.clone(), events),
            );
        }

        Ok(Self { contracts })
    }

    /// Build an EventSignature from config
    fn build_event_signature(config: &crate::config::EventConfig) -> Result<EventSignature, RegistryError> {
        if let Some(topic0_hex) = &config.topic0 {
            Ok(EventSignature::with_topic0(topic0_hex, &config.name))
        } else if let Some(sig) = &config.signature {
            EventSignature::from_signature(sig)
                .map_err(|e| RegistryError::InvalidEvent(e.to_string()))
        } else {
            Err(RegistryError::MissingTopic0(config.name.clone()))
        }
    }

    /// Get event signature for a contract address and event name
    pub fn get(&self, address: &str, event_name: &str) -> Option<&EventSignature> {
        self.contracts
            .get(&address.to_lowercase())
            .and_then(|(_, events)| events.get(event_name))
    }

    /// Get contract name
    pub fn contract_name(&self, address: &str) -> Option<&str> {
        self.contracts
            .get(&address.to_lowercase())
            .map(|(name, _)| name.as_str())
    }

    /// Get all addresses we're tracking
    pub fn addresses(&self) -> Vec<String> {
        self.contracts.keys().cloned().collect()
    }

    /// Get all events for an address
    pub fn events(&self, address: &str) -> Vec<&EventSignature> {
        self.contracts
            .get(&address.to_lowercase())
            .map(|(_, events)| events.values().collect())
            .unwrap_or_default()
    }
}

/// Generic event indexer - sync version using spawn_blocking
pub struct EventIndexer {
    client: HttpClient,
    registry: EventRegistry,
}

impl EventIndexer {
    /// Create a new event indexer
    pub fn new(rpc_url: &str, registry: EventRegistry) -> Result<Self, IndexerError> {
        let client = HttpClient::new(rpc_url)
            .map_err(|e| IndexerError::ClientError(e))?;

        Ok(Self { client, registry })
    }

    /// Index events for a range of blocks
    pub fn index_blocks(&self, from_block: u64, to_block: u64) -> Result<IndexStats, IndexerError> {
        let mut stats = IndexStats::default();
        let addresses = self.registry.addresses();

        for address in &addresses {
            let events = self.registry.events(address);
            for event in &events {
                match self.index_event_range(address, event, from_block, to_block) {
                    Ok(count) => {
                        if count > 0 {
                            stats.events_indexed += count;
                            info!(
                                "Indexed {} {} events for {} (blocks {}-{})",
                                count,
                                event.name,
                                address,
                                from_block,
                                to_block
                            );
                        }
                    }
                    Err(e) => {
                        warn!("Failed to index {} for {}: {}", event.name, address, e);
                        stats.errors += 1;
                    }
                }
            }
        }

        stats.blocks_processed = to_block.saturating_sub(from_block) + 1;
        Ok(stats)
    }

    /// Index a specific event type for a range (sync version)
    fn index_event_range(
        &self,
        address: &str,
        event: &EventSignature,
        from_block: u64,
        to_block: u64,
    ) -> Result<usize, IndexerError> {
        // Build topic0 hex string
        let topic0_hex = format!(
            "0x{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            event.topic0[0], event.topic0[1], event.topic0[2], event.topic0[3],
            event.topic0[4], event.topic0[5], event.topic0[6], event.topic0[7],
            event.topic0[8], event.topic0[9], event.topic0[10], event.topic0[11],
            event.topic0[12], event.topic0[13], event.topic0[14], event.topic0[15],
            event.topic0[16], event.topic0[17], event.topic0[18], event.topic0[19],
            event.topic0[20], event.topic0[21], event.topic0[22], event.topic0[23],
            event.topic0[24], event.topic0[25], event.topic0[26], event.topic0[27],
            event.topic0[28], event.topic0[29], event.topic0[30], event.topic0[31]
        );

        // Get logs (blocking)
        let logs = self.client
            .get_logs(from_block, to_block, address, vec![topic0_hex])
            .map_err(|e| IndexerError::ClientError(e))?;

        let contract_name = self.registry.contract_name(address).unwrap_or("Unknown");
        let mut count = 0;

        for log in &logs {
            match decode_log(address, &log.topics, &log.data, event) {
                Ok(decoded) => {
                    // Just print for now - could write to file/db
                    if count == 0 {
                        info!("Sample decoded {} event from {}: {:?}", event.name, contract_name, decoded.fields);
                    }
                    count += 1;
                }
                Err(e) => {
                    warn!("Failed to decode log: {}", e);
                }
            }
        }

        Ok(count)
    }

    /// Query events from logs in a block range (for discovery)
    pub fn query_logs(&self, address: &str, event_name: &str, from_block: u64, to_block: u64) -> Result<Vec<QueriedEvent>, IndexerError> {
        let event = self.registry.get(address, event_name)
            .ok_or_else(|| IndexerError::NotFound(format!("Event {} not found for {}", event_name, address)))?;

        let topic0_hex = format!(
            "0x{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            event.topic0[0], event.topic0[1], event.topic0[2], event.topic0[3],
            event.topic0[4], event.topic0[5], event.topic0[6], event.topic0[7],
            event.topic0[8], event.topic0[9], event.topic0[10], event.topic0[11],
            event.topic0[12], event.topic0[13], event.topic0[14], event.topic0[15],
            event.topic0[16], event.topic0[17], event.topic0[18], event.topic0[19],
            event.topic0[20], event.topic0[21], event.topic0[22], event.topic0[23],
            event.topic0[24], event.topic0[25], event.topic0[26], event.topic0[27],
            event.topic0[28], event.topic0[29], event.topic0[30], event.topic0[31]
        );

        let logs = self.client
            .get_logs(from_block, to_block, address, vec![topic0_hex])
            .map_err(|e| IndexerError::ClientError(e))?;

        let contract_name = self.registry.contract_name(address).unwrap_or("Unknown");
        let mut events = Vec::new();

        for log in logs {
            match decode_log(address, &log.topics, &log.data, event) {
                Ok(decoded) => {
                    events.push(QueriedEvent {
                        contract_address: address.to_string(),
                        contract_name: contract_name.to_string(),
                        event_name: event.name.clone(),
                        block_number: parse_hex_uint(&log.block_number),
                        tx_hash: log.transaction_hash,
                        log_index: parse_hex_uint(&log.log_index),
                        fields: decoded.fields,
                    });
                }
                Err(e) => {
                    warn!("Failed to decode log: {}", e);
                }
            }
        }

        Ok(events)
    }
}

/// A queried event with all fields
#[derive(Debug)]
pub struct QueriedEvent {
    pub contract_address: String,
    pub contract_name: String,
    pub event_name: String,
    pub block_number: u64,
    pub tx_hash: String,
    pub log_index: u64,
    pub fields: std::collections::HashMap<String, String>,
}

/// Indexing statistics
#[derive(Debug, Default)]
pub struct IndexStats {
    pub blocks_processed: u64,
    pub events_indexed: usize,
    pub errors: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum IndexerError {
    #[error("Client error: {0}")]
    ClientError(String),

    #[error("Not found: {0}")]
    NotFound(String),
}

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("Invalid event: {0}")]
    InvalidEvent(String),

    #[error("Missing topic0 for event: {0}")]
    MissingTopic0(String),
}

fn parse_hex_uint(s: &str) -> u64 {
    let s = s.trim_start_matches("0x");
    u64::from_str_radix(s, 16).unwrap_or(0)
}
