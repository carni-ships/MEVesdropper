#!/bin/bash
# MEVesdropper startup script

set -e

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

echo -e "${GREEN}MEVesdropper${NC} - Pre-block transaction intelligence"

# Check if built
if [ ! -f "./target/release/mevesdropper-indexer" ]; then
    echo -e "${YELLOW}Binary not found. Building...${NC}"
    cargo build --release
fi

# Default values
RPC_URL="${RPC_URL:-https://rpc.berachain.com/}"
CHAIN_ID="${CHAIN_ID:-80094}"

echo "Configuration:"
echo "  RPC URL: $RPC_URL"
echo "  Chain ID: $CHAIN_ID"

# Build command
CMD="./target/release/mevesdropper-indexer --rpc-url $RPC_URL --chain-id $CHAIN_ID"

# Add P2P if enabled
if [ "$P2P" = "true" ]; then
    echo "  P2P: enabled"
    CMD="$CMD --p2p"
fi

# Add pools to watch
if [ -n "$POOLS" ]; then
    echo "  Watching pools: $POOLS"
    for pool in $POOLS; do
        CMD="$CMD --watch-pool $pool"
    done
fi

# Add custom secret key if provided
if [ -n "$P2P_SECRET_KEY" ]; then
    echo "  P2P Secret Key: [PROVIDED]"
    CMD="$CMD --p2p-secret-key $P2P_SECRET_KEY"
fi

echo ""
echo -e "${GREEN}Starting...${NC}"
echo ""

# Run
exec $CMD
