//! Lightweight P2P Transaction Gossip Client
//!
//! A minimal P2P client for receiving Ethereum transaction gossip.
//! Designed for light clients that only care about pending transactions.
//!
//! ## Features
//!
//! - Discv5 peer discovery (without full Store dependency)
//! - RLPx connection handling
//! - Transaction message parsing
//! - Simple callback interface for received transactions
//!
//! ## No Blockchain Dependencies
//!
//! This crate does NOT depend on:
//! - `ethrex-blockchain` (no mempool, no execution)
//! - `ethrex-storage` (no state storage)
//!
//! ## Example
//!
//! ```ignore
//! use light_tx_gossip::{LightTxGossipClient, TransactionHandler};
//!
//! struct MyHandler;
//!
//! impl TransactionHandler for MyHandler {
//!     fn on_transactions(&self, txs: Vec<Transaction>, peer_id: H256) {
//!         for tx in txs {
//!             println!("Received tx: {:?}", tx.hash());
//!         }
//!     }
//! }
//! ```

pub mod client;
pub mod discov5;
pub mod error;
pub mod handler;
pub mod rlpx;
pub mod transactions;
pub mod types;

pub use client::{ClientConfig, LightTxGossipClient, BERACHAIN_CHAIN_ID, BERACHAIN_NETWORK_ID};
pub use discov5::Discv5Light;
pub use error::Error;
pub use handler::{TransactionHandler, TransactionHandlerFn};
pub use rlpx::RLPxConnection;
pub use transactions::TransactionMessage;
pub use types::{ForkId, H256, NetworkConfig, Node, SecretKey};
