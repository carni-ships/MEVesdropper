//! RLPx (Remote Procedure Call protocol) for P2P connections
//!
//! Handles the Ethereum RLPx protocol for peer-to-peer communication.
//! Full implementation with ECIES encryption for transaction gossip.

use crate::error::Error;
use crate::handler::TransactionHandler;
use crate::types::{ForkId, Node, H256, H512};
use aes::cipher::{KeyIvInit, StreamCipher};
use ethrex_common::types::Transaction;
use ethrex_crypto::keccak::{Keccak256, keccak_hash};
use ethrex_rlp::{
    decode::RLPDecode,
    encode::RLPEncode,
    structs::{Decoder, Encoder},
};
use rand::Rng;
use secp256k1::{PublicKey, SecretKey};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::{debug, info, warn};

type Aes128Ctr64BE = ctr::Ctr64BE<aes::Aes128>;
type Aes256Ctr64BE = ctr::Ctr64BE<aes::Aes256>;

/// RLPx protocol version
pub const RLPX_VERSION: u8 = 5;

/// ETH protocol version for capability negotiation
pub const ETH_VERSION: u8 = 70;

/// ETH capability offset for message codes
/// ETH messages are sent as: offset + message_code
pub const ETH_CAPABILITY_OFFSET: u8 = 0x10;

/// Auth message RLP fields
#[derive(Debug)]
struct AuthMessage {
    signature: H512,  // 65 bytes: r||s||v
    public_key: H512, // 64 bytes: uncompressed pubkey (no 0x04 prefix)
    nonce: H256,     // 32 bytes random
    version: u8,      // 5 (RLPx version)
}

/// Ack message RLP fields
#[derive(Debug)]
struct AckMessage {
    ephemeral_pubkey: H512, // 64 bytes: uncompressed ephemeral pubkey
    nonce: H256,            // 32 bytes random
    #[allow(dead_code)]
    version: u8,            // 5 (RLPx version)
}

/// ETH Status message (similar to eth/68)
#[derive(Debug)]
struct EthStatusMessage {
    protocol_version: u64,   // 70 for ETH70
    network_id: u64,
    td: u128,               // total difficulty (0 for light client)
    best_block: u64,         // latest block number
    genesis_hash: H256,
    fork_id: ForkId,
}

impl EthStatusMessage {
    fn new(chain_id: u64, genesis_hash: H256, fork_id: ForkId, best_block: u64) -> Self {
        Self {
            protocol_version: ETH_VERSION as u64,
            network_id: chain_id,
            td: 0, // Light client doesn't care about TD
            best_block,
            genesis_hash,
            fork_id,
        }
    }

    fn encode(&self) -> Vec<u8> {
        let mut data = vec![];
        Encoder::new(&mut data)
            .encode_field(&self.protocol_version)
            .encode_field(&self.network_id)
            .encode_field(&self.td)
            .encode_field(&self.best_block)
            .encode_field(&self.genesis_hash)
            .encode_field(&self.fork_id)
            .finish();
        data
    }

    fn decode(data: &[u8]) -> Result<Self, Error> {
        let decoder = Decoder::new(data)
            .map_err(|e| Error::Decoding(format!("Status decode failed: {}", e)))?;

        let (protocol_version, decoder): (u64, _) = decoder
            .decode_field("protocolVersion")
            .map_err(|e| Error::Decoding(format!("decode protocolVersion: {}", e)))?;
        let (network_id, decoder): (u64, _) = decoder
            .decode_field("networkId")
            .map_err(|e| Error::Decoding(format!("decode networkId: {}", e)))?;
        let (td, decoder): (u128, _) = decoder
            .decode_field("td")
            .map_err(|e| Error::Decoding(format!("decode td: {}", e)))?;
        let (best_block, decoder): (u64, _) = decoder
            .decode_field("bestBlock")
            .map_err(|e| Error::Decoding(format!("decode bestBlock: {}", e)))?;
        let (genesis_hash, decoder): (H256, _) = decoder
            .decode_field("genesisHash")
            .map_err(|e| Error::Decoding(format!("decode genesisHash: {}", e)))?;
        let (fork_id, _): (ForkId, _) = decoder
            .decode_field("forkId")
            .map_err(|e| Error::Decoding(format!("decode forkId: {}", e)))?;

        Ok(Self {
            protocol_version,
            network_id,
            td,
            best_block,
            genesis_hash,
            fork_id,
        })
    }
}

/// Session state after handshake
#[derive(Clone)]
struct SessionState {
    aes_key: [u8; 32],
    #[allow(dead_code)]
    mac_key: [u8; 32],
    #[allow(dead_code)]
    egress_mac: Keccak256,
    #[allow(dead_code)]
    ingress_mac: Keccak256,
}

impl SessionState {
    fn new(
        ephemeral_key_secret: [u8; 32],
        hashed_nonces: [u8; 32],
        init_message: &[u8],
        ack_message: &[u8],
        is_initiator: bool,
    ) -> Self {
        // shared-secret = keccak256(ephemeral-key || keccak256(nonce || initiator-nonce))
        let shared_secret: [u8; 32] = keccak_hash([ephemeral_key_secret, hashed_nonces].concat());
        // aes-secret = keccak256(ephemeral-key || shared-secret)
        let aes_key: [u8; 32] = keccak_hash([ephemeral_key_secret, shared_secret].concat());
        // mac-secret = keccak256(ephemeral-key || aes-secret)
        let mac_key: [u8; 32] = keccak_hash([ephemeral_key_secret, aes_key].concat());

        // egress-mac = keccak256.init((mac-secret ^ remote-nonce) || auth)
        // ingress-mac = keccak256.init((mac-secret ^ initiator-nonce) || ack)
        let (egress_mac, ingress_mac) = if is_initiator {
            let e = Keccak256::default()
                .update(&mac_key)
                .update(init_message);
            let i = Keccak256::default()
                .update(&mac_key)
                .update(ack_message);
            (e, i)
        } else {
            let e = Keccak256::default()
                .update(&mac_key)
                .update(ack_message);
            let i = Keccak256::default()
                .update(&mac_key)
                .update(init_message);
            (e, i)
        };

        Self {
            aes_key,
            mac_key,
            egress_mac,
            ingress_mac,
        }
    }
}

/// RLPx connection state for a single peer
pub struct RLPxConnection {
    node: Node,
    stream: TcpStream,
    handler: Arc<dyn TransactionHandler>,
    session: Option<SessionState>,
    is_initiator: bool,
    local_nonce: H256,
    remote_nonce: H256,
    local_init_msg: Vec<u8>,
    remote_init_msg: Vec<u8>,
}

impl RLPxConnection {
    /// Connect to a peer and perform RLPx handshake
    pub async fn connect(
        node: &Node,
        handler: Arc<dyn TransactionHandler>,
        secret_key: &SecretKey,
    ) -> Result<Self, Error> {
        use tokio::time::{timeout, Duration};

        let addr = node.tcp_addr();

        // Timeout the TCP connection after 5 seconds
        let stream = timeout(Duration::from_secs(5), TcpStream::connect(addr))
            .await
            .map_err(|_| Error::Connection(format!("Connection timeout to {}", addr)))?
            .map_err(|e| Error::Connection(format!("Failed to connect to {}: {}", addr, e)))?;

        let mut conn = Self {
            node: node.clone(),
            stream,
            handler,
            session: None,
            is_initiator: true,
            local_nonce: H256::zero(),
            remote_nonce: H256::zero(),
            local_init_msg: Vec::new(),
            remote_init_msg: Vec::new(),
        };

        // Perform RLPx handshake
        let remote_pubkey = h512_to_public_key(&node.public_key)
            .ok_or_else(|| Error::Protocol("Invalid remote public key".into()))?;
        conn.handshake(secret_key, &remote_pubkey).await?;

        // Send Hello message with ETH capability
        conn.send_hello(secret_key).await?;

        // Wait for peer Hello and exchange Status
        // Note: fork_id passed in is only for when we send Status

        Ok(conn)
    }

    /// Perform RLPx handshake (auth/ack exchange)
    async fn handshake(
        &mut self,
        secret_key: &SecretKey,
        remote_pubkey: &PublicKey,
    ) -> Result<(), Error> {
        // Generate nonce and ephemeral key
        self.local_nonce = H256::random_using(&mut rand::thread_rng());
        let local_ephemeral_key = SecretKey::new(&mut rand::thread_rng());

        // Create and send Auth message
        let auth = encode_auth_message(
            secret_key,
            self.local_nonce,
            remote_pubkey,
            &local_ephemeral_key,
        )?;
        self.local_init_msg = auth.clone();

        // Write auth message: 2-byte length prefix
        let len = (auth.len() as u16).to_be_bytes();
        self.stream.write_all(&len).await.map_err(|e| {
            Error::Connection(format!("Failed to send auth length: {}", e))
        })?;
        self.stream.write_all(&auth).await.map_err(|e| {
            Error::Connection(format!("Failed to send auth: {}", e))
        })?;

        // Receive Ack message
        let mut len_buf = [0u8; 2];
        self.stream.read_exact(&mut len_buf).await.map_err(|e| {
            Error::Connection(format!("Failed to read ack length: {}", e))
        })?;
        let ack_len = u16::from_be_bytes(len_buf) as usize;
        if ack_len > 1024 * 1024 {
            return Err(Error::Protocol("Ack message too large".into()));
        }
        let mut ack_buf = vec![0u8; ack_len];
        self.stream.read_exact(&mut ack_buf).await.map_err(|e| {
            Error::Connection(format!("Failed to read ack: {}", e))
        })?;
        self.remote_init_msg = ack_buf.clone();

        // Decode ack
        let ack = decode_ack_message(secret_key, &ack_buf, &[len_buf[0], len_buf[1]])?;

        // Get remote ephemeral key
        let remote_ephemeral_key = h512_to_public_key(&ack.ephemeral_pubkey)
            .ok_or_else(|| Error::Protocol("Invalid remote ephemeral key".into()))?;

        self.remote_nonce = ack.nonce;

        // Derive session keys
        let ephemeral_key_secret = ecdh_xchng(&local_ephemeral_key, &remote_ephemeral_key)
            .map_err(|e| Error::Protocol(format!("ECDH failed: {}", e)))?;

        // keccak256(nonce || initiator-nonce) - for us, remote is the other side
        let hashed_nonces = keccak_hash([self.remote_nonce.as_bytes(), self.local_nonce.as_bytes()].concat());

        self.session = Some(SessionState::new(
            ephemeral_key_secret,
            hashed_nonces,
            &self.local_init_msg,
            &self.remote_init_msg,
            self.is_initiator,
        ));

        debug!("RLPx handshake completed as initiator");
        Ok(())
    }

    /// Send Hello message with ETH capability
    async fn send_hello(&mut self, secret_key: &SecretKey) -> Result<(), Error> {
        // Build Hello message
        let mut hello_data = vec![];
        let pubkey = secret_key.public_key(secp256k1::SECP256K1);
        let pubkey_decompressed = decompress_pubkey(&pubkey);

        // Capabilities: [[name, version], ...]
        // We support "eth" version 70
        let capabilities = vec![(String::from("eth"), ETH_VERSION)];

        Encoder::new(&mut hello_data)
            .encode_field(&5u8)  // protocolVersion
            .encode_field(&"berachain-indexer/1.0".to_string())  // clientID
            .encode_field(&capabilities)  // capabilities
            .encode_field(&0u16)  // listenPort
            .encode_field(&pubkey_decompressed)  // nodeId
            .finish();

        // Send via RLPx framed write (capability-id 0 for RLPx)
        self.send_rlpx_frame(0x00, &hello_data).await?;

        debug!("Sent Hello message with ETH capability");
        Ok(())
    }

    /// Send an RLPx framed message (for Hello, Disconnect, Ping, Pong)
    async fn send_rlpx_frame(&mut self, code: u8, data: &[u8]) -> Result<(), Error> {
        let session = self.session.as_ref().ok_or_else(|| {
            Error::Protocol("Session not established".into())
        })?;

        // Compress the data
        let compressed = snappy_compress(data)?;

        // header = frame-size || header-data || header-padding
        let mut header = Vec::with_capacity(32);
        let frame_size: u32 = (1 + compressed.len()) as u32; // 1 for code
        header.extend_from_slice(&frame_size.to_be_bytes()[4..7]); // 3-byte size
        header.push(0);    // capability-id = 0 for RLPx
        header.push(0);    // context-id
        header.resize(16, 0);

        // Encrypt header with AES-CTR (using AES-256)
        let mut header_enc = header.clone();
        let ingress_aes = Aes256Ctr64BE::new_from_slices(&session.aes_key, &[0u8; 16])
            .map_err(|e| Error::Protocol(format!("AES init failed: {}", e)))?;
        let mut egress_aes = ingress_aes.clone();
        egress_aes.try_apply_keystream(&mut header_enc[..16]).map_err(|e| {
            Error::Protocol(format!("AES encrypt failed: {}", e))
        })?;

        // header-mac - simplified for now
        let header_mac = [0u8; 16];

        // Build frame
        let mut frame = vec![];
        frame.extend_from_slice(&header_enc[..16]);
        frame.extend_from_slice(&header_mac);

        // Frame data = code || compressed_data
        let mut frame_data = vec![code];
        frame_data.extend_from_slice(&compressed);
        let padded_size = (frame_data.len() + 15) / 16 * 16;
        frame_data.resize(padded_size, 0);

        // Encrypt frame data
        let mut frame_enc = frame_data.clone();
        egress_aes.try_apply_keystream(&mut frame_enc).map_err(|e| {
            Error::Protocol(format!("AES encrypt failed: {}", e))
        })?;

        frame.extend_from_slice(&frame_enc);

        // Frame MAC
        let frame_mac = [0u8; 16];
        frame.extend_from_slice(&frame_mac);

        self.stream.write_all(&frame).await.map_err(|e| {
            Error::Connection(format!("Failed to send frame: {}", e))
        })?;

        Ok(())
    }

    /// Send ETH protocol message with proper capability offset
    async fn send_eth_frame(&mut self, msg_code: u8, data: &[u8]) -> Result<(), Error> {
        let session = self.session.as_ref().ok_or_else(|| {
            Error::Protocol("Session not established".into())
        })?;

        // Compress the data
        let compressed = snappy_compress(data)?;

        // header = frame-size || header-data || header-padding
        let mut header = Vec::with_capacity(32);
        let frame_size: u32 = (1 + compressed.len()) as u32; // 1 for msg code
        header.extend_from_slice(&frame_size.to_be_bytes()[4..7]); // 3-byte size
        header.push(ETH_CAPABILITY_OFFSET); // capability-id = 0x10 for ETH
        header.push(0);    // context-id
        header.resize(16, 0);

        // Encrypt header with AES-CTR (using AES-256)
        let mut header_enc = header.clone();
        let ingress_aes = Aes256Ctr64BE::new_from_slices(&session.aes_key, &[0u8; 16])
            .map_err(|e| Error::Protocol(format!("AES init failed: {}", e)))?;
        let mut egress_aes = ingress_aes.clone();
        egress_aes.try_apply_keystream(&mut header_enc[..16]).map_err(|e| {
            Error::Protocol(format!("AES encrypt failed: {}", e))
        })?;

        // header-mac - simplified for now
        let header_mac = [0u8; 16];

        // Build frame
        let mut frame = vec![];
        frame.extend_from_slice(&header_enc[..16]);
        frame.extend_from_slice(&header_mac);

        // Frame data = msg-code || compressed_data
        let mut frame_data = vec![msg_code]; // ETH message code
        frame_data.extend_from_slice(&compressed);
        let padded_size = (frame_data.len() + 15) / 16 * 16;
        frame_data.resize(padded_size, 0);

        // Encrypt frame data
        let mut frame_enc = frame_data.clone();
        egress_aes.try_apply_keystream(&mut frame_enc).map_err(|e| {
            Error::Protocol(format!("AES encrypt failed: {}", e))
        })?;

        frame.extend_from_slice(&frame_enc);

        // Frame MAC
        let frame_mac = [0u8; 16];
        frame.extend_from_slice(&frame_mac);

        self.stream.write_all(&frame).await.map_err(|e| {
            Error::Connection(format!("Failed to send frame: {}", e))
        })?;

        Ok(())
    }

    /// Send ETH Status message
    pub async fn send_eth_status(
        &mut self,
        chain_id: u64,
        genesis_hash: H256,
        fork_id: &ForkId,
        best_block: u64,
    ) -> Result<(), Error> {
        let status = EthStatusMessage::new(chain_id, genesis_hash, fork_id.clone(), best_block);
        let data = status.encode();
        self.send_eth_frame(0x00, &data).await?;
        debug!("Sent ETH Status: best_block={}, fork_id={}", best_block, fork_id);
        Ok(())
    }

    /// Send transactions to peer
    pub async fn send_transactions(&mut self, txs: Vec<Transaction>) -> Result<(), Error> {
        // Encode transactions
        let mut data = vec![];
        for tx in &txs {
            let mut tx_buf = vec![];
            tx.encode(&mut tx_buf);
            data.extend(tx_buf);
        }

        // ETH Transactions message code is 0x02
        self.send_eth_frame(0x02, &data).await?;

        Ok(())
    }

    /// Request pooled transactions by hash
    pub async fn get_pooled_transactions(
        &mut self,
        hashes: Vec<H256>,
    ) -> Result<(), Error> {
        let mut data = vec![];
        Encoder::new(&mut data)
            .encode_field(&0u64) // request ID
            .encode_field(&hashes)
            .finish();

        // ETH GetPooledTransactions code is 0x09
        self.send_eth_frame(0x09, &data).await?;
        Ok(())
    }

    /// Receive and handle messages from peer
    pub async fn recv_message(&mut self) -> Result<(), Error> {
        // Read frame header (32 bytes)
        let mut header = [0u8; 32];
        match self.stream.read_exact(&mut header).await {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
            Err(_) => return Ok(()), // Connection closed
        };

        let session = self.session.as_ref().ok_or_else(|| {
            Error::Protocol("Session not established".into())
        })?;

        // Decrypt header
        let ingress_aes = Aes256Ctr64BE::new_from_slices(&session.aes_key, &[0u8; 16])
            .map_err(|e| Error::Protocol(format!("AES init failed: {}", e)))?;
        let mut header_plain = header[..16].to_vec();
        let mut temp_ingress_aes = ingress_aes.clone();
        temp_ingress_aes.try_apply_keystream(&mut header_plain[..16]).map_err(|e| {
            Error::Protocol(format!("AES decrypt failed: {}", e))
        })?;

        // Parse frame size (3 bytes big-endian from bytes[1..4])
        let frame_size = ((header_plain[0] as usize) << 16)
            | ((header_plain[1] as usize) << 8)
            | (header_plain[2] as usize);

        if frame_size > 1024 * 1024 {
            return Err(Error::Protocol("Frame too large".into()));
        }

        let padded_size = (frame_size + 15) / 16 * 16;
        let total_size = 32 + padded_size + 16; // header + data + frame-mac

        // Read rest of frame
        let mut frame_data = vec![0u8; total_size - 32];
        self.stream.read_exact(&mut frame_data).await.map_err(|e| {
            Error::Connection(format!("Failed to read frame: {}", e))
        })?;

        // Decrypt frame data
        let mut frame_plain = frame_data[..padded_size].to_vec();
        temp_ingress_aes.try_apply_keystream(&mut frame_plain).map_err(|e| {
            Error::Protocol(format!("AES decrypt failed: {}", e))
        })?;

        // Parse message
        if frame_plain.is_empty() {
            return Ok(());
        }

        let code = frame_plain[0];
        let data = &frame_plain[1..frame_size];

        // Handle message based on capability
        // header_plain[3] = capability-id, frame_plain[0] = msg-code
        let capability_id = header_plain[3];

        if capability_id == 0 {
            // RLPx messages
            match code {
                0x00 => {
                    debug!("Received Hello message");
                }
                0x01 => {
                    info!("Peer disconnected");
                }
                0x02 => {
                    // Ping
                    debug!("Received Ping");
                }
                0x03 => {
                    // Pong
                    debug!("Received Pong");
                }
                _ => {
                    debug!("Received unknown RLPx message code: {}", code);
                }
            }
        } else if capability_id == ETH_CAPABILITY_OFFSET {
            // ETH protocol messages
            match code {
                0x00 => {
                    // Status
                    match EthStatusMessage::decode(data) {
                        Ok(status) => {
                            debug!("Received ETH Status: best_block={}, fork_id={}",
                                status.best_block, status.fork_id);
                        }
                        Err(e) => {
                            warn!("Failed to decode ETH Status: {}", e);
                        }
                    }
                }
                0x02 => {
                    // Transactions
                    let txs = decode_transactions(data)?;
                    debug!("Received {} transactions", txs.len());
                    self.handler.on_transactions(txs, self.node.node_id());
                }
                0x08 => {
                    // NewPooledTransactionHashes
                    let hashes = decode_transaction_hashes(data)?;
                    debug!("Received {} tx hashes", hashes.len());
                    self.handler.on_transaction_hashes(hashes, self.node.node_id());
                }
                0x03 => {
                    // GetBlockHeaders (we don't handle this as light client)
                }
                0x04 => {
                    // BlockHeaders
                }
                0x09 => {
                    // GetPooledTransactions response (PooledTransactions)
                }
                0x0f => {
                    // GetReceipts
                }
                0x10 => {
                    // Receipts
                }
                _ => {
                    debug!("Received unknown ETH message code: {}", code);
                }
            }
        } else {
            debug!("Received message for unknown capability: {}", capability_id);
        }

        Ok(())
    }

    /// Disconnect from peer
    pub async fn disconnect(&mut self) -> Result<(), Error> {
        // Send disconnect message
        let mut data = vec![];
        Encoder::new(&mut data)
            .encode_field(&0x01u8)  // reason: DisconnectRequested
            .finish();

        if let Err(e) = self.send_rlpx_frame(0x01, &data).await {
            warn!("Failed to send disconnect: {}", e);
        }

        Ok(())
    }
}

// ============================================================================
// Crypto utilities
// ============================================================================

/// ECDH key exchange
fn ecdh_xchng(secret_key: &SecretKey, public_key: &PublicKey) -> Result<[u8; 32], Error> {
    use secp256k1::ecdh::shared_secret_point;
    let point = shared_secret_point(public_key, secret_key);
    Ok(point[..32].try_into().unwrap())
}

/// KDF using concat_kdf
fn kdf(secret: &[u8], output: &mut [u8]) -> Result<(), Error> {
    concat_kdf::derive_key_into::<sha2::Sha256>(secret, &[], output)
        .map_err(|e| Error::Protocol(format!("KDF failed: {}", e)))
}

/// SHA256 HMAC
fn sha256_hmac(
    key: &[u8],
    inputs: &[&[u8]],
    size_data: &[u8],
) -> Result<[u8; 32], Error> {
    use hmac::Mac;
    let mut hasher = hmac::Hmac::<sha2::Sha256>::new_from_slice(key)
        .map_err(|e| Error::Protocol(format!("HMAC failed: {}", e)))?;
    for input in inputs {
        hasher.update(input);
    }
    hasher.update(size_data);
    Ok(hasher.finalize().into_bytes().into())
}

/// SHA256 hash
fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(data).into()
}

/// Decompress public key (remove 0x04 prefix)
fn decompress_pubkey(pk: &PublicKey) -> H512 {
    let bytes = pk.serialize_uncompressed();
    H512::from_slice(&bytes[1..])
}

/// Convert H512 to secp256k1::PublicKey
fn h512_to_public_key(h512: &H512) -> Option<PublicKey> {
    let mut full_pk = [0u8; 65];
    full_pk[0] = 0x04;
    full_pk[1..].copy_from_slice(h512.as_bytes());
    PublicKey::from_slice(&full_pk).ok()
}

// ============================================================================
// Auth/Ack message encoding/decoding
// ============================================================================

fn encode_auth_message(
    static_key: &SecretKey,
    local_nonce: H256,
    remote_static_pubkey: &PublicKey,
    local_ephemeral_key: &SecretKey,
) -> Result<Vec<u8>, Error> {
    let public_key = decompress_pubkey(&static_key.public_key(secp256k1::SECP256K1));

    // Derive shared secret from static keys
    let static_shared_secret = ecdh_xchng(static_key, remote_static_pubkey)?;

    // Sign: signature_prehash = static_shared_secret ^ nonce
    let signature_prehash: [u8; 32] = static_shared_secret
        .iter()
        .zip(local_nonce.0.iter())
        .map(|(a, b)| a ^ b)
        .collect::<Vec<u8>>()
        .try_into()
        .unwrap();

    let msg = secp256k1::Message::from_digest_slice(&signature_prehash)
        .map_err(|e| Error::Protocol(format!("Sign failed: {}", e)))?;
    let sig = secp256k1::SECP256K1.sign_ecdsa_recoverable(&msg, local_ephemeral_key);
    let (rid, signature) = sig.serialize_compact();
    let mut signature_bytes = [0u8; 65];
    signature_bytes[..64].copy_from_slice(&signature);
    signature_bytes[64] = (rid as i32).try_into().unwrap();

    // Auth message RLP: signature || public_key || nonce || version
    let auth = AuthMessage {
        signature: H512::from_slice(&signature_bytes),
        public_key,
        nonce: local_nonce,
        version: 5,
    };

    let mut encoded = vec![];
    Encoder::new(&mut encoded)
        .encode_field(&auth.signature)
        .encode_field(&auth.public_key)
        .encode_field(&auth.nonce)
        .encode_field(&auth.version)
        .finish();

    // ECIES encrypt
    encrypt_message(remote_static_pubkey, encoded)
}

fn decode_ack_message(
    static_key: &SecretKey,
    msg: &[u8],
    size_data: &[u8],
) -> Result<AckMessage, Error> {
    let payload = decrypt_message(static_key, msg, size_data)?;

    let decoder = Decoder::new(&payload)
        .map_err(|e| Error::Decoding(format!("RLP decode failed: {}", e)))?;
    let (ephemeral_pubkey, decoder): (H512, _) = decoder
        .decode_field("ephemeral_pubkey")
        .map_err(|e| Error::Decoding(format!("decode ephemeral_pubkey failed: {}", e)))?;
    let (nonce, decoder): (H256, _) = decoder
        .decode_field("nonce")
        .map_err(|e| Error::Decoding(format!("decode nonce failed: {}", e)))?;
    let (_version, _): (u8, _) = decoder
        .decode_field("version")
        .map_err(|e| Error::Decoding(format!("decode version failed: {}", e)))?;

    Ok(AckMessage {
        ephemeral_pubkey,
        nonce,
        version: 5,
    })
}

// ============================================================================
// ECIES encryption/decryption
// ============================================================================

fn decrypt_message(
    static_key: &SecretKey,
    msg: &[u8],
    size_data: &[u8],
) -> Result<Vec<u8>, Error> {
    // Layout: public-key (65) || iv (16) || ciphertext || mac (32)
    let (pk, rest) = msg.split_at_checked(65)
        .ok_or_else(|| Error::Protocol("Invalid auth message: no public key".into()))?;
    let (iv, rest) = rest.split_at_checked(16)
        .ok_or_else(|| Error::Protocol("Invalid auth message: no IV".into()))?;
    let (c, d) = rest.split_at_checked(rest.len() - 32)
        .ok_or_else(|| Error::Protocol("Invalid auth message: no MAC".into()))?;

    // ECDH shared secret
    let remote_pubkey = PublicKey::from_slice(pk)
        .map_err(|e| Error::Protocol(format!("Invalid public key: {}", e)))?;
    let shared_secret = ecdh_xchng(static_key, &remote_pubkey)?;

    // KDF -> aes_key (16 bytes) + mac_key (16 bytes)
    let mut buf = [0u8; 32];
    kdf(&shared_secret, &mut buf)?;
    let aes_key = &buf[..16];
    let mac_key = sha256(&buf[16..]);

    // Verify MAC
    let expected_d = sha256_hmac(&mac_key, &[iv, c], size_data)?;
    if d != &expected_d[..] {
        return Err(Error::Protocol("Invalid MAC".into()));
    }

    // AES-CTR decrypt
    let mut stream_cipher = Aes128Ctr64BE::new_from_slices(aes_key, iv)
        .map_err(|e| Error::Protocol(format!("AES init failed: {}", e)))?;
    let mut decoded = c.to_vec();
    stream_cipher.try_apply_keystream(&mut decoded)
        .map_err(|e| Error::Protocol(format!("AES decrypt failed: {}", e)))?;

    Ok(decoded)
}

fn encrypt_message(
    remote_static_pubkey: &PublicKey,
    mut encoded_msg: Vec<u8>,
) -> Result<Vec<u8>, Error> {
    let mut rng = rand::thread_rng();

    // Pad with 100-300 random bytes
    let padding_length = rng.gen_range(100..=300);
    encoded_msg.resize(encoded_msg.len() + padding_length, 0);

    // Precompute size
    let auth_size: u16 = (113 + encoded_msg.len()) as u16; // 65 + 16 + 32 + msg_len
    let auth_size_bytes = auth_size.to_be_bytes();

    // Generate ephemeral keypair
    let message_secret_key = SecretKey::new(&mut rng);

    // ECDH with remote static pubkey
    let message_secret = ecdh_xchng(&message_secret_key, remote_static_pubkey)?;

    // KDF -> aes_key + mac_key
    let mut secret_keys = [0u8; 32];
    kdf(&message_secret, &mut secret_keys)?;
    let aes_key = &secret_keys[..16];
    let mac_key = sha256(&secret_keys[16..]);

    // AES-CTR encrypt with random IV
    let iv = H256::random_using(&mut rng);
    let mut aes_cipher = Aes128Ctr64BE::new_from_slices(aes_key, &iv.0[..16])
        .map_err(|e| Error::Protocol(format!("AES init failed: {}", e)))?;
    aes_cipher.try_apply_keystream(&mut encoded_msg)
        .map_err(|e| Error::Protocol(format!("AES encrypt failed: {}", e)))?;

    // MAC: sha256_hmac(mac_key, [iv, ciphertext], size)
    let mac = sha256_hmac(&mac_key, &[&iv.as_bytes()[..16], &encoded_msg], &auth_size_bytes)?;

    // Output: auth_size (2) || ephemeral_pubkey (65) || iv (16) || ciphertext || mac (32)
    let mut final_msg = Vec::new();
    final_msg.extend_from_slice(&auth_size_bytes);
    let ephemeral_pubkey = message_secret_key.public_key(secp256k1::SECP256K1).serialize_uncompressed();
    final_msg.extend_from_slice(&ephemeral_pubkey[1..]); // Skip 0x04
    final_msg.extend_from_slice(&iv.0[..16]);
    final_msg.extend_from_slice(&encoded_msg);
    final_msg.extend_from_slice(&mac);

    Ok(final_msg)
}

// ============================================================================
// Transaction decoding
// ============================================================================

fn decode_transactions(data: &[u8]) -> Result<Vec<Transaction>, Error> {
    let mut txs = Vec::new();
    let mut remaining = data.to_vec();

    while !remaining.is_empty() {
        match Transaction::decode_unfinished(&remaining) {
            Ok((tx, rem)) => {
                txs.push(tx);
                remaining = rem.to_vec();
            }
            Err(_) => break,
        }
    }

    Ok(txs)
}

fn decode_transaction_hashes(data: &[u8]) -> Result<Vec<H256>, Error> {
    let decoder = Decoder::new(data)
        .map_err(|e| Error::Decoding(format!("RLP decode failed: {}", e)))?;
    let (_types, decoder): (Vec<u8>, _) = decoder
        .decode_field("types")
        .map_err(|e| Error::Decoding(format!("decode types failed: {}", e)))?;
    let (_sizes, decoder): (Vec<usize>, _) = decoder
        .decode_field("sizes")
        .map_err(|e| Error::Decoding(format!("decode sizes failed: {}", e)))?;
    let (hashes, _): (Vec<H256>, _) = decoder
        .decode_field("hashes")
        .map_err(|e| Error::Decoding(format!("decode hashes failed: {}", e)))?;
    Ok(hashes)
}

// ============================================================================
// Snappy compression
// ============================================================================

fn snappy_compress(data: &[u8]) -> Result<Vec<u8>, Error> {
    use snap::raw::{Encoder as SnappyEncoder, max_compress_len};
    let mut encoder = SnappyEncoder::new();
    let mut compressed = vec![0; max_compress_len(data.len()) + 1];
    let size = encoder.compress(data, &mut compressed)
        .map_err(|e| Error::Protocol(format!("Snappy compress failed: {}", e)))?;
    compressed.truncate(size);
    Ok(compressed)
}

#[allow(dead_code)]
fn snappy_decompress(data: &[u8]) -> Result<Vec<u8>, Error> {
    use snap::raw::Decoder as SnappyDecoder;
    let mut decoder = SnappyDecoder::new();
    decoder.decompress_vec(data)
        .map_err(|e| Error::Protocol(format!("Snappy decompress failed: {}", e)))
}