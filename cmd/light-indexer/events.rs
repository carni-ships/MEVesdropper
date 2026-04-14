//! Generic event types and decoding
//!
//! Handles ABI-encoded event data generically.
//! Uses tiny-keccak for hashing and manual ABI decoding.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A Solidity type
#[derive(Debug, Clone, PartialEq)]
pub enum SolidityType {
    Address,
    Uint(usize),
    Int(usize),
    Bool,
    FixedBytes(usize),
    Bytes,
    String,
    IntArray(Vec<SolidityType>),
    UintArray(Vec<SolidityType>),
}

impl SolidityType {
    fn from_str(s: &str) -> Option<Self> {
        match s {
            "address" => Some(SolidityType::Address),
            "uint256" => Some(SolidityType::Uint(256)),
            "uint128" => Some(SolidityType::Uint(128)),
            "uint64" => Some(SolidityType::Uint(64)),
            "uint32" => Some(SolidityType::Uint(32)),
            "uint8" => Some(SolidityType::Uint(8)),
            "int256" => Some(SolidityType::Int(256)),
            "int128" => Some(SolidityType::Int(128)),
            "bool" => Some(SolidityType::Bool),
            "bytes32" => Some(SolidityType::FixedBytes(32)),
            "bytes" => Some(SolidityType::Bytes),
            "string" => Some(SolidityType::String),
            _ => None,
        }
    }

    /// Convert back to canonical Solidity type string
    fn to_signature_string(&self) -> String {
        match self {
            SolidityType::Address => "address".to_string(),
            SolidityType::Uint(bits) => format!("uint{}", bits),
            SolidityType::Int(bits) => format!("int{}", bits),
            SolidityType::Bool => "bool".to_string(),
            SolidityType::FixedBytes(len) => format!("bytes{}", len),
            SolidityType::Bytes => "bytes".to_string(),
            SolidityType::String => "string".to_string(),
            SolidityType::IntArray(inner) => format!("int256[{}]", inner.len()),
            SolidityType::UintArray(inner) => format!("uint256[{}]", inner.len()),
        }
    }
}

/// Pre-computed event signature
#[derive(Debug, Clone)]
pub struct EventSignature {
    /// topic0 - the event signature hash
    pub topic0: [u8; 32],
    /// Event name
    pub name: String,
    /// Indexed field names and types
    pub indexed_fields: Vec<(String, SolidityType)>,
    /// Data field names and types
    pub data_fields: Vec<(String, SolidityType)>,
}

impl EventSignature {
    /// Create from a signature string like "Transfer(address,address,uint256)"
    /// or "Transfer(address indexed from, address indexed to, uint256 value)"
    pub fn from_signature(sig: &str) -> Result<Self, EventError> {
        // Parse the signature to get indexed/data fields and name
        let (name, indexed_fields, data_fields) = parse_event_signature(sig)?;

        // Compute topic0 from canonical form (without "indexed" keywords)
        // Canonical form: EventName(type1,type2,...)
        let all_types: Vec<String> = indexed_fields.iter()
            .chain(data_fields.iter())
            .map(|(_, t)| t.to_signature_string())
            .collect();
        let canonical_sig = format!("{}({})", name, all_types.join(","));
        let mut topic0 = [0u8; 32];
        keccak256_hash(canonical_sig.as_bytes(), &mut topic0);

        Ok(Self {
            topic0,
            name,
            indexed_fields,
            data_fields,
        })
    }

    /// Create from a pre-computed topic0 and name
    pub fn with_topic0(topic0_hex: &str, name: &str) -> Self {
        let topic0 = hex::decode(topic0_hex.trim_start_matches("0x"))
            .map(|v| {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&v);
                arr
            })
            .unwrap_or([0u8; 32]);

        Self {
            topic0,
            name: name.to_string(),
            indexed_fields: Vec::new(),
            data_fields: Vec::new(),
        }
    }
}

/// keccak256 hash function
fn keccak256_hash(input: &[u8], output: &mut [u8]) {
    use tiny_keccak::Hasher;
    let mut hasher = tiny_keccak::Keccak::v256();
    hasher.update(input);
    hasher.finalize(output);
}

/// Parsed event signature
fn parse_event_signature(sig: &str) -> Result<(String, Vec<(String, SolidityType)>, Vec<(String, SolidityType)>), EventError> {
    // Format: EventName(type1 indexed, type2,...)
    let paren_idx = sig.find('(').ok_or(EventError::InvalidSignature(
        "Missing '(' in event signature".to_string(),
    ))?;

    let name = sig[..paren_idx].trim().to_string();
    let params_str = &sig[paren_idx + 1..sig.len() - 1];

    let params = parse_params(params_str)?;

    let mut indexed_fields = Vec::new();
    let mut data_fields = Vec::new();

    for (type_str, name, indexed) in params {
        let sol_type = SolidityType::from_str(&type_str)
            .ok_or_else(|| EventError::InvalidSignature(format!("Unknown type: {}", type_str)))?;
        if indexed {
            indexed_fields.push((name, sol_type));
        } else {
            data_fields.push((name, sol_type));
        }
    }

    Ok((name, indexed_fields, data_fields))
}

/// Parse parameter list - returns (type, name, indexed)
fn parse_params(s: &str) -> Result<Vec<(String, String, bool)>, EventError> {
    let mut params = Vec::new();
    let mut current = String::new();
    let mut depth = 0;

    for ch in s.chars() {
        match ch {
            '(' => {
                depth += 1;
                current.push(ch);
            }
            ')' => {
                depth -= 1;
                current.push(ch);
            }
            ',' if depth == 0 => {
                let param = parse_param(current.trim())?;
                params.push(param);
                current.clear();
            }
            _ => current.push(ch),
        }
    }

    if !current.trim().is_empty() {
        let param = parse_param(current.trim())?;
        params.push(param);
    }

    Ok(params)
}

/// Parse a single parameter: "type name" or "type indexed name" or just "type"
fn parse_param(s: &str) -> Result<(String, String, bool), EventError> {
    let parts: Vec<&str> = s.split_whitespace().collect();

    if parts.len() == 1 {
        // Just "type" - anonymous parameter with no name
        Ok((parts[0].to_string(), format!("param_{}", parts[0]), false))
    } else if parts.len() == 2 {
        // "type name"
        Ok((parts[0].to_string(), parts[1].to_string(), false))
    } else if parts.len() == 3 && parts[1] == "indexed" {
        // "type indexed name"
        Ok((parts[0].to_string(), parts[2].to_string(), true))
    } else if parts.len() == 3 {
        // Could be array type: "type[3] name"
        Ok((format!("{} {}", parts[0], parts[1]), parts[2].to_string(), false))
    } else {
        Err(EventError::InvalidSignature(format!("Invalid param: {}", s)))
    }
}

/// A decoded event with all fields
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecodedEvent {
    /// Contract address
    pub contract_address: String,
    /// Event name
    pub event_name: String,
    /// Block number
    pub block_number: u64,
    /// Transaction hash
    pub tx_hash: String,
    /// Log index
    pub log_index: u64,
    /// Decoded fields (name -> value as string)
    pub fields: HashMap<String, String>,
}

impl DecodedEvent {
    /// Get a field value as address (for indexed address fields)
    pub fn address(&self, name: &str) -> Option<String> {
        self.fields.get(name).cloned()
    }

    /// Get a field value as uint
    pub fn uint(&self, name: &str) -> Option<u64> {
        self.fields.get(name).and_then(|v| {
            let v = v.trim_start_matches("0x");
            u64::from_str_radix(v, 16).ok()
        })
    }
}

/// Decode a raw log into a DecodedEvent
pub fn decode_log(
    address: &str,
    topics: &[String],
    data: &serde_json::Value,
    event_def: &EventSignature,
) -> Result<DecodedEvent, EventError> {
    let mut fields = HashMap::new();

    // Decode indexed fields from topics
    for (i, (name, _)) in event_def.indexed_fields.iter().enumerate() {
        let topic_idx = i + 1; // Skip signature at index 0
        if topic_idx < topics.len() {
            let topic = &topics[topic_idx];
            // Addresses in topics are padded to 32 bytes
            let value = if topic.len() >= 42 {
                // Trim padding: remove first 12 bytes (24 hex chars) for address
                format!("0x{}", &topic[24..])
            } else {
                topic.clone()
            };
            fields.insert(name.clone(), value);
        }
    }

    // Decode data fields
    if let Some(data_str) = data.as_str() {
        let data_bytes = hex::decode(data_str.trim_start_matches("0x"))
            .map_err(|e| EventError::DecodeError(e.to_string()))?;

        // Simple ABI decoding for data fields
        let mut offset = 0;
        for (name, kind) in &event_def.data_fields {
            if let Some((value, new_offset)) = decode_abi_value(&data_bytes, offset, kind) {
                fields.insert(name.clone(), value);
                offset = new_offset;
            }
        }
    }

    Ok(DecodedEvent {
        contract_address: address.to_string(),
        event_name: event_def.name.clone(),
        block_number: 0,
        tx_hash: String::new(),
        log_index: 0,
        fields,
    })
}

/// Decode a single ABI value from data bytes
fn decode_abi_value(
    data: &[u8],
    offset: usize,
    kind: &SolidityType,
) -> Option<(String, usize)> {
    match kind {
        SolidityType::Address => {
            if data.len() >= offset + 32 {
                let addr_bytes = &data[offset..offset + 32];
                let addr = format!(
                    "0x{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                    addr_bytes[12], addr_bytes[13], addr_bytes[14], addr_bytes[15],
                    addr_bytes[16], addr_bytes[17], addr_bytes[18], addr_bytes[19],
                    addr_bytes[20], addr_bytes[21], addr_bytes[22], addr_bytes[23],
                    addr_bytes[24], addr_bytes[25], addr_bytes[26], addr_bytes[27],
                    addr_bytes[28], addr_bytes[29], addr_bytes[30], addr_bytes[31]
                );
                Some((addr, offset + 32))
            } else {
                None
            }
        }
        SolidityType::Uint(_) => {
            if data.len() >= offset + 32 {
                let int_bytes = &data[offset..offset + 32];
                let mut value = [0u8; 32];
                value.copy_from_slice(int_bytes);
                let big_int = ethereum_types::U256::from_big_endian(&value);
                Some((format!("0x{:x}", big_int), offset + 32))
            } else {
                None
            }
        }
        SolidityType::Bool => {
            if data.len() >= offset + 32 {
                let value = data[offset + 31] != 0;
                Some((if value { "true".to_string() } else { "false".to_string() }, offset + 32))
            } else {
                None
            }
        }
        _ => None, // TODO: implement other types
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EventError {
    #[error("Invalid signature: {0}")]
    InvalidSignature(String),

    #[error("Decode error: {0}")]
    DecodeError(String),
}
