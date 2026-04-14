FROM rust:1.75 as builder

WORKDIR /app

# Install system dependencies
RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

# Copy manifests
COPY Cargo.toml Cargo.lock* ./
COPY mevesdropper-types/ ./mevesdropper-types/
COPY mevesdropper-p2p/ ./mevesdropper-p2p/
COPY mevesdropper-indexer/ ./mevesdropper-indexer/

# Create placeholder Cargo.lock if it doesn't exist
RUN if [ ! -f Cargo.lock ]; then cargo generate-lockfile; fi

# Build dependencies
RUN cargo build --release -p mevesdropper-indexer --locked || true

# Build the actual binary
COPY . .
RUN cargo build --release -p mevesdropper-indexer --locked

# Runtime image
FROM debian:bookworm-slim

WORKDIR /app

# Install runtime dependencies
RUN apt-get update && apt-get install -y \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Copy binary from builder
COPY --from=builder /app/target/release/mevesdropper-indexer /app/mevesdropper-indexer

# Create data directory
RUN mkdir -p /data

# Default command
CMD ["./mevesdropper-indexer", "--rpc-url", "https://rpc.berachain.com/"]
