use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "berachain-indexer")]
#[command(about = "Ultra-lightweight Berachain event indexer - config-driven")]
pub struct Args {
    /// RPC endpoint URL
    #[arg(long, default_value = "https://bepolia.rpc.berachain.com/")]
    pub rpc_url: String,

    /// Chain ID (80094 = mainnet, 80069 = bepolia)
    #[arg(long, default_value = "80069")]
    pub chain_id: u64,

    /// Database path for indexed events
    #[arg(long, default_value = "./berachain_indexer.db")]
    pub db_path: PathBuf,

    /// Config file for contracts to index (TOML format)
    /// If not provided, uses default config with HONEY/BGT/Staking/Governance
    #[arg(long)]
    pub config: Option<PathBuf>,

    /// Starting block number (0 = from genesis/continue)
    #[arg(long, default_value = "0")]
    pub from_block: u64,

    /// Batch size for block syncing
    #[arg(long, default_value = "100")]
    pub batch_size: u64,

    /// Poll interval in seconds when caught up
    #[arg(long, default_value = "5")]
    pub poll_interval: u64,

    /// One-shot eth_call: make a single call and exit
    /// Format: "to:data" (both hex with 0x prefix)
    /// Example: --call "0x656b95e550c079a9ffe548bd4085c72418ceb1db:0x18160ddd"
    #[arg(long)]
    pub call: Option<String>,

    /// Query HONEY balance for an address
    /// Example: --honey-balance 0x1234...
    #[arg(long)]
    pub honey_balance: Option<String>,

    /// Index events from configured contracts (default mode if no other mode specified)
    #[arg(long, default_value = "false")]
    pub index_events: bool,

    /// Query indexed events
    #[arg(long, default_value = "false")]
    pub query: bool,

    /// Filter by contract address when querying
    #[arg(long)]
    pub query_contract: Option<String>,

    /// Filter by event name when querying
    #[arg(long)]
    pub query_event: Option<String>,

    /// Filter by from_block when querying
    #[arg(long, default_value = "0")]
    pub query_from_block: u64,

    /// Limit query results
    #[arg(long, default_value = "100")]
    pub query_limit: usize,

    /// Verify an eth_getProof response against a trusted state root
    /// Format: "address:slot1,slot2,..." or just "address" for account proof
    /// Uses a trusted consensus client or block header to get verified state root
    #[arg(long)]
    pub verify_proof: Option<String>,

    /// Block number for proof verification (default: latest)
    #[arg(long, default_value = "0")]
    pub proof_block: u64,

    /// Skip proof verification (just fetch raw proof from RPC)
    #[arg(long, default_value = "false")]
    pub raw_proof: bool,

    /// Watch DEX pools for arbitrage opportunities
    /// Format: pool_address:token0:token1[:fee_bps]
    /// Example: --watch-pool 0xPool:0xToken0:0xToken1:30
    #[arg(long)]
    pub watch_pool: Option<Vec<String>>,

    /// Watch pools from a JSON file (output of --discover)
    /// JSON format: [{"address": "0x...", "token0": "0x...", "token1": "0x..."}, ...]
    #[arg(long)]
    pub pools_file: Option<String>,

    /// Beacon API URL for verified headers (default: public Infura)
    #[arg(long)]
    pub beacon_api: Option<String>,

    /// Poll interval in milliseconds for pool watching
    #[arg(long, default_value = "1000")]
    pub watch_interval_ms: u64,

    /// Discover all pools from a factory contract (one-time scan)
    #[arg(long)]
    pub discover: Option<String>,

    /// Output file for discovered pools (default: stdout)
    #[arg(long)]
    pub pools_output: Option<String>,

    /// Block to start scanning from (default: 0 = genesis)
    #[arg(long, default_value = "0")]
    pub discover_from_block: u64,

    /// Custom event topic0 for pool discovery (default: Uniswap V2 PairCreated)
    /// For Balancer: use PoolCreated event signature
    #[arg(long)]
    pub discover_event: Option<String>,

    /// Compute event signature topic0 (e.g., --compute-sig "PoolCreated(address)")
    #[arg(long)]
    pub compute_sig: Option<String>,

    /// Enable P2P transaction gossip mode
    /// Connects to Berachain bootnodes to receive transaction gossip directly
    #[arg(long, default_value = "false")]
    pub p2p: bool,

    /// Secret key for P2P identity (hex, 32 bytes)
    /// If not provided, generates a random one
    #[arg(long)]
    pub p2p_secret_key: Option<String>,
}
