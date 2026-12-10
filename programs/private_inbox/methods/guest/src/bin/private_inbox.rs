//! Signed producers post counter deltas. An authorized owner settles a FIFO prefix.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::AccountId,
    program::{BlockValidityWindow, ReceiveInput, Response, SyncMessage},
};
use private_inbox_core::{
    queue_actor, queue_seed, Batch, Entry, Inbox, Request, LIFETIME_BLOCKS, MAX_BATCH, MAX_PENDING,
};

lee_core::actor_entrypoint!(raw receive);

/// These calls can only come from this guest's authorized root handler.
#[derive(BorshSerialize, BorshDeserialize)]
enum QueueCall {
    Append { delta: u64, at_block: u64 },
    Consume(Batch),
    Reclaim { sequence: u64 },
}

fn receive(input: &ReceiveInput) -> Response {
    match input.from {
        None => root(input),
        Some(from) => {
            assert!(
                input.from_own_program() && input.is_authorized(),
                "queue requires an inbox call with its PDA grant"
            );
            let mut inbox = if input.pre_state.is_empty() {
                Inbox::default()
            } else {
                borsh::from_slice(&input.pre_state).expect("invalid inbox state")
            };
            let window = match borsh::from_slice(&input.message).expect("invalid queue call") {
                QueueCall::Append { delta, at_block } => {
                    append(&mut inbox, from.account_id, delta, at_block)
                }
                QueueCall::Consume(batch) => consume(&mut inbox, &batch),
                QueueCall::Reclaim { sequence } => reclaim(&mut inbox, from.account_id, sequence),
            };
            Response::set_state(borsh::to_vec(&inbox).expect("inbox must encode"))
                .block_window(window)
        }
    }
}

fn root(input: &ReceiveInput) -> Response {
    assert!(
        input.is_authorized(),
        "inbox request requires the root account grant"
    );
    let (tag, call, response) =
        match borsh::from_slice(&input.message).expect("invalid inbox request") {
            Request::Append {
                tag,
                delta,
                at_block,
            } => (
                tag,
                QueueCall::Append { delta, at_block },
                Response::keep_state(),
            ),
            Request::Reclaim { tag, sequence } => {
                (tag, QueueCall::Reclaim { sequence }, Response::keep_state())
            }
            Request::Process {
                tag,
                opening,
                batch,
            } => {
                assert_eq!(
                    input.receiver.account_id.blinded(&opening),
                    tag,
                    "recipient tag mismatch"
                );
                assert!(
                    (1..=MAX_BATCH).contains(&batch.sequences.len()),
                    "invalid batch size"
                );
                let previous = if input.pre_state.is_empty() {
                    0_u64
                } else {
                    borsh::from_slice(&input.pre_state).expect("invalid private tally")
                };
                let next = previous
                    .checked_add(batch.total)
                    .expect("private tally overflow");
                (
                    tag,
                    QueueCall::Consume(batch),
                    Response::set_state(next.to_le_bytes().to_vec()),
                )
            }
        };
    // The PDA seed exposes the tag. A private Process keeps the opening in its root payload.
    let queue = queue_actor(input.receiver.program_account_id, tag);
    response.send(SyncMessage::new(queue, &call).with_pda_seeds([queue_seed(tag)]))
}

fn append(
    inbox: &mut Inbox,
    producer: AccountId,
    delta: u64,
    at_block: u64,
) -> BlockValidityWindow {
    assert!(delta > 0, "delta must be positive");
    assert!(inbox.pending_count() < MAX_PENDING, "inbox full");
    let entry = Entry {
        sequence: inbox.next_sequence,
        producer,
        delta,
        expires_at: at_block
            .checked_add(LIFETIME_BLOCKS)
            .expect("expiry overflow"),
    };
    inbox.next_sequence = inbox
        .next_sequence
        .checked_add(1)
        .expect("sequence exhausted");
    inbox.pending.push(entry);
    // Settlement checks the claimed append height against the actual inclusion block.
    let end = at_block.checked_add(1).expect("block window overflow");
    (at_block..end).try_into().expect("one-block window")
}

fn consume(inbox: &mut Inbox, batch: &Batch) -> BlockValidityWindow {
    let count = batch.sequences.len();
    let prefix = inbox
        .pending
        .get(..count)
        .expect("batch exceeds pending count");
    assert!(
        prefix
            .iter()
            .map(|entry| entry.sequence)
            .eq(batch.sequences.iter().copied()),
        "batch must match the oldest entries"
    );
    let total = prefix
        .iter()
        .try_fold(0_u64, |sum, entry| sum.checked_add(entry.delta))
        .expect("batch total overflow");
    assert_eq!(total, batch.total, "batch total mismatch");
    let expiry = prefix
        .iter()
        .map(|entry| entry.expires_at)
        .min()
        .expect("empty batch");
    inbox.pending.drain(..count);
    (..expiry).into()
}

fn reclaim(inbox: &mut Inbox, producer: AccountId, sequence: u64) -> BlockValidityWindow {
    let entry = inbox
        .pending
        .iter()
        .find(|entry| entry.sequence == sequence)
        .expect("entry is not pending");
    assert_eq!(entry.producer, producer, "only the producer can reclaim");
    let expiry = entry.expires_at;
    inbox.pending.retain(|entry| entry.sequence != sequence);
    (expiry..).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "sequence exhausted")]
    fn an_exhausted_cursor_cannot_reuse_a_sequence() {
        let mut inbox = Inbox {
            next_sequence: u64::MAX,
            ..Inbox::default()
        };
        append(&mut inbox, AccountId::new([1; 32]), 1, 10);
    }

    #[test]
    #[should_panic(expected = "batch total overflow")]
    fn the_queue_refuses_a_wrapped_total() {
        let mut inbox = Inbox::default();
        let producer = AccountId::new([1; 32]);
        append(&mut inbox, producer, u64::MAX, 10);
        append(&mut inbox, producer, 1, 10);
        consume(
            &mut inbox,
            &Batch {
                sequences: vec![0, 1],
                total: 0,
            },
        );
    }
}
