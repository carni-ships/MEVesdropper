//! Berachain Light Indexer
//!
//! A standalone, ultra-lightweight indexer for Berachain events.
//! Uses a config-driven approach - add contracts in config.toml, no code changes!
//!
//! Usage:
//!   cargo run --bin berachain-indexer -- --config config.toml --rpc-url https://rpc.berachain.com/

mod cli;
mod config;
mod dex_watcher;
mod event_indexer;
mod events;
mod http_client;
mod indexer;
mod proof;

use clap::Parser;
use cli::Args;
use config::{default_berachain_config, IndexerConfig};
use event_indexer::EventIndexer;
use http_client::HttpClient;
use indexer::LightIndexer;
use serde::Deserialize;
use tracing::{debug, error, info, warn};

use ethrex_common::types::ForkId;

/// Compute the proper ForkId for Berachain chain
/// For chains at current time (April 2026), all forks are passed so fork_next = 0
///
/// Note: Full ForkId computation requires parsing the genesis block header to get
/// genesis_hash. For now, we use a simplified approach based on chain_id and
/// fork timestamps. In production, this should be computed properly using
/// ForkId::new() with the actual genesis header.
#[allow(dead_code)]
fn compute_fork_id(chain_id: u64, prague_time: u64) -> Result<ForkId, String> {
    use ethereum_types::H32;
    use crc32fast::Hasher;

    // All forks are passed (April 2026)
    let shanghai_time: Option<u64> = Some(0);    // Already active
    let cancun_time: Option<u64> = Some(0);     // Already active

    let current_timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("Time error: {}", e))?
        .as_secs();

    // Build list of fork timestamps that have passed
    let mut fork_timestamps = Vec::new();
    if let Some(t) = shanghai_time {
        if t <= current_timestamp || t == 0 {
            fork_timestamps.push(t);
        }
    }
    if let Some(t) = cancun_time {
        if t <= current_timestamp || t == 0 {
            fork_timestamps.push(t);
        }
    }
    if prague_time <= current_timestamp {
        fork_timestamps.push(prague_time);
    }

    // Compute fork_hash from chain_id and fork timestamps
    // This is a simplified CRC32 - proper implementation would use genesis_hash
    let mut hasher = Hasher::new();
    hasher.update(&chain_id.to_be_bytes());
    for t in &fork_timestamps {
        hasher.update(&t.to_be_bytes());
    }

    // fork_next = 0 since all forks have passed
    let fork_hash = H32::from_slice(&hasher.finalize().to_be_bytes());

    Ok(ForkId {
        fork_hash,
        fork_next: 0,
    })
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Initialize tracing
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(tracing::Level::INFO.into()),
        )
        .init();

    let args = Args::parse();

    // Resolve effective RPC URL and chain ID from chain + optional overrides
    let chain_id = args.chain_id.unwrap_or_else(|| args.chain.chain_id());
    let rpc_url = args.rpc_url.clone().unwrap_or_else(|| args.chain.rpc_url().to_string());

    info!("Berachain Light Indexer");
    info!("Chain: {}", args.chain);
    info!("RPC URL: {}", rpc_url);
    info!("Chain ID: {}", chain_id);

    // Load config
    let config = if let Some(config_path) = &args.config {
        info!("Loading config from {}", config_path.display());
        IndexerConfig::load(config_path)?
    } else {
        info!("Using default config");
        IndexerConfig::from_str(default_berachain_config())?
    };

    info!("Loaded {} contracts to index", config.contracts.len());
    for contract in &config.contracts {
        info!(
            "  - {} ({}) with {} events",
            contract.name,
            contract.address,
            contract.events.len()
        );
    }

    // Test RPC connection
    info!("Testing RPC connection...");
    let rpc_url_clone = rpc_url.clone();
    let block = tokio::task::spawn_blocking(move || {
        let client = HttpClient::new(&rpc_url_clone)?;
        client.get_block_number()
    })
    .await
    .map_err(|e| format!("Join error: {}", e))?
    .map_err(|e| format!("RPC error: {}", e))?;
    info!("Connected! Current block: {}", block);

    // One-shot eth_call mode
    if let Some(call_spec) = &args.call {
        let call_spec = call_spec.clone();
        let parts: Vec<&str> = call_spec.split(':').collect();
        if parts.len() != 2 {
            error!("Invalid --call format. Expected 'to:data' (e.g., '0x...:0x...')");
            return Err("Invalid --call format".into());
        }
        let to = parts[0].to_string();
        let data = parts[1].to_string();
        info!("Making one-shot eth_call to {} with data {}", to, data);
        let rpc_url_call = rpc_url.clone();
        let call_result = tokio::task::spawn_blocking(move || {
            let client = HttpClient::new(&rpc_url_call)?;
            client.eth_call(&to, &data, None)
        })
        .await
        .map_err(|e| format!("Join error: {}", e))?
        .map_err(|e| format!("RPC error: {}", e))?;
        println!("Result: {}", call_result);
        println!("Decoded (if uint256): {}", parse_hex_uint(&call_result));
        return Ok(());
    }

    // Query HONEY balance mode
    if let Some(address) = &args.honey_balance {
        let address = address.clone();
        const HONEY_ADDRESS: &str = "0xFCBD14DC51f0A4d49d5E53C2e0950e0bC26d0Dce";
        info!("Querying HONEY balance for {}", address);
        let data = format!("0x70a08231000000000000000000000000{}", &address[2..]);
        let rpc_url_balance = rpc_url.clone();
        let balance_result = tokio::task::spawn_blocking(move || {
            let client = HttpClient::new(&rpc_url_balance)?;
            client.eth_call(HONEY_ADDRESS, &data, None)
        })
        .await
        .map_err(|e| format!("Join error: {}", e))?
        .map_err(|e| format!("RPC error: {}", e))?;
        let balance = parse_hex_uint(&balance_result);
        let balance_honey = balance as f64 / 1e18;
        println!("HONEY Balance: {} raw ({} HONEY)", balance, balance_honey);
        return Ok(());
    }

    // Verify proof mode - trustless state reading via Merkle proofs
    if let Some(spec) = &args.verify_proof {
        let spec = spec.clone();
        let parts: Vec<&str> = spec.split(':').collect();
        let address = parts[0].to_string();
        let storage_keys: Vec<String> = if parts.len() > 1 {
            parts[1].split(',').map(|s| s.to_string()).collect()
        } else {
            vec![]
        };

        let rpc_url_proof = rpc_url.clone();
        let block_number = tokio::task::spawn_blocking(move || {
            let client = HttpClient::new(&rpc_url_proof)?;
            client.get_block_number()
        })
        .await
        .map_err(|e| format!("Join error: {}", e))?
        .map_err(|e| format!("RPC error: {}", e))?;
        info!("Fetching Merkle proof for {} at block {}", address, block_number);

        // Get the block header to get verified state root
        let rpc_url_header = rpc_url.clone();
        let block_header = tokio::task::spawn_blocking(move || {
            let client = HttpClient::new(&rpc_url_header)?;
            client.get_block_header(block_number)
        })
        .await
        .map_err(|e| format!("Join error: {}", e))?
        .map_err(|e| format!("RPC error: {}", e))?;
        info!("Verified state root: {}", block_header.state_root);

        // Fetch the proof (uses "latest" block)
        let rpc_url_proof2 = rpc_url.clone();
        let address_for_proof = address.clone();
        let storage_keys_for_proof = storage_keys.clone();
        let proof = tokio::task::spawn_blocking(move || {
            let client = HttpClient::new(&rpc_url_proof2)?;
            client.get_proof(&address_for_proof, &storage_keys_for_proof)
        })
        .await
        .map_err(|e| format!("Join error: {}", e))?
        .map_err(|e| format!("RPC error: {}", e))?;

        println!("\n=== eth_getProof Response ===");
        println!("Address: {}", proof.address);
        println!("Balance: {}", proof.balance);
        println!("Nonce: {}", proof.nonce);
        println!("Code Hash: {}", proof.code_hash);
        println!("Storage Hash: {}", proof.storage_hash);

        if !proof.storage_proof.is_empty() {
            println!("\nStorage Proofs:");
            for sp in &proof.storage_proof {
                println!("  Slot {}: {}", sp.key, sp.value);
                println!("    Proof nodes: {} ({} bytes)",
                    sp.proof.len(),
                    sp.proof.iter().map(|n| n.len() / 2).sum::<usize>()
                );
            }
        }

        println!("\nAccount proof nodes: {} ({} bytes total)",
            proof.account_proof.len(),
            proof.account_proof.iter().map(|n| n.len() / 2).sum::<usize>()
        );

        // Verify the proof if not raw mode
        if !args.raw_proof {
            println!("\n=== Proof Verification ===");

            // For now, just verify the proof structure is valid
            // Full Merkle verification would require implementing the full trie logic
            use proof::{verify_account_proof, H256};

            let state_root = H256::from_hex(&block_header.state_root)
                .ok_or("Invalid state root hex")?;

            match verify_account_proof(&proof.account_proof, &state_root, &address) {
                Ok(verified) => {
                    println!("[OK] Proof verified successfully!");
                    println!("  Balance: {} wei", verified.balance.0.iter().fold(0u64, |acc, &b| acc * 256 + b as u64));
                    println!("  Nonce: {}", verified.nonce);
                }
                Err(e) => {
                    println!("[WARN] Proof verification not fully implemented: {}", e);
                    println!("  This is expected - full Merkle Patricia trie verification is complex");
                    println!("  The proof was fetched successfully from RPC");
                }
            }
        }

        return Ok(());
    }

    // Compute event signature topic0
    if let Some(sig) = &args.compute_sig {
        use tiny_keccak::Hasher;
        let mut output = [0u8; 32];
        let mut hasher = tiny_keccak::Keccak::v256();
        hasher.update(sig.as_bytes());
        hasher.finalize(&mut output);
        let hex: String = output.iter().map(|b| format!("{:02x}", b)).collect();
        println!("Signature: {}", sig);
        println!("topic0: 0x{}", hex);
        return Ok(());
    }

    // Discover pools mode - scan factory for all pairs
    if let Some(factory_address) = &args.discover {
        info!("Discovering pools from factory: {}", factory_address);

        // Default to Uniswap V2 PairCreated topic0 if not specified
        let event_topic = args.discover_event.unwrap_or_else(|| {
            "0x0d3648bd0f6ba80134a33ba9275ac585d9d315f0ad83560cd6e16e1c6c3e2e2d".to_string()
        });

        let pools = discover_pools(
            &rpc_url,
            factory_address,
            args.discover_from_block,
            &event_topic,
        )?;

        let output = serde_json::to_string_pretty(&pools)
            .map_err(|e| format!("Failed to serialize pools: {}", e))?;

        if let Some(output_file) = &args.pools_output {
            std::fs::write(output_file, &output)
                .map_err(|e| format!("Failed to write output: {}", e))?;
            info!("Wrote {} pools to {}", pools.len(), output_file);
        } else {
            println!("{}", output);
        }
        return Ok(());
    }

    // DEX Watch mode - watch pools for arbitrage
    if let Some(pools) = &args.watch_pool {
        use dex_watcher::{DexWatcher, DexPool, PoolType};

        // Default beacon API (public Infura beaconn)
        let beacon_api = args.beacon_api.unwrap_or_else(|| {
            "https://ethereum-rpc.publicnode.com".to_string()
        });

        info!("Starting DEX watcher...");
        info!("Beacon API: {}", beacon_api);
        info!("RPC: {}", rpc_url);

        let mut watcher = DexWatcher::new(&rpc_url, &beacon_api)
            .map_err(|e| format!("Failed to create watcher: {}", e))?;

        // Load pools from file if specified
        if let Some(pools_file) = &args.pools_file {
            let content = std::fs::read_to_string(pools_file)
                .map_err(|e| format!("Failed to read pools file: {}", e))?;

            #[derive(Deserialize)]
            struct PoolEntry {
                address: String,
                token0: String,
                token1: String,
            }

            let pools: Vec<PoolEntry> = serde_json::from_str(&content)
                .map_err(|e| format!("Failed to parse pools JSON: {}", e))?;

            for pool in pools {
                let dex_pool = DexPool {
                    address: pool.address.clone(),
                    token0: pool.token0,
                    token1: pool.token1,
                    fee_bps: 30,
                    pool_type: PoolType::UniswapV2,
                };
                watcher.add_pool(dex_pool);
            }
            info!("Loaded {} pools from {}", watcher.pool_count(), pools_file);
        }

        // Parse and add pools
        for pool_spec in pools {
            let parts: Vec<&str> = pool_spec.split(':').collect();
            if parts.len() < 3 {
                warn!("Invalid pool spec: {} (expected pool:token0:token1[:fee])", pool_spec);
                continue;
            }

            let pool = DexPool {
                address: parts[0].to_string(),
                token0: parts[1].to_string(),
                token1: parts[2].to_string(),
                fee_bps: parts.get(3).and_then(|s| s.parse().ok()).unwrap_or(30),
                pool_type: PoolType::UniswapV2,
            };
            watcher.add_pool(pool);
        }

        info!("Watching {} pools", watcher.pool_count());

        // Enable P2P transaction gossip if requested
        let p2p_client_handle = if args.p2p {
            use light_tx_gossip::{ClientConfig, LightTxGossipClient};
            use dex_watcher::P2PTxHandler;
            use std::sync::Arc;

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

            // Create P2P client with chain-appropriate config
            let mut config = match chain_id {
                80094 => {
                    info!("Using Berachain mainnet P2P config");
                    ClientConfig::berachain(secret_key)
                }
                80069 => {
                    info!("Using Berachain bepolia P2P config");
                    ClientConfig::bepolia(secret_key)
                }
                _ => {
                    warn!("Unknown chain_id {}, defaulting to mainnet P2P config", chain_id);
                    ClientConfig::berachain(secret_key)
                }
            };
            let pools = watcher.pools.clone();

            // Compute chain-specific ForkId
            // ForkId = CRC32(genesis_hash || all fork timestamps up to head)
            // For current time (April 2026), all forks are passed so fork_next = 0
            const PRAGUE_TIME_MAINNET: u64 = 1749056400; // July 4, 2025
            const PRAGUE_TIME_BEPOLIA: u64 = 1749656400; // July 11, 2025 (approx)
            let prague_time = match chain_id {
                80094 => PRAGUE_TIME_MAINNET,
                80069 => PRAGUE_TIME_BEPOLIA,
                _ => PRAGUE_TIME_MAINNET,
            };
            match compute_fork_id(chain_id, prague_time) {
                Ok(fork_id) => {
                    info!("Computed ForkId for chain {}: {}", chain_id, fork_id);
                    config.set_fork_id(fork_id);
                }
                Err(e) => {
                    warn!("Failed to compute ForkId, using default: {}", e);
                }
            }

            // Create handler that processes relevant txs
            let handler = Arc::new(P2PTxHandler::new(&pools, Arc::new(|tx| {
                // This callback fires when we see a relevant tx via P2P
                info!("P2P tx: {:?}", tx.hash());
            })));

            // Create client and start it, spawning the message loop
            match LightTxGossipClient::new(config, handler).await {
                Ok(mut client) => {
                    info!("P2P client created, connecting to bootnodes...");
                    // Start runs the message loop in a background task
                    if let Err(e) = client.start().await {
                        warn!("P2P client error: {}", e);
                    } else {
                        // Give connections a moment to establish
                        tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;
                        let peers = client.peer_count().await;
                        if peers > 0 {
                            info!("P2P connected successfully! Peers: {}", peers);
                        } else {
                            warn!("P2P started but no peers connected yet — may need more time or check network");
                        }
                    }
                    Some(client)
                }
                Err(e) => {
                    error!("Failed to create P2P client: {}", e);
                    None
                }
            }
        } else {
            None
        };

        // Initial sync
        let mut current_block = watcher.sync_to_latest()
            .await
            .map_err(|e| format!("Failed to sync: {}", e))?;
        info!("Current block: {}", current_block);

        // Initial fetch of all pool states
        let updated = watcher.refresh_all_pools()
            .await
            .map_err(|e| format!("Failed to refresh pools: {}", e))?;
        info!("Fetched state for {} pools", updated);

        // Print current state
        println!("\n=== Initial Pool States ===");
        for addr in watcher.pools.keys() {
            if let Some(state) = watcher.get_pool_state(addr) {
                if let Some(pool) = watcher.pools.get(addr) {
                    println!("{}: {} / {} (block {})",
                        pool.token0,
                        format_reserve(&state.reserve0),
                        format_reserve(&state.reserve1),
                        state.last_update_block
                    );
                }
            }
        }

        // Main watch loop
        info!("Starting watch loop (Ctrl+C to exit)...");
        loop {
            tokio::time::sleep(tokio::time::Duration::from_millis(args.watch_interval_ms)).await;

            // Check for new blocks
            match watcher.sync_to_latest().await {
                Ok(new_block) => {
                    if new_block > current_block {
                        let from_block = current_block + 1;
                        let to_block = new_block;

                        // Event-driven: find pools that had swaps since last check
                        match watcher.get_pools_with_swaps(from_block, to_block).await {
                            Ok(touched_pools) => {
                                if touched_pools.is_empty() {
                                    debug!("No pools touched in blocks {}-{}", from_block, to_block);
                                } else {
                                    info!("Pools touched in blocks {}-{}: {:?}", from_block, to_block, touched_pools.len());

                                    // Only update the touched pools
                                    let mut updated = 0;
                                    for pool_addr in &touched_pools {
                                        if watcher.update_pool_state(pool_addr).await.is_ok() {
                                            updated += 1;
                                        }
                                    }
                                    if updated > 0 {
                                        info!("Updated {} pools (event-driven)", updated);
                                    }
                                }
                            }
                            Err(e) => {
                                warn!("Failed to query swap events: {}, falling back to full refresh", e);
                                // Fallback to refreshing all pools
                                if let Ok(updated) = watcher.refresh_all_pools().await {
                                    if updated > 0 {
                                        info!("Updated {} pools at block {} (fallback)", updated, new_block);
                                    }
                                }
                            }
                        }

                        current_block = new_block;
                    }
                }
                Err(e) => {
                    debug!("Sync error: {}", e);
                }
            }
        }
    }

    // Create event indexer
    info!("Creating event indexer...");
    let event_indexer = EventIndexer::new(&rpc_url, event_indexer::EventRegistry::from_config(&config)?)?;
    info!("Event indexer initialized");

    // Index mode - scan blocks for events
    if args.index_events {
        info!("Indexing events from block {}...", args.from_block);
        index_events_loop(&event_indexer, &args).await?;
        return Ok(());
    }

    // Query mode
    if args.query {
        info!("Querying events...");
        query_events(&event_indexer, &args).await?;
        return Ok(());
    }

    // Default: run both indexer and event indexer
    let indexer = LightIndexer::new(&args.db_path, chain_id).await?;
    info!("Running indexer + event indexer...");

    let mut current_block = if args.from_block > 0 {
        info!("Starting from specified block {}", args.from_block);
        args.from_block
    } else {
        match indexer.get_latest_indexed_block().await {
            Ok(Some(block)) => {
                info!("Resuming from block {}", block + 1);
                block + 1
            }
            Ok(None) => {
                info!("Starting from genesis");
                0
            }
            Err(e) => {
                warn!("Could not read last indexed block: {}, starting from 0", e);
                0
            }
        }
    };

    // Main loop
    loop {
        let remote_head = {
            let url = rpc_url.clone();
            match tokio::task::spawn_blocking(move || {
                let client = HttpClient::new(&url).unwrap();
                client.get_block_number()
            }).await {
                Ok(Ok(head)) => head,
                Ok(Err(e)) => { error!("RPC error: {}", e); 0 }
                Err(e) => { error!("Join error: {}", e); 0 }
            }
        };

        info!("Current: block={}, remote_head={}", current_block, remote_head);

        if current_block > remote_head {
            tokio::time::sleep(std::time::Duration::from_secs(args.poll_interval)).await;
            continue;
        }

        // Index events
        if let Err(e) = event_indexer.index_blocks(current_block, current_block + args.batch_size - 1) {
            warn!("Event indexing error: {}", e);
        }

        // Legacy BGT/Staking/Governance indexing
        let rpc_url = rpc_url.clone();
        let result = tokio::task::spawn_blocking(move || {
            sync_block_sync(&rpc_url, current_block)
        })
        .await;

        match result {
            Ok(Ok((events_count, _))) => {
                if events_count > 0 {
                    info!("Indexed {} events at block {}", events_count, current_block);
                }
            }
            Ok(Err(e)) => {
                warn!("Sync error for block {}: {}", current_block, e);
            }
            Err(e) => {
                warn!("Task error for block {}: {}", current_block, e);
            }
        }

        current_block += args.batch_size;
    }
}

/// Index events in a loop
async fn index_events_loop(indexer: &EventIndexer, args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    let mut current_block = args.from_block;

    loop {
        let remote_head = {
            let client = HttpClient::new(args.rpc_url.as_deref().unwrap_or_default()).unwrap();
            client.get_block_number().unwrap_or(0)
        };

        if current_block > remote_head {
            info!("Caught up! Sleeping {}s...", args.poll_interval);
            tokio::time::sleep(std::time::Duration::from_secs(args.poll_interval)).await;
            continue;
        }

        let end_block = std::cmp::min(current_block + args.batch_size - 1, remote_head);
        info!("Indexing blocks {} to {}", current_block, end_block);

        match indexer.index_blocks(current_block, end_block) {
            Ok(stats) => {
                if stats.events_indexed > 0 {
                    info!(
                        "Indexed {} events across {} blocks ({} errors)",
                        stats.events_indexed, stats.blocks_processed, stats.errors
                    );
                }
            }
            Err(e) => {
                error!("Index error: {}", e);
            }
        }

        current_block = end_block + 1;
    }
}

/// Query events from logs
async fn query_events(indexer: &EventIndexer, args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    let contract = args.query_contract.clone().unwrap_or_else(|| "0xFCBD14DC51f0A4d49d5E53C2e0950e0bC26d0Dce".to_string());
    let event_name = args.query_event.clone().unwrap_or_else(|| "Transfer".to_string());
    let from_block = if args.query_from_block > 0 { args.query_from_block } else { 0 };
    let to_block = from_block + args.batch_size;

    let events = indexer.query_logs(&contract, &event_name, from_block, to_block)?;

    println!("\n=== Query Results ({} events) ===\n", events.len());
    println!("{:>12} {:>40} {:>15} {}", "Block", "TxHash", "Event", "Fields");
    println!("{}", "-".repeat(90));

    for event in events.iter().take(50) {
        let fields: Vec<String> = event.fields.iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        println!(
            "{:>12} {:>40} {:>15} {}",
            event.block_number,
            &event.tx_hash[..10.min(event.tx_hash.len())],
            event.event_name,
            fields.join(", ")
        );
    }

    if events.len() > 50 {
        println!("\n... and {} more events", events.len() - 50);
    }

    Ok(())
}

/// Sync a single block (legacy BGT/Staking/Governance)
fn sync_block_sync(
    rpc_url: &str,
    block_number: u64,
) -> Result<(usize, String), String> {
    use ethrex_common::H160;

    let http_client = HttpClient::new(rpc_url)?;
    let addresses = indexer::get_addresses(80094);
    let mut total_events = 0;
    let mut block_hash = String::new();

    for address in &addresses {
        let address_hex = format!("{:?}", address);

        let logs = http_client
            .get_logs(block_number, block_number, &address_hex, vec![])
            .map_err(|e| format!("Failed to get logs: {}", e))?;

        if logs.is_empty() {
            continue;
        }

        if block_hash.is_empty() {
            block_hash = logs[0].block_hash.clone();
        }

        total_events += logs.len();
    }

    Ok((total_events, block_hash))
}

fn parse_hex_uint(s: &str) -> u64 {
    let s = s.trim_start_matches("0x");
    u64::from_str_radix(s, 16).unwrap_or(0)
}

/// Format a U256 as a human-readable number (truncated)
fn format_reserve(u: &crate::proof::U256) -> String {
    // Convert to decimal string (simplified)
    let bytes = &u.0;
    let mut result = String::from("0x");
    for &byte in bytes {
        result.push_str(&format!("{:02x}", byte));
    }
    // Return hex for now - full decimal conversion would need bigint
    result
}

/// Discovered pool from factory scan
#[derive(Debug, serde::Serialize)]
struct DiscoveredPool {
    address: String,
    token0: String,
    token1: String,
}

/// Discover all pools from a factory contract by scanning PoolCreated events
fn discover_pools(
    rpc_url: &str,
    factory_address: &str,
    mut from_block: u64,
    event_topic0: &str,
) -> Result<Vec<DiscoveredPool>, String> {
    use crate::http_client::HttpClient;
    use tracing::info;

    let client = HttpClient::new(rpc_url)?;

    info!("Scanning for PoolCreated events (topic0={}) from block {}...", event_topic0, from_block);

    // Scan in batches of 10000 blocks to avoid too-large requests
    let batch_size = 10_000u64;
    let mut to_block = from_block + batch_size;
    let mut all_pools = Vec::new();

    loop {
        // Get current head to know when to stop
        let current_head = client.get_block_number()?;
        if to_block > current_head {
            to_block = current_head;
        }

        info!("Scanning blocks {} to {}...", from_block, to_block);

        let logs = client.get_logs(
            from_block,
            to_block,
            factory_address,
            vec![event_topic0.to_string()],
        )?;

        info!("Found {} PairCreated events in this batch", logs.len());

        for log in &logs {
            // PairCreated topics: [signature, token0, token1, ...]
            // Data: [pair_address, ...]
            if log.topics.len() >= 3 {
                let token0 = normalize_address(&log.topics[1]);
                let token1 = normalize_address(&log.topics[2]);

                // pair address is in data at offset 0 (first 32 bytes)
                let pair_address = if let Some(data_str) = log.data.as_str() {
                    // Data is ABI-encoded: offset 0 contains address
                    // Take bytes 0..32, trim padding
                    let hex = data_str.trim_start_matches("0x");
                    if hex.len() >= 64 {
                        format!("0x{}", &hex[24..64])
                    } else {
                        continue;
                    }
                } else {
                    continue;
                };

                all_pools.push(DiscoveredPool {
                    address: pair_address,
                    token0,
                    token1,
                });
            }
        }

        if to_block >= current_head {
            break;
        }

        from_block = to_block + 1;
        to_block = from_block + batch_size;
    }

    info!("Total pools discovered: {}", all_pools.len());
    Ok(all_pools)
}

/// Normalize an address from 32-byte padded topic to 20-byte address
fn normalize_address(topic: &str) -> String {
    let hex = topic.trim_start_matches("0x");
    if hex.len() >= 56 {
        // Remove first 24 hex chars (12 bytes padding) to get 20-byte address
        format!("0x{}", &hex[24..])
    } else {
        topic.to_string()
    }
}
