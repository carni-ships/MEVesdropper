//! MEVesdropper shared types
//!
//! Minimal types for P2P transaction gossip on Berachain.

pub use ethereum_types::{H160, H256, H512, U256, H32};

use serde::{Deserialize, Serialize};

/// Fork ID for ETH protocol handshake
/// See EIP-2124
#[derive(Clone, Debug, PartialEq, Default, Eq, Serialize, Deserialize)]
pub struct ForkId {
    pub fork_hash: H32,
    pub fork_next: u64,
}

impl std::fmt::Display for ForkId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.fork_hash, self.fork_next)
    }
}

impl ForkId {
    /// Create a new ForkId with given hash and next fork block
    pub fn new(fork_hash: H32, fork_next: u64) -> Self {
        Self { fork_hash, fork_next }
    }

    /// Zero fork ID (for testing/initialization)
    pub fn zero() -> Self {
        Self {
            fork_hash: H32::zero(),
            fork_next: 0,
        }
    }
}
