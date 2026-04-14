# MEVesdropper

**Eavesdrop on Berachain P2P transaction gossip for MEV opportunities.**

MEVesdropper connects directly to Berachain validators via P2P to receive pending transactions before they settle into blocks. This gives wallets, searchers, and dApps early visibility into transaction flow.

## Features

- **P2P Transaction Gossip**: Connect directly to validators to receive pending transactions
- **Pre-block Detection**: See swaps and transfers ~100-500ms before RPC polling
- **Trustless**: Uses Merkle proofs for state verification
- **Lightweight**: No full node required

## Quick Start

### Prerequisites

- Rust 1.70+
- Internet connection (for P2P connectivity to port 30303)

### Build

```bash
cargo build --release
```

### Run

```bash
# Watch a specific pool
./target/release/mevesdropper-indexer \
  --rpc-url https://rpc.berachain.com/ \
  --watch-pool 0xPoolAddress:0xToken0:0xToken1

# Enable P2P mode
./target/release/mevesdropper-indexer \
  --rpc-url https://rpc.berachain.com/ \
  --p2p \
  --watch-pool 0xPoolAddress:0xToken0:0xToken1
```

## Architecture

```
┌─────────────────────────────────────────────────────────────┐
│                        MEVesdropper                          │
├─────────────────────────────────────────────────────────────┤
│                                                              │
│  ┌──────────────┐     ┌─────────────────────────────────┐  │
│  │   P2P Client │────▶│  Validators / Bootnodes         │  │
│  │ (light-tx)   │     │  (port 30303)                   │  │
│  └──────┬───────┘     └─────────────────────────────────┘  │
│         │                                                   │
│         │ Transactions                                        │
│         ▼                                                   │
│  ┌──────────────────────────────────────────────────────┐  │
│  │                    DEX Watcher                         │  │
│  │  - Pool state via eth_getProof                        │  │
│  │  - Event filtering (Swap, Transfer)                    │  │
│  │  - Price impact calculation                           │  │
│  └──────────────────────────────────────────────────────┘  │
│         │                                                   │
│         ▼                                                   │
│  ┌──────────────────────────────────────────────────────┐  │
│  │                   RPC Endpoint                        │  │
│  │  (for fallback / historical data)                      │  │
│  └──────────────────────────────────────────────────────┘  │
│                                                              │
└─────────────────────────────────────────────────────────────┘
```

## CLI Options

```
mevesdropper [OPTIONS]

Options:
  -r, --rpc-url <URL>        RPC endpoint [default: https://rpc.berachain.com/]
  -p, --p2p                  Enable P2P mode (connect to bootnodes)
  -w, --watch-pool <POOLS>  Watch pools (format: address:token0:token1)
      --p2p-secret-key <KEY>  P2P secret key (hex, 32 bytes)
      --chain-id <ID>         Chain ID [default: 80094 (Berachain mainnet)]
      --watch-interval-ms <MS> Polling interval [default: 1000]
```

## P2P Configuration

When `--p2p` is enabled, MEVesdropper will:
1. Connect to Berachain bootnodes
2. Perform RLPx handshake with ECIES encryption
3. Exchange ETH protocol status
4. Receive pending transactions via `Transactions` (0x02) messages

### Bootnodes

Mainnet:
- 35.198.109.49:30303
- 34.141.15.100:30303

Bepolia (testnet):
- 34.107.71.151:30303
- 34.141.48.88:30303

## Project Structure

```
MEVesdropper/
├── Cargo.toml              # Workspace manifest
├── README.md
├── scripts/
│   └── start.sh           # Startup script
├── mevesdropper-types/    # Shared types (H256, ForkId, etc.)
├── mevesdropper-p2p/      # P2P gossip crate
└── mevesdropper-indexer/  # Main indexer binary
```

## License

MIT
