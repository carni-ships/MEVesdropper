//! MEVesdropper - Pre-block transaction intelligence for Berachain
//!
//! A lightweight tool for eavesdropping on Berachain P2P transaction gossip
//! to detect MEV opportunities before transactions settle into blocks.

use clap::Parser;
use mevesdropper_p2p::{ClientConfig, LightTxGossipClient};
use std::sync::Arc;
use tracing::{info, warn};

mod dex_watcher;

use dex_watcher::DexWatcher;

/// CLI arguments
#[derive(Parser, Debug)]
#[command(name = "mevesdropper")]
#[command(author = "MEVesdropper")]
#[command(version = "0.1.0")]
#[command(about = "Eavesdrop on Berachain P2P for MEV opportunities")]
struct Args {
    /// RPC endpoint URL
    #[arg(short, long, default_value = "https://rpc.berachain.com/")]
    rpc_url: String,

    /// Enable P2P mode (connect to bootnodes for tx gossip)
    #[arg(short, long, default_value = "false")]
    p2p: bool,

    /// P2P secret key (hex, 32 bytes)
    #[arg(long)]
    p2p_secret_key: Option<String>,

    /// Watch specific pool addresses (format: address:token0:token1)
    #[arg(short = 'w', long)]
    watch_pool: Option<Vec<String>>,

    /// Pool configuration file (JSON)
    #[arg(long)]
    pools_file: Option<String>,

    /// Polling interval in milliseconds
    #[arg(long, default_value = "1000")]
    watch_interval_ms: u64,

    /// Chain ID (default: Berachain mainnet 80094)
    #[arg(long)]
    chain_id: Option<u64>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(tracing::Level::INFO.into()),
        )
        .init();

    let args = Args::parse();

    info!("MEVesdropper v{}", env!("CARGO_PKG_VERSION"));
    info!("RPC URL: {}", args.rpc_url);

    // Default chain ID
    let chain_id = args.chain_id.unwrap_or(80094);
    info!("Chain ID: {}", chain_id);

    // Create P2P client if enabled
    let _p2p_handle = if args.p2p {
        info!("P2P mode enabled - connecting to Berachain bootnodes...");

        // Parse or generate secret key
        let secret_key = if let Some(hex_key) = &args.p2p_secret_key {
            let key_bytes = hex::decode(hex_key.trim_start_matches("0x"))
                .map_err(|e| format!("Invalid secret key hex: {}", e))?;
            if key_bytes.len() != 32 {
                return Err("Secret key must be 32 bytes".into());
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&key_bytes);
            secp256k1::SecretKey::from_slice(&key)
                .map_err(|e| format!("Invalid secret key: {}", e))?
        } else {
            info!("No P2P secret key provided, using random key");
            secp256k1::SecretKey::new(&mut secp256k1::rand::thread_rng())
        };

        // Create P2P config
        let mut config = ClientConfig::berachain(secret_key);

        // Compute ForkId
        // For mainnet at current time, all forks are passed so fork_next = 0
        use mevesdropper_p2p::ForkId;
        use ethereum_types::H32;
        use crc32fast::Hasher;

        const MAINNET_CHAIN_ID: u64 = 80094;
        const MAINNET_PRAGUE_TIME: u64 = 1749056400; // July 4, 2025

        let _current_timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();

        let mut hasher = Hasher::new();
        hasher.update(&MAINNET_CHAIN_ID.to_be_bytes());
        hasher.update(&MAINNET_PRAGUE_TIME.to_be_bytes());

        let fork_hash = H32::from_slice(&hasher.finalize().to_be_bytes());
        let fork_id = ForkId::new(fork_hash, 0);

        info!("Computed ForkId for mainnet: {}", fork_id);
        config.set_fork_id(fork_id);

        // Create handler
        let handler = Arc::new(P2PTxHandler::new());

        // Create and start client
        match LightTxGossipClient::new(config, handler).await {
            Ok(mut client) => {
                info!("P2P client created, connecting to bootnodes...");
                if let Err(e) = client.start().await {
                    warn!("P2P client error: {}", e);
                }
                Some(client)
            }
            Err(e) => {
                warn!("Failed to create P2P client: {}", e);
                None
            }
        }
    } else {
        None
    };

    // Watch pools if specified
    if let Some(pools) = args.watch_pool {
        info!("Starting DEX watcher...");
        let mut watcher = DexWatcher::new(&args.rpc_url)?;

        // Add pools to watch
        for pool_spec in pools {
            let parts: Vec<&str> = pool_spec.split(':').collect();
            if parts.len() < 3 {
                warn!("Invalid pool spec: {} (expected pool:token0:token1)", pool_spec);
                continue;
            }

            let pool = dex_watcher::DexPool {
                address: parts[0].to_string(),
                token0: parts[1].to_string(),
                token1: parts[2].to_string(),
                fee_bps: 30,
            };
            watcher.add_pool(pool);
        }

        info!("Watching {} pools", watcher.pool_count());

        // Main watch loop
        info!("Starting watch loop (Ctrl+C to exit)...");
        loop {
            tokio::time::sleep(tokio::time::Duration::from_millis(args.watch_interval_ms)).await;

            match watcher.sync_to_latest().await {
                Ok(_new_block) => {
                    // Pool state updates would happen here
                }
                Err(e) => {
                    tracing::debug!("Sync error: {}", e);
                }
            }
        }
    }

    Ok(())
}

/// Handler for P2P transactions
struct P2PTxHandler;

impl P2PTxHandler {
    fn new() -> Self {
        Self
    }
}

impl mevesdropper_p2p::TransactionHandler for P2PTxHandler {
    fn on_transactions(&self, txs: Vec<Vec<u8>>, peer_id: mevesdropper_p2p::H256) {
        for tx in txs {
            info!("P2P tx from {:?}: {} bytes", &peer_id.to_string()[..8], tx.len());
        }
    }

    fn on_transaction_hashes(&self, hashes: Vec<mevesdropper_p2p::H256>, peer_id: mevesdropper_p2p::H256) {
        for hash in hashes {
            info!("P2P tx hash from {:?}: {:?}", &peer_id.to_string()[..8], hash);
        }
    }
}
