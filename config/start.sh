#!/bin/bash
# Berachain Light Node - Startup Script
#
# Starts:
#   1. Ethrex (event indexer API on :8548)
#   2. Helios (state API on :8545) - if installed
#   3. Nginx (unified entry on :8544)
#
# Usage:
#   ./config/start.sh [options]
#
# Options:
#   --no-helios    Skip helios (state queries will fail)
#   --no-nginx     Skip nginx (use ports directly)
#   --build        Rebuild binaries first
#   --network      Network to use (bepolia, mainnet)

set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
DATA_DIR="${DATA_DIR:-$HOME/.berachain-light}"

# Defaults
NETWORK="bepolia"
RUN_HELIOS=true
RUN_NGINX=true
BUILD_FIRST=false

# Parse args
while [[ $# -gt 0 ]]; do
    case $1 in
        --no-helios)
            RUN_HELIOS=false
            shift
            ;;
        --no-nginx)
            RUN_NGINX=false
            shift
            ;;
        --build)
            BUILD_FIRST=true
            shift
            ;;
        --network)
            NETWORK="$2"
            shift 2
            ;;
        *)
            echo "Unknown option: $1"
            exit 1
            ;;
    esac
done

echo "=== Berachain Light Node ==="
echo "Network: $NETWORK"
echo "Data dir: $DATA_DIR"
echo "Helios: $RUN_HELIOS"
echo "Nginx: $RUN_NGINX"
echo ""

# Create data directory
mkdir -p "$DATA_DIR"

# Build if requested
if [ "$BUILD_FIRST" = true ]; then
    echo "Building binaries..."
    cd "$PROJECT_DIR"

    echo "Building ethrex..."
    cargo build --bin ethrex --release

    echo "Building berachain-indexer..."
    cargo build --bin berachain-indexer --release

    echo "Building light-indexer..."
    # Note: berachain-indexer IS the light indexer
fi

# Function to check if a port is in use
port_in_use() {
    lsof -i ":$1" >/dev/null 2>&1
}

# Function to wait for a service
wait_for_service() {
    local host=$1
    local port=$2
    local name=$3
    local max_attempts=30
    local attempt=1

    echo "Waiting for $name on $host:$port..."

    while ! curl -sf "http://$host:$port/health" >/dev/null 2>&1; do
        sleep 1
        attempt=$((attempt + 1))
        if [ $attempt -gt $max_attempts ]; then
            echo "ERROR: $name failed to start after ${max_attempts}s"
            return 1
        fi
    done

    echo "$name is ready"
}

# Kill existing processes on our ports
cleanup_ports() {
    echo "Cleaning up existing processes on ports..."

    for port in 8544 8545 8548; do
        if port_in_use $port; then
            echo "  Killing process on port $port"
            lsof -ti ":$port" | xargs kill -9 2>/dev/null || true
        fi
    done

    sleep 1
}

# Start Ethrex (Indexer API)
start_ethrex() {
    echo "Starting Ethrex indexer on :8548..."

    "$PROJECT_DIR/target/release/ethrex" \
        --network "$NETWORK" \
        --sync.source rpc \
        --storage.profile tiny \
        --indexer.enabled true \
        --indexer.api-port 8549 \
        --http.addr 127.0.0.1 \
        --http.port 8548 \
        --authrpc.port 8551 \
        --p2p.disabled true \
        > "$DATA_DIR/ethrex.log" 2>&1 &

    ETHREX_PID=$!
    echo "  Ethrex PID: $ETHREX_PID"

    # Wait for it to be ready
    wait_for_service 127.0.0.1 8548 "Ethrex"
}

# Start Helios (State API)
start_helios() {
    if [ "$RUN_HELIOS" = false ]; then
        echo "Skipping Helios (--no-helios)"
        return
    fi

    # Check if helios is installed
    if ! command -v helios &> /dev/null; then
        echo "WARNING: Helios not found in PATH"
        echo "  Install: cargo install helios-cli --git https://github.com/a16z/helios"
        echo "  Or use: docker run -ti ghcr.io/a16z/helios:latest"
        echo "  State queries will fail until Helios is running"
        return
    fi

    echo "Starting Helios on :8545..."

    helios \
        --rpc-url "https://$NETWORK.rpc.berachain.com" \
        --checkpoint-url "https://checkpoint.berachain.com" \
        --port 8545 \
        --data-dir "$DATA_DIR/helios" \
        > "$DATA_DIR/helios.log" 2>&1 &

    HELIOS_PID=$!
    echo "  Helios PID: $HELIOS_PID"

    # Wait for it to be ready
    wait_for_service 127.0.0.1 8545 "Helios"
}

# Start Nginx (Reverse Proxy)
start_nginx() {
    if [ "$RUN_NGINX" = false ]; then
        echo "Skipping Nginx (--no-nginx)"
        echo "  Use Ethrex directly: http://localhost:8548"
        echo "  Use Helios directly: http://localhost:8545"
        return
    fi

    echo "Starting Nginx on :8544..."

    # Check if nginx is installed
    if ! command -v nginx &> /dev/null; then
        echo "WARNING: Nginx not found"
        echo "  Install: apt install nginx || brew install nginx"
        echo "  Using direct ports instead"
        RUN_NGINX=false
        return
    fi

    # Create a simple config that routes correctly
    cat > "$DATA_DIR/nginx.conf" << 'EOF'
worker_processes 1;
error_log /dev/stderr;
pid /tmp/nginx.pid;

events {
    worker_connections 1024;
}

http {
    include /etc/nginx/mime.types;
    default_type application/octet-stream;
    sendfile on;
    keepalive_timeout 65;

    upstream ethrex {
        server 127.0.0.1:8548;
    }

    upstream helios {
        server 127.0.0.1:8545;
    }

    server {
        listen 8544;

        # Indexer routes -> Ethrex
        location ~ ^/events/ {
            proxy_pass http://ethrex;
            proxy_http_version 1.1;
            proxy_set_header Host $host;
        }

        location = /stats {
            proxy_pass http://ethrex;
            proxy_http_version 1.1;
            proxy_set_header Host $host;
        }

        location = /health {
            proxy_pass http://ethrex;
            proxy_http_version 1.1;
            proxy_set_header Host $host;
        }

        # All other routes -> Helios
        location / {
            proxy_pass http://helios;
            proxy_http_version 1.1;
            proxy_set_header Host $host;
        }
    }
}
EOF

    nginx -c "$DATA_DIR/nginx.conf"
    echo "  Nginx started on :8544"
}

# Print status
print_status() {
    echo ""
    echo "=== Services ==="
    echo ""

    echo "Ethrex Indexer API:"
    echo "  Health: $(curl -s http://127.0.0.1:8548/health 2>/dev/null || echo 'NOT RUNNING')"
    echo "  Stats:  $(curl -s http://127.0.0.1:8548/stats 2>/dev/null | head -c 100 || echo 'NOT RUNNING')..."
    echo ""
    echo "  Endpoints:"
    echo "    GET /events/bgt?from_block=X&to_block=Y"
    echo "    GET /events/staking?from_block=X&to_block=Y"
    echo "    GET /events/governance?from_block=X&to_block=Y"
    echo "    GET /stats"
    echo ""

    if [ "$RUN_HELIOS" = true ]; then
        echo "Helios State API:"
        echo "  Health: $(curl -s http://127.0.0.1:8545/health 2>/dev/null || echo 'NOT RUNNING')"
        echo ""
        echo "  Endpoints (standard Ethereum RPC):"
        echo "    POST / - eth_call, eth_getBalance, etc."
    fi

    if [ "$RUN_NGINX" = true ]; then
        echo ""
        echo "Nginx (Unified Entry):"
        echo "  http://localhost:8544"
        echo "  Routes /events/* to Ethrex, everything else to Helios"
    fi

    echo ""
    echo "Logs: $DATA_DIR/*.log"
    echo ""
    echo "Press Ctrl+C to stop"
}

# Cleanup function
cleanup() {
    echo ""
    echo "Shutting down..."

    pkill -f "ethrex.*8548" 2>/dev/null || true
    pkill -f "helios.*8545" 2>/dev/null || true
    nginx -c "$DATA_DIR/nginx.conf" -s quit 2>/dev/null || true

    echo "Done"
}

# Trap signals
trap cleanup SIGINT SIGTERM

# Main
cleanup_ports
start_ethrex
start_helios
start_nginx
print_status

# Wait forever (or until killed)
while true; do
    sleep 1
done
