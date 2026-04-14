//! Transaction handler trait for mevesdropper-p2p

use mevesdropper_types::H256;

/// Raw transaction bytes for P2P transfer
/// Parsing is done by the handler
pub type TransactionBytes = Vec<u8>;

/// Handler trait for receiving transactions via P2P
pub trait TransactionHandler: Send + Sync {
    /// Called when transactions are received
    fn on_transactions(&self, txs: Vec<TransactionBytes>, peer_id: H256);

    /// Called when transaction hashes are announced (before full transactions)
    fn on_transaction_hashes(&self, hashes: Vec<H256>, peer_id: H256);
}

/// Simple function-based handler adapter
pub struct TransactionHandlerFn<F> {
    f: F,
}

impl<F> TransactionHandlerFn<F>
where
    F: Fn(Vec<TransactionBytes>, H256) + Send + Sync,
{
    pub fn new(f: F) -> Self {
        Self { f }
    }
}

impl<F> TransactionHandler for TransactionHandlerFn<F>
where
    F: Fn(Vec<TransactionBytes>, H256) + Send + Sync,
{
    fn on_transactions(&self, txs: Vec<TransactionBytes>, peer_id: H256) {
        (self.f)(txs, peer_id)
    }

    fn on_transaction_hashes(&self, _hashes: Vec<H256>, _peer_id: H256) {
        // Default no-op for hashes
    }
}
