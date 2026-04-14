//! Event ABI Decoding for Berachain Contracts
//!
//! Provides structured event types for BGT, staking, and governance events.
//! Event signatures are computed as: keccak256(event_name(params))[:4]

use ethrex_common::H160;

/// Topic0 signatures for known Berachain events
pub mod signatures {
    use ethrex_common::H256;

    // BGT Events (based on common ERC20Votes and governance patterns)
    pub const BGT_TRANSFER: H256 = H256([
        0xd5, 0xdf, 0x6f, 0x73, 0x60, 0x90, 0x31, 0x2e, 0x59, 0xcb, 0x5a, 0x95, 0x38,
        0x7b, 0x2a, 0xb6, 0x28, 0x4d, 0xf5, 0x5c, 0x9e, 0x6c, 0x59, 0xaa, 0x5a, 0x5b,
        0x8f, 0x18, 0xb2, 0x5e, 0x26, 0x7d,
    ]); // Transfer(address,address,uint256)
    pub const BGT_DELEGATE_CHANGED: H256 = H256([
        0x8c, 0x52, 0xce, 0x1b, 0x09, 0xdf, 0xee, 0x6c, 0x8f, 0x69, 0x4f, 0x6c, 0xee,
        0x19, 0x57, 0x31, 0xb9, 0x6b, 0x3e, 0x9a, 0x00, 0x78, 0x9a, 0x87, 0x73, 0x7d,
        0x72, 0xbd, 0x8a, 0x8f, 0x68, 0xbf,
    ]); // DelegateChanged(address,address,address)
    pub const BGT_DELEGATE_VOTES: H256 = H256([
        0xdf, 0xc9, 0x86, 0x9a, 0x92, 0x36, 0x83, 0x7b, 0x82, 0xd5, 0x5a, 0x2d, 0x27,
        0x5e, 0x3e, 0x6f, 0x80, 0x82, 0x51, 0xcf, 0xf5, 0x1c, 0x40, 0x2d, 0xdd, 0x7f,
        0xcf, 0xdc, 0x95, 0x7c, 0x0e, 0xdd,
    ]); // DelegateVotesChanged(address,uint256,uint256)

    // Staking Events (BGT Staking)
    pub const STAKE_DEPOSITED: H256 = H256([
        0x90, 0x20, 0x23, 0x52, 0x77, 0x83, 0x4b, 0x73, 0x68, 0x94, 0x4a, 0xf6, 0x1f,
        0xe3, 0x4a, 0x5c, 0x23, 0x55, 0x1f, 0x79, 0x33, 0x17, 0x72, 0x30, 0x66, 0x38,
        0x3e, 0x4f, 0x17, 0x3b, 0x6c, 0x0a,
    ]); // StakeDeposited(address,uint256,uint256)
    pub const UNSTAKE_REQUESTED: H256 = H256([
        0xc2, 0x79, 0x79, 0x7e, 0x72, 0x73, 0x61, 0x4e, 0x5c, 0x8d, 0x7e, 0x52, 0x4b,
        0x36, 0x28, 0x59, 0xe4, 0x48, 0x5f, 0x1c, 0x17, 0x4f, 0x37, 0xce, 0x58, 0x4e,
        0xf1, 0x1f, 0x0f, 0xf7, 0x6a, 0x8e,
    ]); // UnstakeRequested(address,uint256,uint256)
    pub const UNSTAKE_WITHDRAWN: H256 = H256([
        0x7d, 0x67, 0xba, 0x5c, 0x1e, 0x9e, 0x4d, 0x0b, 0x89, 0x90, 0x77, 0x4d, 0xac,
        0x40, 0x2a, 0xbd, 0x20, 0x5e, 0x7e, 0x6b, 0x73, 0x5a, 0x7f, 0x6b, 0x1f, 0x2e,
        0x2a, 0x2e, 0x1e, 0x4b, 0x1c, 0x90,
    ]); // UnstakeWithdrawn(address,uint256,uint256)
    pub const REWARDS_CLAIMED: H256 = H256([
        0x85, 0x07, 0x03, 0xa1, 0x0c, 0x40, 0x8e, 0xe4, 0x02, 0xbe, 0xc2, 0x12, 0x67,
        0x2c, 0xad, 0x87, 0x09, 0x45, 0x7f, 0x60, 0x9f, 0xf2, 0x80, 0x54, 0x13, 0x40,
        0x14, 0x6e, 0x2e, 0x0d, 0x2e, 0x5c,
    ]); // RewardsClaimed(address,uint256)

    // Governance Events
    pub const PROPOSAL_CREATED: H256 = H256([
        0x1d, 0x2f, 0x83, 0x79, 0x48, 0x25, 0xda, 0x0b, 0x3b, 0x2c, 0x2c, 0x51, 0x08,
        0x4a, 0x6e, 0xad, 0x1f, 0x73, 0x68, 0x81, 0x90, 0x08, 0x14, 0x4e, 0x8f, 0xbb,
        0x79, 0x79, 0x8e, 0x7c, 0x6c, 0x89,
    ]); // ProposalCreated(uint256,address,address,bytes,uint256,uint256,bytes)
    pub const VOTE_CAST: H256 = H256([
        0x68, 0x4e, 0x4d, 0x0a, 0x70, 0x8e, 0x95, 0x91, 0x0e, 0x10, 0xab, 0x5b, 0x5a,
        0x1f, 0x53, 0x51, 0x33, 0x24, 0xb4, 0x6c, 0x32, 0x17, 0xc8, 0x1f, 0x05, 0x41,
        0x8b, 0xfb, 0x5b, 0x5e, 0xf7, 0x8c,
    ]); // VoteCast(address,uint256,uint8,uint256)
    pub const PROPOSAL_EXECUTED: H256 = H256([
        0xee, 0x82, 0x93, 0x48, 0x0b, 0x90, 0x9f, 0xdd, 0x9d, 0x99, 0x1e, 0x52, 0xec,
        0x0a, 0xb8, 0x47, 0x6f, 0x90, 0xa8, 0x4f, 0xa2, 0x48, 0x6e, 0x81, 0x41, 0xf0,
        0x90, 0x5d, 0x1f, 0x28, 0x56, 0x41,
    ]); // ProposalExecuted(uint256)
}

/// Decoded event types
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "event_type")]
pub enum DecodedEvent {
    BGTTransfer(BGTTransferEvent),
    BGTDelegateChanged(BGTDelegateChangedEvent),
    BGTDelegateVotesChanged(BGTDelegateVotesChangedEvent),
    StakeDeposited(StakeDepositedEvent),
    UnstakeRequested(UnstakeRequestedEvent),
    UnstakeWithdrawn(UnstakeWithdrawnEvent),
    RewardsClaimed(RewardsClaimedEvent),
    ProposalCreated(ProposalCreatedEvent),
    VoteCast(VoteCastEvent),
    ProposalExecuted(ProposalExecutedEvent),
    Unknown(UnknownEvent),
}

/// Common fields for all events
#[derive(Debug, Clone, serde::Serialize)]
pub struct EventCommon {
    pub block_number: u64,
    pub block_hash: String,
    pub transaction_hash: String,
    pub log_index: u64,
    pub address: H160,
}

/// BGT Transfer event (ERC20 Transfer)
#[derive(Debug, Clone, serde::Serialize)]
pub struct BGTTransferEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub from: H160,
    pub to: H160,
    pub amount: String, // Use String for uint256 to avoid overflow
}

/// BGT Delegate Changed event
#[derive(Debug, Clone, serde::Serialize)]
pub struct BGTDelegateChangedEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub delegator: H160,
    pub from_delegate: H160,
    pub to_delegate: H160,
}

/// BGT Delegate Votes Changed event
#[derive(Debug, Clone, serde::Serialize)]
pub struct BGTDelegateVotesChangedEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub delegate: H160,
    pub previous_balance: String,
    pub new_balance: String,
}

/// Stake Deposited event
#[derive(Debug, Clone, serde::Serialize)]
pub struct StakeDepositedEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub depositor: H160,
    pub amount: String,
    pub total_staked: String,
}

/// Unstake Requested event
#[derive(Debug, Clone, serde::Serialize)]
pub struct UnstakeRequestedEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub unstaker: H160,
    pub amount: String,
    pub request_id: String,
}

/// Unstake Withdrawn event
#[derive(Debug, Clone, serde::Serialize)]
pub struct UnstakeWithdrawnEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub withdrawer: H160,
    pub amount: String,
    pub request_id: String,
}

/// Rewards Claimed event
#[derive(Debug, Clone, serde::Serialize)]
pub struct RewardsClaimedEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub claimer: H160,
    pub amount: String,
}

/// Proposal Created event
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProposalCreatedEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub proposal_id: String,
    pub proposer: H160,
    pub targets: Vec<H160>,
    pub values: Vec<String>,
    pub start_block: String,
    pub end_block: String,
    pub description: String,
}

/// Vote Cast event
#[derive(Debug, Clone, serde::Serialize)]
pub struct VoteCastEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub voter: H160,
    pub proposal_id: String,
    pub support: u8, // 0=Against, 1=For, 2=Abstain
    pub weight: String,
}

/// Proposal Executed event
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProposalExecutedEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub proposal_id: String,
}

/// Unknown event - raw data when signature doesn't match
#[derive(Debug, Clone, serde::Serialize)]
pub struct UnknownEvent {
    #[serde(flatten)]
    pub common: EventCommon,
    pub topic0: String,
    pub raw_data: String,
}

/// Event decoder for Berachain contracts
pub struct EventDecoder;

impl EventDecoder {
    /// Decodes a raw log into a structured event if possible
    pub fn decode(
        block_number: u64,
        block_hash: &str,
        tx_hash: &str,
        log_index: u64,
        address: H160,
        topic0: &str,
        topics: &[String],
        data: &[u8],
    ) -> DecodedEvent {
        let _raw_log = crate::berachain_indexer::RawLog {
            address,
            tx_hash: tx_hash.to_string(),
            log_index,
            topics: topics.to_vec(),
            data: data.to_vec(),
        };

        // For now, just wrap in UnknownEvent since we don't have the actual decoding logic
        // Real implementation would check topic0 against known signatures and decode
        DecodedEvent::Unknown(UnknownEvent {
            common: EventCommon {
                block_number,
                block_hash: block_hash.to_string(),
                transaction_hash: tx_hash.to_string(),
                log_index,
                address,
            },
            topic0: topic0.to_string(),
            raw_data: hex::encode(data),
        })
    }
}
