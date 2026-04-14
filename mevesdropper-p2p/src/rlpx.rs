//! RLPx (Remote Procedure Call protocol) for P2P connections
//!
//! Handles the Ethereum RLPx protocol for peer-to-peer communication.
//! This is a simplified stub - full ECIES encryption requires ethrex_rlp API.

use crate::error::Error;
use crate::handler::TransactionHandler;
use crate::types::{ForkId, Node, H256};
use rlp::RlpStream;
use secp256k1::SecretKey;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::debug;

/// RLPx protocol version
pub const RLPX_VERSION: u8 = 5;

/// ETH protocol version for capability negotiation
pub const ETH_VERSION: u8 = 70;

/// ETH capability offset for message codes
pub const ETH_CAPABILITY_OFFSET: u8 = 0x10;

/// RLPx connection state for a single peer
#[allow(dead_code)]
pub struct RLPxConnection {
    node: Node,
    stream: TcpStream,
    handler: Arc<dyn TransactionHandler>,
    is_initiator: bool,
}

impl RLPxConnection {
    /// Connect to a peer and perform RLPx handshake
    pub async fn connect(
        node: &Node,
        handler: Arc<dyn TransactionHandler>,
        _secret_key: &SecretKey,
    ) -> Result<Self, Error> {
        use tokio::time::{timeout, Duration};

        let addr = node.tcp_addr();

        // Timeout the TCP connection after 5 seconds
        let stream = timeout(Duration::from_secs(5), TcpStream::connect(addr))
            .await
            .map_err(|_| Error::Connection(format!("Connection timeout to {}", addr)))?
            .map_err(|e| Error::Connection(format!("Failed to connect to {}: {}", addr, e)))?;

        Ok(Self {
            node: node.clone(),
            stream,
            handler,
            is_initiator: true,
        })
    }

    /// Send ETH Status message
    pub async fn send_eth_status(
        &mut self,
        chain_id: u64,
        genesis_hash: H256,
        fork_id: &ForkId,
        best_block: u64,
    ) -> Result<(), Error> {
        // Encode status message
        let mut rlp = RlpStream::new();
        rlp.append(&(ETH_VERSION as u64));
        rlp.append(&chain_id);
        rlp.append(&0u128); // td
        rlp.append(&best_block);
        rlp.append(&genesis_hash.as_bytes());
        rlp.append(&fork_id.fork_hash.as_bytes());
        rlp.append(&fork_id.fork_next);

        let data = rlp.out();

        // Send length prefix + data
        let len = (data.len() as u16).to_be_bytes();
        self.stream.write_all(&len).await.map_err(|e| {
            Error::Connection(format!("Failed to send status length: {}", e))
        })?;
        self.stream.write_all(&data).await.map_err(|e| {
            Error::Connection(format!("Failed to send status: {}", e))
        })?;

        Ok(())
    }

    /// Receive and handle a message
    pub async fn recv_message(&mut self) -> Result<(), Error> {
        // Read frame header (2 bytes)
        let mut len_buf = [0u8; 2];
        self.stream.read_exact(&mut len_buf).await.map_err(|e| {
            Error::Connection(format!("Failed to read frame length: {}", e))
        })?;
        let frame_len = u16::from_be_bytes(len_buf) as usize;

        if frame_len > 65536 {
            return Err(Error::Protocol("Frame too large".into()));
        }

        let mut frame_buf = vec![0u8; frame_len];
        self.stream.read_exact(&mut frame_buf).await.map_err(|e| {
            Error::Connection(format!("Failed to read frame: {}", e))
        })?;

        debug!("Received {} bytes from peer", frame_len);

        Ok(())
    }

    /// Disconnect gracefully
    pub async fn disconnect(&mut self) -> Result<(), Error> {
        self.stream.shutdown().await.map_err(|e| {
            Error::Connection(format!("Failed to disconnect: {}", e))
        })?;
        Ok(())
    }
}
