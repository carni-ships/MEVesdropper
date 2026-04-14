//! Berachain Indexer HTTP API Server
//!
//! Provides HTTP endpoints to query indexed Berachain events.
//! Runs alongside the main RPC server on a separate port.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, Router},
    Json,
};
use serde::Deserialize;
use tokio::net::TcpListener;
use tracing::{error, info};

use crate::berachain_indexer::{BerachainIndexer, IndexedEvent, IndexerStats};

/// Shared state for the indexer HTTP server
#[derive(Clone)]
pub struct IndexerApiState {
    pub indexer: Arc<BerachainIndexer>,
    pub listen_addr: SocketAddr,
}

/// Query parameters for event endpoints
#[derive(Debug, Deserialize)]
pub struct EventQuery {
    pub from_block: Option<u64>,
    pub to_block: Option<u64>,
    pub limit: Option<u64>,
}

impl Default for EventQuery {
    fn default() -> Self {
        Self {
            from_block: None,
            to_block: None,
            limit: Some(1000),
        }
    }
}

/// API response wrapper
#[derive(serde::Serialize)]
struct ApiResponse<T> {
    success: bool,
    data: Option<T>,
    error: Option<String>,
}

impl<T: serde::Serialize> ApiResponse<T> {
    fn success(data: T) -> Self {
        Self {
            success: true,
            data: Some(data),
            error: None,
        }
    }

    fn error(msg: String) -> Self {
        Self {
            success: false,
            data: None,
            error: Some(msg),
        }
    }
}

/// Handler for GET /events/bgt
async fn get_bgt_events(
    State(state): State<IndexerApiState>,
    Query(query): Query<EventQuery>,
) -> Response {
    let from_block = query.from_block.unwrap_or(0);
    let to_block = query.to_block.unwrap_or(u64::MAX);
    let limit = query.limit.unwrap_or(1000).min(10000) as usize;

    match state
        .indexer
        .get_events_by_block_range("bgt_events", from_block, to_block)
        .await
    {
        Ok(mut events) => {
            events.truncate(limit);
            let response = ApiResponse::success(events);
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(e) => {
            error!("Failed to query BGT events: {}", e);
            let response: ApiResponse<Vec<IndexedEvent>> = ApiResponse::error(e.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(response)).into_response()
        }
    }
}

/// Handler for GET /events/staking
async fn get_staking_events(
    State(state): State<IndexerApiState>,
    Query(query): Query<EventQuery>,
) -> Response {
    let from_block = query.from_block.unwrap_or(0);
    let to_block = query.to_block.unwrap_or(u64::MAX);
    let limit = query.limit.unwrap_or(1000).min(10000) as usize;

    match state
        .indexer
        .get_events_by_block_range("staking_events", from_block, to_block)
        .await
    {
        Ok(mut events) => {
            events.truncate(limit);
            let response = ApiResponse::success(events);
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(e) => {
            error!("Failed to query staking events: {}", e);
            let response: ApiResponse<Vec<IndexedEvent>> = ApiResponse::error(e.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(response)).into_response()
        }
    }
}

/// Handler for GET /events/governance
async fn get_governance_events(
    State(state): State<IndexerApiState>,
    Query(query): Query<EventQuery>,
) -> Response {
    let from_block = query.from_block.unwrap_or(0);
    let to_block = query.to_block.unwrap_or(u64::MAX);
    let limit = query.limit.unwrap_or(1000).min(10000) as usize;

    match state
        .indexer
        .get_events_by_block_range("governance_events", from_block, to_block)
        .await
    {
        Ok(mut events) => {
            events.truncate(limit);
            let response = ApiResponse::success(events);
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(e) => {
            error!("Failed to query governance events: {}", e);
            let response: ApiResponse<Vec<IndexedEvent>> = ApiResponse::error(e.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(response)).into_response()
        }
    }
}

/// Handler for GET /stats
async fn get_stats(
    State(state): State<IndexerApiState>,
) -> Response {
    match state.indexer.get_stats().await {
        Ok(stats) => {
            let response = ApiResponse::success(stats);
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(e) => {
            error!("Failed to get indexer stats: {}", e);
            let response: ApiResponse<IndexerStats> = ApiResponse::error(e.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(response)).into_response()
        }
    }
}

/// Handler for GET /health
async fn health() -> Response {
    (StatusCode::OK, Json(serde_json::json!({"status": "ok"}))).into_response()
}

/// Handler for GET /
async fn root() -> Response {
    let info = serde_json::json!({
        "name": "Berachain Indexer API",
        "version": "1.0.0",
        "endpoints": [
            "GET /events/bgt?from_block=X&to_block=Y&limit=Z",
            "GET /events/staking?from_block=X&to_block=Y&limit=Z",
            "GET /events/governance?from_block=X&to_block=Y&limit=Z",
            "GET /stats",
            "GET /health"
        ]
    });
    (StatusCode::OK, Json(info)).into_response()
}

/// Starts the indexer HTTP API server
pub async fn start_indexer_server(
    indexer: Arc<BerachainIndexer>,
    listen_addr: SocketAddr,
) -> Result<(), String> {
    info!("Starting Berachain Indexer API server at http://{}", listen_addr);

    let state = IndexerApiState {
        indexer,
        listen_addr,
    };

    let app = Router::new()
        .route("/", get(root))
        .route("/events/bgt", get(get_bgt_events))
        .route("/events/staking", get(get_staking_events))
        .route("/events/governance", get(get_governance_events))
        .route("/stats", get(get_stats))
        .route("/health", get(health))
        .with_state(state);

    let listener = TcpListener::bind(listen_addr)
        .await
        .map_err(|e| format!("Failed to bind indexer API server: {}", e))?;

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            tokio::signal::ctrl_c().await.ok();
            info!("Shutting down indexer API server");
        })
        .await
        .map_err(|e| format!("Indexer API server error: {}", e))?;

    Ok(())
}
