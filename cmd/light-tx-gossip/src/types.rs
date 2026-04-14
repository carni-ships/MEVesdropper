//! Type definitions for light-tx-gossip
//!
//! Re-exports types from ethrex-common and adds light-client specific types.

pub use ethrex_common::{H256, H512, U256};
pub use ethrex_common::types::BlockHash;
pub use ethrex_common::types::ForkId;

use base64::Engine;
pub use secp256k1::SecretKey;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::OnceLock;

/// Network configuration for the light client
#[derive(Debug, Clone)]
pub struct NetworkConfig {
    pub bind_addr: IpAddr,
    pub tcp_port: u16,
    pub udp_port: u16,
}

impl NetworkConfig {
    pub fn new(bind_addr: IpAddr, tcp_port: u16, udp_port: u16) -> Self {
        Self {
            bind_addr,
            tcp_port,
            udp_port,
        }
    }

    pub fn bind_tcp_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.tcp_port)
    }

    pub fn bind_udp_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind_addr, self.udp_port)
    }
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            bind_addr: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            tcp_port: 30303,
            udp_port: 30303,
        }
    }
}

/// A connected or connectable peer
#[derive(Debug, Clone)]
pub struct Node {
    pub ip: IpAddr,
    pub udp_port: u16,
    pub tcp_port: u16,
    pub public_key: H512,
    pub id: OnceLock<H256>,
}

impl Node {
    pub fn new(ip: IpAddr, udp_port: u16, tcp_port: u16, public_key: H512) -> Self {
        Self {
            ip,
            udp_port,
            tcp_port,
            public_key,
            id: OnceLock::new(),
        }
    }

    pub fn node_id(&self) -> H256 {
        *self.id.get_or_init(|| node_id(&self.public_key))
    }

    pub fn from_enode_url(enode: &str) -> Result<Self, String> {
        // Format: enode://publickey@ip:port
        let enode = enode.trim_start_matches("enode://");
        let (public_key_hex, rest) = enode
            .split_once('@')
            .ok_or_else(|| "Invalid enode format".to_string())?;

        let public_key = parse_h512(public_key_hex)?;

        let socket_addr: SocketAddr = rest.parse().map_err(|e| format!("Invalid socket: {}", e))?;

        Ok(Self::new(
            socket_addr.ip(),
            socket_addr.port(),
            socket_addr.port(),
            public_key,
        ))
    }

    pub fn udp_addr(&self) -> SocketAddr {
        SocketAddr::new(self.ip, self.udp_port)
    }

    pub fn tcp_addr(&self) -> SocketAddr {
        SocketAddr::new(self.ip, self.tcp_port)
    }
}

impl fmt::Display for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Node({}, {}:{})",
            self.node_id(),
            self.ip,
            self.tcp_port
        )
    }
}

/// Compute node ID from public key (keccak256 of compressed public key)
fn node_id(public_key: &H512) -> H256 {
    use ethrex_crypto::keccak::keccak_hash;
    let hash = keccak_hash(public_key.as_bytes());
    H256::from_slice(&hash)
}

/// Parse H512 from hex string
fn parse_h512(hex: &str) -> Result<H512, String> {
    let hex = hex.trim_start_matches("0x");
    if hex.len() != 128 {
        return Err(format!("H512 hex must be 128 characters, got {}", hex.len()));
    }

    let bytes = hex::decode(hex).map_err(|e| format!("Hex decode error: {}", e))?;
    Ok(H512::from_slice(&bytes))
}

/// ENR (Ethereum Node Record)
#[derive(Debug, Clone)]
pub struct EnrRecord {
    pub signature: H512,
    pub seq: u64,
    pub pairs: Vec<(Vec<u8>, Vec<u8>)>,
}

impl EnrRecord {
    /// Parse ENR from base64 URL string (enr:...)
    pub fn from_enr_url(enr: &str) -> Result<Self, String> {
        let base64_part = enr
            .strip_prefix("enr:")
            .ok_or_else(|| "ENR must start with 'enr:'".to_string())?;

        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let _decoded = URL_SAFE_NO_PAD
            .decode(base64_part)
            .map_err(|e| format!("Base64 decode error: {}", e))?;

        // Simple RLP decode: [signature, seq, ...pairs]
        // For now, return error - we need proper RLP parsing
        Err("ENR parsing not fully implemented".to_string())
    }
}

/// Simple CRC32 implementation using std
#[allow(dead_code)]
fn crc32fast(data: &[u8]) -> u32 {
    // Use a simple CRC32 - in production use the crc32fast crate
    // This is a placeholder - actual implementation would use crc32fast
    let mut hash: u32 = 0xFFFFFFFF;
    for byte in data {
        hash ^= *byte as u32;
        for _ in 0..8 {
            if hash & 1 != 0 {
                hash = (hash >> 1) ^ 0xEDB88320;
            } else {
                hash >>= 1;
            }
        }
    }
    !hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn test_node_from_enode() {
        let enode = "enode://\
            6a35d56cb29734fff7d687908147b24c34dbcbbe97f7415222846a3d11ed4a5ad\
            75dd714700e708b46e44e8fe89ec1b31f111ca49a4a5b9dd2fda1d4f46b158a\
            @34.141.15.100:30303";
        let node = Node::from_enode_url(enode).unwrap();
        assert_eq!(node.ip, IpAddr::from_str("34.141.15.100").unwrap());
        assert_eq!(node.tcp_port, 30303);
    }

}
