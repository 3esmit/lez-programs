//! Borsh interface shared by the inbox guest and its callers.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::{AccountId, Actor},
    program::PdaSeed,
};

pub const MAX_PENDING: usize = 4;
pub const MAX_BATCH: usize = 2;
pub const LIFETIME_BLOCKS: u64 = 16;

/// The owner selects exact entries, including their order, and the delta to add.
#[derive(BorshSerialize, BorshDeserialize)]
pub struct Batch {
    pub sequences: Vec<u64>,
    pub total: u64,
}

#[derive(BorshSerialize, BorshDeserialize)]
pub enum Request {
    Append {
        tag: AccountId,
        delta: u64,
        at_block: u64,
    },
    Process {
        tag: AccountId,
        opening: [u8; 32],
        batch: Batch,
    },
    Reclaim {
        tag: AccountId,
        sequence: u64,
    },
}

#[derive(Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Entry {
    pub sequence: u64,
    pub producer: AccountId,
    pub delta: u64,
    /// First inclusion block in which the producer can reclaim this entry.
    pub expires_at: u64,
}

#[derive(Default, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Inbox {
    pub next_sequence: u64,
    pub pending: Vec<Entry>,
}

impl Inbox {
    #[must_use]
    pub fn head(&self) -> u64 {
        self.pending
            .first()
            .map_or(self.next_sequence, |entry| entry.sequence)
    }

    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }
}

#[must_use]
pub fn queue_seed(tag: AccountId) -> PdaSeed {
    PdaSeed::new(tag.into_value())
}

#[must_use]
pub fn queue_actor(program: AccountId, tag: AccountId) -> Actor {
    Actor::new(
        AccountId::for_public_pda(&program, &queue_seed(tag)),
        program,
    )
}
