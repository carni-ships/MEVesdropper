//! MEVesdropper P2P - Lightweight P2P transaction gossip client
//!
//! A minimal P2P client that connects to Ethereum nodes and receives
//! transaction gossip. Designed for light clients that only care about
//! pending transactions.

pub mod client;
pub mod discov5;
pub mod error;
pub mod handler;
pub mod rlpx;
pub mod transactions;
pub mod types;

// Re-export commonly used types
pub use client::{ClientConfig, LightTxGossipClient, BERACHAIN_CHAIN_ID};
pub use discov5::Discv5Light;
pub use error::Error;
pub use handler::TransactionHandler;
pub use types::{ForkId, H256, H512, NetworkConfig, Node};
