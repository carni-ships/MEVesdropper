//! Configuration for generic event indexing
//!
//! Define contracts and events in config.toml, then run the indexer.
//! No code changes needed to index new contracts.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

/// Event definition in config
#[derive(Debug, Clone, Deserialize)]
pub struct EventConfig {
    /// Event name (e.g., "Transfer", "Deposit")
    pub name: String,
    /// Event signature string (e.g., "Transfer(address,address,uint256)")
    /// Used to compute the topic0 if not specified
    pub signature: Option<String>,
    /// Manual topic0 override (hex string)
    pub topic0: Option<String>,
    /// Whether this event is anonymous (no topic0 signature)
    #[serde(default)]
    pub anonymous: bool,
}

/// Contract definition in config
#[derive(Debug, Clone, Deserialize)]
pub struct ContractConfig {
    /// Contract name for display
    pub name: String,
    /// Contract address (hex string with 0x)
    pub address: String,
    /// Optional ABI JSON string or path to .abi file
    pub abi: Option<String>,
    /// Events to index for this contract
    pub events: Vec<EventConfig>,
}

/// Root configuration
#[derive(Debug, Clone, Deserialize)]
pub struct IndexerConfig {
    /// Contracts to index
    #[serde(rename = "contract")]
    pub contracts: Vec<ContractConfig>,
}

impl IndexerConfig {
    /// Load config from a TOML file
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self, ConfigError> {
        let content = std::fs::read_to_string(path).map_err(ConfigError::IoError)?;
        toml::from_str(&content).map_err(|e| ConfigError::ParseError(e.to_string()))
    }

    /// Load config from a TOML string
    pub fn from_str(s: &str) -> Result<Self, ConfigError> {
        toml::from_str(s).map_err(|e| ConfigError::ParseError(e.to_string()))
    }

    /// Build a map of address -> ContractConfig for fast lookup
    pub fn address_map(&self) -> HashMap<String, &ContractConfig> {
        self.contracts
            .iter()
            .map(|c| (c.address.clone().to_lowercase(), c))
            .collect()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),

    #[error("Parse error: {0}")]
    ParseError(String),
}

/// Default config for Berachain HONEY + Vault
pub fn default_berachain_config() -> &'static str {
    r#"
[[contract]]
name = "HONEY"
address = "0xFCBD14DC51f0A4d49d5E53C2e0950e0bC26d0Dce"
abi = "erc20"

[[contract.events]]
name = "Transfer"
signature = "Transfer(address indexed from, address indexed to, uint256 value)"

[[contract]]
name = "Re7HoneyVault"
address = "0x30BbA9CD9Eb8c95824aa42Faa1Bb397b07545bc1"

[[contract.events]]
name = "Transfer"
signature = "Transfer(address indexed from, address indexed to, uint256 value)"

[[contract.events]]
name = "Deposit"
signature = "Deposit(address indexed sender, uint256 amount, uint256 shares)"

[[contract.events]]
name = "Withdraw"
signature = "Withdraw(address indexed sender, uint256 amount, uint256 shares)"
"#
}
