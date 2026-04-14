//! Transaction handler trait for light-tx-gossip

use ethrex_common::{H256, types::Transaction};

/// Handler trait for receiving transactions via P2P
pub trait TransactionHandler: Send + Sync {
    /// Called when transactions are received
    fn on_transactions(&self, txs: Vec<Transaction>, peer_id: H256);

    /// Called when transaction hashes are announced (before full transactions)
    fn on_transaction_hashes(&self, hashes: Vec<H256>, peer_id: H256);
}

/// Simple function-based handler adapter
pub struct TransactionHandlerFn<F> {
    f: F,
}

impl<F> TransactionHandlerFn<F>
where
    F: Fn(Vec<Transaction>, H256) + Send + Sync,
{
    pub fn new(f: F) -> Self {
        Self { f }
    }
}

impl<F> TransactionHandler for TransactionHandlerFn<F>
where
    F: Fn(Vec<Transaction>, H256) + Send + Sync,
{
    fn on_transactions(&self, txs: Vec<Transaction>, peer_id: H256) {
        (self.f)(txs, peer_id)
    }

    fn on_transaction_hashes(&self, _hashes: Vec<H256>, _peer_id: H256) {
        // Default no-op for hashes
    }
}
