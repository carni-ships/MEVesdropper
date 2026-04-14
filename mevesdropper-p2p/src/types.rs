//! Type definitions for mevesdropper-p2p

use mevesdropper_types::{H256 as TypesH256, H512 as TypesH512};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::OnceLock;
use keccak_hash::keccak;

/// Re-export types from mevesdropper_types
pub use mevesdropper_types::H256;
pub use mevesdropper_types::H512;
pub use mevesdropper_types::ForkId;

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
fn node_id(public_key: &TypesH512) -> TypesH256 {
    let bytes: [u8; 64] = (*public_key).into();
    let hash = keccak(&bytes);
    // Convert from keccak-hash to ethereum-types H256
    let mut result = TypesH256::zero();
    result.as_bytes_mut().copy_from_slice(&hash.0);
    result
}

/// Parse H512 from hex string
fn parse_h512(hex: &str) -> Result<TypesH512, String> {
    let hex = hex.trim_start_matches("0x");
    if hex.len() != 128 {
        return Err(format!("H512 hex must be 128 characters, got {}", hex.len()));
    }

    let bytes = hex::decode(hex).map_err(|e| format!("Hex decode error: {}", e))?;
    let mut result = TypesH512::zero();
    result.as_bytes_mut().copy_from_slice(&bytes);
    Ok(result)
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
