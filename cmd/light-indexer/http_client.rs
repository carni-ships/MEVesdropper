//! Simple HTTP client wrapper using reqwest blocking
//! The blocking client is created on-demand inside spawn_blocking to avoid
//! runtime conflicts when the tokio runtime shuts down.

use crate::proof::{AccountProofResponse, StorageProofResponse};
use reqwest::blocking::Client;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::time::Duration;

pub struct HttpClient {
    url: String,
}

impl HttpClient {
    pub fn new(url: &str) -> Result<Self, String> {
        Ok(Self {
            url: url.trim_end_matches('/').to_string(),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Execute a POST request and parse the result
    fn do_post<T: Serialize + std::fmt::Debug, R: DeserializeOwned>(
        url: &str,
        method: &str,
        params: T,
    ) -> Result<R, String> {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| format!("Failed to create HTTP client: {}", e))?;

        let request = serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
            "id": 1
        });

        let response = client
            .post(url)
            .json(&request)
            .send()
            .map_err(|e| format!("Request failed: {}", e))?;

        let status = response.status();
        if !status.is_success() {
            return Err(format!("HTTP error: {}", status));
        }

        let result: serde_json::Value = response
            .json()
            .map_err(|e| format!("Failed to parse response: {}", e))?;

        if let Some(error) = result.get("error") {
            return Err(format!("RPC error: {:?}", error));
        }

        result
            .get("result")
            .ok_or_else(|| "No result in response".to_string())
            .and_then(|r| {
                serde_json::from_value(r.clone())
                    .map_err(|e| format!("Failed to deserialize result: {}", e))
            })
    }

    pub fn get_block_number(&self) -> Result<u64, String> {
        #[derive(Deserialize)]
        struct BlockNumberResponse(#[serde(rename = "result")] String);

        let response: BlockNumberResponse = Self::do_post(
            &self.url,
            "eth_blockNumber",
            serde_json::Value::Array(vec![])
        )?;

        let hex = response.0.trim_start_matches("0x");
        u64::from_str_radix(hex, 16).map_err(|e| format!("Failed to parse block number: {}", e))
    }

    pub fn get_logs(
        &self,
        from_block: u64,
        to_block: u64,
        address: &str,
        topics: Vec<String>,
    ) -> Result<Vec<RpcLog>, String> {
        #[derive(Deserialize)]
        struct LogsResponse(Vec<RpcLog>);

        // Some nodes (like Nethermind/Helios) expect eth_getLogs with a filter object
        let params = serde_json::json!({
            "filter": {
                "fromBlock": format!("0x{:x}", from_block),
                "toBlock": format!("0x{:x}", to_block),
                "address": address,
                "topics": topics
            }
        });

        let response: LogsResponse = Self::do_post(&self.url, "eth_getLogs", params)?;
        Ok(response.0)
    }

    /// Generic eth_call to read contract state
    /// # Arguments
    /// * `to` - Contract address (hex string with 0x prefix)
    /// * `data` - ABI-encoded method call (hex string with 0x prefix)
    /// * `block` - Optional block number (default: "latest")
    pub fn eth_call(
        &self,
        to: &str,
        data: &str,
        block: Option<u64>,
    ) -> Result<String, String> {
        #[derive(Deserialize)]
        struct CallResponse(#[serde(rename = "result")] String);

        let block_param = match block {
            Some(n) => serde_json::json!(format!("0x{:x}", n)),
            None => serde_json::json!("latest"),
        };

        let params = serde_json::json!([
            {
                "to": to,
                "data": data
            },
            block_param
        ]);

        let response: CallResponse = Self::do_post(&self.url, "eth_call", params)?;
        Ok(response.0)
    }

    /// eth_call with state overrides (for simulating transactions)
    #[allow(dead_code)]
    pub fn eth_call_with_overrides(
        &self,
        to: &str,
        data: &str,
        state_overrides: serde_json::Value,
    ) -> Result<String, String> {
        #[derive(Deserialize)]
        struct CallResponse(#[serde(rename = "result")] String);

        let params = serde_json::json!([
            {
                "to": to,
                "data": data
            },
            "latest",
            state_overrides
        ]);

        let response: CallResponse = Self::do_post(&self.url, "eth_call", params)?;
        Ok(response.0)
    }

    /// eth_getProof - get Merkle proof for account and storage slots
    /// EIP-1186 - allows trustless state reads via verified proofs
    /// Note: Most RPCs only support "latest" block for proofs
    pub fn get_proof(
        &self,
        address: &str,
        storage_keys: &[String],
    ) -> Result<AccountProofResponse, String> {
        let params = serde_json::json!([
            address,
            storage_keys,
            "latest"
        ]);

        Self::do_post(&self.url, "eth_getProof", params)
    }

    /// Get block header by number
    pub fn get_block_header(&self, block_number: u64) -> Result<BlockHeader, String> {
        #[derive(Deserialize)]
        struct BlockResponse {
            #[serde(rename = "number")]
            number: String,
            #[serde(rename = "stateRoot")]
            state_root: String,
            #[serde(rename = "hash")]
            hash: String,
            #[serde(rename = "timestamp")]
            timestamp: String,
            #[serde(rename = "parentHash")]
            parent_hash: String,
        }

        let params = serde_json::json!([format!("0x{:x}", block_number), false]);

        let response: BlockResponse = Self::do_post(&self.url, "eth_getBlockByNumber", params)?;
        Ok(BlockHeader {
            number: u64::from_str_radix(response.number.trim_start_matches("0x"), 16).unwrap_or(0),
            state_root: response.state_root,
            hash: response.hash,
            timestamp: response.timestamp,
            parent_hash: response.parent_hash,
        })
    }
}

#[derive(Debug)]
pub struct BlockHeader {
    pub number: u64,
    pub state_root: String,
    pub hash: String,
    pub timestamp: String,
    pub parent_hash: String,
}

#[derive(Debug, Deserialize)]
pub struct RpcLog {
    pub address: String,
    #[serde(rename = "transactionHash")]
    pub transaction_hash: String,
    #[serde(rename = "logIndex")]
    pub log_index: String,
    #[serde(rename = "blockNumber")]
    pub block_number: String,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
    pub topics: Vec<String>,
    pub data: serde_json::Value,
}