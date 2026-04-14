//! Error types for mevesdropper-p2p

use thiserror::Error;

/// Errors that can occur in the light P2P client
#[derive(Error, Debug)]
pub enum Error {
    #[error("Discovery error: {0}")]
    Discovery(String),

    #[error("Connection error: {0}")]
    Connection(String),

    #[error("Protocol error: {0}")]
    Protocol(String),

    #[error("Encoding error: {0}")]
    Encoding(String),

    #[error("Decoding error: {0}")]
    Decoding(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Timeout")]
    Timeout,

    #[error("Peer rejected: {0}")]
    PeerRejected(String),

    #[error("Not connected")]
    NotConnected,
}
