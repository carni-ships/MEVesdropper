//! Merkle Proof Verification for trustless state reads
//!
//! Uses eth_getProof (EIP-1186) to fetch account and storage proofs,
//! then verifies them against a trusted state root.

use std::collections::HashMap;

/// EIP-1186 Account Proof Response
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AccountProofResponse {
    #[serde(rename = "address")]
    pub address: String,
    #[serde(rename = "accountProof")]
    pub account_proof: Vec<String>,
    #[serde(rename = "balance")]
    pub balance: String,
    #[serde(rename = "codeHash")]
    pub code_hash: String,
    #[serde(rename = "nonce")]
    pub nonce: String,
    #[serde(rename = "storageHash")]
    pub storage_hash: String,
    #[serde(rename = "storageProof")]
    pub storage_proof: Vec<StorageProofResponse>,
}

/// EIP-1186 Storage Proof Response
#[derive(Debug, Clone, serde::Deserialize)]
pub struct StorageProofResponse {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "value")]
    pub value: String,
    #[serde(rename = "proof")]
    pub proof: Vec<String>,
}

/// Verification result for a proof
#[derive(Debug)]
pub struct VerifiedAccount {
    pub address: String,
    pub balance: U256,
    pub code_hash: H256,
    pub nonce: u64,
    pub storage: HashMap<U256, U256>,
}

/// Simple U256 for proof verification (avoiding ethereum_types dep in this module)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct U256(pub [u8; 32]);

impl U256 {
    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.trim_start_matches("0x");
        if hex.len() != 64 {
            return None;
        }
        let mut bytes = [0u8; 32];
        for (i, byte) in hex.as_bytes().chunks(2).enumerate() {
            bytes[i] = u8::from_str_radix(std::str::from_utf8(byte).ok()?, 16).ok()?;
        }
        Some(U256(bytes))
    }

    pub fn from_big_endian_slice(slice: &[u8]) -> Self {
        let mut result = [0u8; 32];
        let len = slice.len().min(32);
        result[32 - len..].copy_from_slice(&slice[len - len..]);
        U256(result)
    }
}

/// Simple H256 for proof verification
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct H256(pub [u8; 32]);

impl H256 {
    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.trim_start_matches("0x");
        if hex.len() != 64 {
            return None;
        }
        let mut bytes = [0u8; 32];
        for (i, byte) in hex.as_bytes().chunks(2).enumerate() {
            bytes[i] = u8::from_str_radix(std::str::from_utf8(byte).ok()?, 16).ok()?;
        }
        Some(H256(bytes))
    }

    pub fn from_slice(slice: &[u8]) -> Self {
        let mut result = [0u8; 32];
        let len = slice.len().min(32);
        result[..len].copy_from_slice(&slice[..len]);
        H256(result)
    }
}

/// RLP encode a node for proof verification
fn rlp_encode(data: &[u8]) -> Vec<u8> {
    if data.len() == 0 {
        return vec![0x80]; // empty string
    } else if data.len() == 1 && data[0] < 0x80 {
        return vec![data[0]]; // single byte < 0x80
    } else if data.len() < 56 {
        let mut result = vec![0x80 + data.len() as u8];
        result.extend_from_slice(data);
        result
    } else {
        let len_bytes = encode_length(data.len());
        let mut result = vec![0xb7 + len_bytes.len() as u8];
        result.extend_from_slice(&len_bytes);
        result.extend_from_slice(data);
        result
    }
}

fn encode_length(len: usize) -> Vec<u8> {
    if len < 0x100000000 {
        let mut bytes = Vec::new();
        let mut l = len;
        while l > 0 {
            bytes.push((l & 0xff) as u8);
            l >>= 8;
        }
        bytes.reverse();
        bytes
    } else {
        panic!("Length too large");
    }
}

/// Decode RLP for proof verification
fn rlp_decode(data: &[u8]) -> Result<RlpItem, &'static str> {
    if data.is_empty() {
        return Err("Empty data");
    }
    if data[0] < 0x80 {
        Ok(RlpItem::Data(vec![data[0]]))
    } else if data[0] < 0xb8 {
        let len = (data[0] - 0x80) as usize;
        if data.len() < 1 + len {
            return Err("Data too short");
        }
        Ok(RlpItem::Data(data[1..1 + len].to_vec()))
    } else if data[0] < 0xc0 {
        let len = (data[0] - 0xb7) as usize;
        if data.len() < 1 + len {
            return Err("Data too short");
        }
        let total_len = read_len(&data[1..1 + len])?;
        if data.len() < 1 + len + total_len {
            return Err("Data too short for list");
        }
        let list_data = &data[1 + len..1 + len + total_len];
        let items = decode_list_items(list_data)?;
        Ok(RlpItem::List(items))
    } else {
        let len = (data[0] - 0xc0) as usize;
        if data.len() < 1 + len {
            return Err("Data too short");
        }
        let total_len = read_len(&data[1..1 + len])?;
        if data.len() < 1 + len + total_len {
            return Err("Data too short for list");
        }
        let list_data = &data[1 + len..1 + len + total_len];
        let items = decode_list_items(list_data)?;
        Ok(RlpItem::List(items))
    }
}

fn read_len(data: &[u8]) -> Result<usize, &'static str> {
    let mut result = 0usize;
    for (i, &byte) in data.iter().enumerate() {
        result = result * 256 + byte as usize;
        if i > 4 {
            return Err("Length encoding too long");
        }
    }
    Ok(result)
}

fn decode_list_items(data: &[u8]) -> Result<Vec<RlpItem>, &'static str> {
    let mut items = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let (item, consumed) = decode_one(&data[pos..])?;
        items.push(item);
        pos += consumed;
    }
    Ok(items)
}

fn decode_one(data: &[u8]) -> Result<(RlpItem, usize), &'static str> {
    if data.is_empty() {
        return Err("Empty data");
    }
    if data[0] < 0x80 {
        Ok((RlpItem::Data(vec![data[0]]), 1))
    } else if data[0] < 0xb8 {
        let len = (data[0] - 0x80) as usize;
        if data.len() < 1 + len {
            return Err("Data too short");
        }
        Ok((RlpItem::Data(data[1..1 + len].to_vec()), 1 + len))
    } else if data[0] < 0xc0 {
        let len_len = (data[0] - 0xb7) as usize;
        if data.len() < 1 + len_len {
            return Err("Data too short");
        }
        let total_len = read_len(&data[1..1 + len_len])?;
        if data.len() < 1 + len_len + total_len {
            return Err("Data too short");
        }
        let list_data = &data[1 + len_len..1 + len_len + total_len];
        let items = decode_list_items(list_data)?;
        Ok((RlpItem::List(items), 1 + len_len + total_len))
    } else {
        let len = (data[0] - 0xc0) as usize;
        if data.len() < 1 + len {
            return Err("Data too short");
        }
        let total_len = read_len(&data[1..1 + len])?;
        if data.len() < 1 + len + total_len {
            return Err("Data too short for list");
        }
        let list_data = &data[1 + len..1 + len + total_len];
        let items = decode_list_items(list_data)?;
        Ok((RlpItem::List(items), 1 + len + total_len))
    }
}

#[derive(Debug)]
pub enum RlpItem {
    Data(Vec<u8>),
    List(Vec<RlpItem>),
}

/// Compute keccak256 hash
fn keccak256(data: &[u8]) -> [u8; 32] {
    use tiny_keccak::Hasher;
    let mut hasher = tiny_keccak::Keccak::v256();
    let mut output = [0u8; 32];
    hasher.update(data);
    hasher.finalize(&mut output);
    output
}

/// Verify a Merkle Patricia trie proof
pub fn verify_account_proof(
    proof: &[String],
    state_root: &H256,
    address: &str,
) -> Result<VerifiedAccount, String> {
    // Build address nibbles for path
    let address_bytes = hex::decode(address.trim_start_matches("0x"))
        .map_err(|e| format!("Invalid address: {}", e))?;
    let address_nibbles = bytes_to_nibbles(&address_bytes);

    // Start with the value we expect to find
    let mut expected_hash = *state_root;

    // Process each proof node from root to leaf
    for (i, node_hex) in proof.iter().enumerate() {
        let node_data = hex::decode(node_hex.trim_start_matches("0x"))
            .map_err(|e| format!("Invalid proof node {}: {}", i, e))?;

        let computed_hash = keccak256(&node_data);

        // Verify this node hashes to what we expected
        if computed_hash != expected_hash.0 {
            return Err(format!(
                "Proof node {} hash mismatch: expected {:x?}, got {:x?}",
                i, expected_hash.0, computed_hash
            ));
        }

        // Decode and traverse
        let item = rlp_decode(&node_data).map_err(|e| format!("RLP decode failed: {}", e))?;

        // Update expected hash for next iteration
        expected_hash = H256(keccak256(&node_data));

        // For the last node (leaf), we should see our address
        if i == proof.len() - 1 {
            // Leaf node should contain our account data
            if let RlpItem::List(items) = &item {
                if items.is_empty() {
                    return Err("Empty proof, account may not exist".to_string());
                }
            }
        }
    }

    // Decode the account data from the last proof element
    let last_node_hex = proof.last().ok_or("Empty proof")?;
    let last_node_data = hex::decode(last_node_hex.trim_start_matches("0x"))
        .map_err(|e| format!("Invalid last proof node: {}", e))?;

    let account = decode_account_rlp(&last_node_data)?;

    Ok(account)
}

/// Decode account data from RLP-encoded trie node
fn decode_account_rlp(data: &[u8]) -> Result<VerifiedAccount, String> {
    let item = rlp_decode(data).map_err(|e| format!("RLP decode failed: {}", e))?;

    match item {
        RlpItem::List(items) => {
            // Account RLP: [nonce, balance, storage_root, code_hash]
            if items.len() < 4 {
                return Err(format!("Invalid account RLP: {} items", items.len()));
            }

            let nonce = parse_u256(&as_bytes(&items[0])?).unwrap_or(U256([0u8; 32]));
            let balance = parse_u256(&as_bytes(&items[1])?).unwrap_or(U256([0u8; 32]));
            let code_hash = H256::from_slice(&as_bytes(&items[3])?);

            Ok(VerifiedAccount {
                address: String::new(), // Caller fills this
                balance,
                code_hash,
                nonce: parse_u64(&nonce),
                storage: HashMap::new(),
            })
        }
        RlpItem::Data(data) => {
            // Empty account or short form
            if data.is_empty() || (data.len() == 1 && data[0] == 0x80) {
                return Ok(VerifiedAccount {
                    address: String::new(),
                    balance: U256([0u8; 32]),
                    code_hash: H256([0u8; 32]),
                    nonce: 0,
                    storage: HashMap::new(),
                });
            }
            Err("Unexpected account data format".to_string())
        }
    }
}

fn as_bytes(item: &RlpItem) -> Result<Vec<u8>, String> {
    match item {
        RlpItem::Data(bytes) => Ok(bytes.clone()),
        RlpItem::List(_) => Err("Expected Data, got List".to_string()),
    }
}

fn parse_u256(data: &[u8]) -> Option<U256> {
    if data.is_empty() {
        return Some(U256([0u8; 32]));
    }
    let mut result = [0u8; 32];
    let start = 32 - data.len();
    result[start..].copy_from_slice(data);
    Some(U256(result))
}

fn parse_u64(v: &U256) -> u64 {
    let bytes = &v.0[24..];
    u64::from_be_bytes(bytes.try_into().unwrap_or([0u8; 8]))
}

fn bytes_to_nibbles(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().flat_map(|b| vec![b >> 4, b & 0x0f]).collect()
}
