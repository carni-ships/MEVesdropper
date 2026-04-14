//! Transaction message handling for P2P
//!
//! Handles eth protocol transaction messages:
//! - Transactions (0x02)
//! - NewPooledTransactionHashes (0x08)
//! - GetPooledTransactions (0x09)
//! - PooledTransactions (0x0a)

use mevesdropper_types::H256;
use crate::handler::TransactionBytes;

/// Transaction message types for RLPx
pub enum TransactionMessage {
    /// Full transactions broadcast (0x02)
    Transactions(Vec<TransactionBytes>),
    /// Transaction hash announcement (0x08)
    NewPooledTransactionHashes(Vec<H256>),
    /// Request full transactions (0x09)
    GetPooledTransactions(Vec<H256>),
    /// Full transactions response (0x0a)
    PooledTransactions(Vec<TransactionBytes>),
}

impl TransactionMessage {
    /// Get the message code
    pub fn code(&self) -> u8 {
        match self {
            TransactionMessage::Transactions(_) => 0x02,
            TransactionMessage::NewPooledTransactionHashes(_) => 0x08,
            TransactionMessage::GetPooledTransactions(_) => 0x09,
            TransactionMessage::PooledTransactions(_) => 0x0a,
        }
    }
}
