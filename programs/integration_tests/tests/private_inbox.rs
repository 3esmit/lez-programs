//! Public posts and owner-proven batches settle at independently chosen inclusion heights.

use integration_tests::{
    deploy, key,
    private::{PrivateAccount, PrivateCall},
    submit_at, TestSigner,
};
use lee::{error::LeeError, PrivacyPreservingTransaction, V03State};
use lee_core::account::{AccountId, Actor};
use private_inbox_core::{queue_actor, Batch, Inbox, Request};
use private_inbox_methods::PRIVATE_INBOX_ELF;

const OPENING: [u8; 32] = [31; 32];

struct Chain {
    state: V03State,
    program: AccountId,
    tag: AccountId,
}

impl Chain {
    fn new(owner: &PrivateAccount) -> Self {
        let (state, programs) = deploy(&[PRIVATE_INBOX_ELF]);
        let [program] = programs[..] else {
            panic!("expected one program")
        };
        Self {
            state,
            program,
            tag: owner.id().blinded(&OPENING),
        }
    }

    fn inbox(&self) -> Inbox {
        let queue = queue_actor(self.program, self.tag);
        let account = self.state.get_account_by_id(queue.account_id);
        borsh::from_slice(account.data.actor_state(self.program)).expect("public inbox decodes")
    }

    fn producer_call(
        &mut self,
        producer: &TestSigner,
        tag: AccountId,
        request: &Request,
        block: u64,
    ) -> Result<(), LeeError> {
        let root = Actor::new(producer.account_id(), self.program);
        let queue = queue_actor(self.program, tag);
        submit_at(
            &mut self.state,
            root,
            &[root, queue],
            &[producer],
            request,
            block,
        )
        .map(drop)
    }

    fn append(&mut self, producer: &TestSigner, delta: u64, block: u64) -> Result<(), LeeError> {
        self.producer_call(
            producer,
            self.tag,
            &Request::Append {
                tag: self.tag,
                delta,
                at_block: block,
            },
            block,
        )
    }

    fn reclaim(
        &mut self,
        producer: &TestSigner,
        sequence: u64,
        block: u64,
    ) -> Result<(), LeeError> {
        self.producer_call(
            producer,
            self.tag,
            &Request::Reclaim {
                tag: self.tag,
                sequence,
            },
            block,
        )
    }

    fn batch<'a>(
        &self,
        account: &'a PrivateAccount,
        sequences: &[u64],
        total: u64,
    ) -> PrivateCall<'a> {
        let request = Request::Process {
            tag: self.tag,
            opening: OPENING,
            batch: Batch {
                sequences: sequences.to_vec(),
                total,
            },
        };
        PrivateCall::to(Actor::new(account.id(), self.program), &request)
            .public(queue_actor(self.program, self.tag))
            .blinded()
    }

    fn prove(&self, call: PrivateCall<'_>) -> Result<PrivacyPreservingTransaction, LeeError> {
        call.prove(&self.state, &[(self.program, PRIVATE_INBOX_ELF)])
    }

    fn settle(&mut self, tx: &PrivacyPreservingTransaction, block: u64) -> Result<(), LeeError> {
        self.state
            .transition_from_privacy_preserving_transaction(tx, block, 0)
    }
}

fn refused<T>(result: Result<T, LeeError>, reason: &str) {
    let Err(error) = result else {
        panic!("expected refusal: {reason}")
    };
    assert!(
        format!("{error:?}").contains(reason),
        "expected {reason:?}, got {error:?}"
    );
}

#[test]
fn owner_settles_two_batches_after_independent_appends() {
    let mut owner = PrivateAccount::new(21);
    let mut chain = Chain::new(&owner);
    let (alice, bob, carol) = (key(1), key(2), key(3));
    chain.append(&alice, 2, 20).expect("append zero");
    chain.append(&bob, 3, 21).expect("append one");

    let first = chain
        .prove(chain.batch(&owner, &[0, 1], 5).authorized(&owner))
        .expect("prove first batch");
    // A proof survives later appends when its entire prefix and deadline still match.
    chain.append(&carol, 5, 22).expect("append two");
    chain.append(&alice, 7, 22).expect("append three");
    assert_eq!(chain.inbox().pending_count(), 4);
    chain.settle(&first, 23).expect("settle the proven prefix");
    owner.settle(&chain.state, chain.program, 5_u64.to_le_bytes().to_vec());
    let after_first = chain.inbox();
    assert_eq!(
        (
            after_first.head(),
            after_first.next_sequence,
            after_first.pending_count()
        ),
        (2, 4, 2)
    );

    refused(chain.settle(&first, 23), "already seen");
    refused(
        chain.prove(chain.batch(&owner, &[0, 1], 5).authorized(&owner)),
        "batch must match the oldest entries",
    );
    assert_eq!(chain.inbox(), after_first);

    let second = chain
        .prove(chain.batch(&owner, &[2, 3], 12).authorized(&owner))
        .expect("prove second batch");
    chain.settle(&second, 24).expect("settle remaining entries");
    owner.settle(&chain.state, chain.program, 17_u64.to_le_bytes().to_vec());
    let empty = chain.inbox();
    assert_eq!(
        (empty.head(), empty.next_sequence, empty.pending_count()),
        (4, 4, 0)
    );
}

#[test]
fn only_the_owner_can_apply_the_exact_bounded_prefix() {
    let owner = PrivateAccount::new(21);
    let outsider = PrivateAccount::new(22);
    let mut chain = Chain::new(&owner);
    let alice = key(1);
    for delta in [2, 3, 3] {
        chain.append(&alice, delta, 20).expect("append");
    }
    let before = chain.inbox();
    let root = chain.state.commitment_set_digest();
    refused(
        chain.prove(chain.batch(&outsider, &[0], 2).authorized(&outsider)),
        "recipient tag mismatch",
    );
    refused(
        chain.prove(chain.batch(&owner, &[0], 2).witnessed(&owner)),
        "requires the root account grant",
    );
    for (ids, total, reason) in [
        (&[][..], 0, "invalid batch size"),
        (&[0, 1, 2], 8, "invalid batch size"),
        (&[1], 3, "batch must match the oldest entries"),
        (&[0, 2], 5, "batch must match the oldest entries"),
        (&[0, 1], 6, "batch total mismatch"),
    ] {
        refused(
            chain.prove(chain.batch(&owner, ids, total).authorized(&owner)),
            reason,
        );
    }
    assert_eq!(chain.inbox(), before);
    assert_eq!(chain.state.commitment_set_digest(), root);
}

#[test]
fn a_full_inbox_still_allows_producer_reclaim_at_expiry() {
    let mut owner = PrivateAccount::new(21);
    let mut chain = Chain::new(&owner);
    let (alice, bob) = (key(1), key(2));
    chain.append(&alice, 2, 10).expect("first post");
    chain.append(&bob, 7, 10).expect("second post");
    chain.append(&alice, 13, 20).expect("third post");
    chain.append(&bob, 17, 20).expect("fourth post");
    let full = chain.inbox();
    assert_eq!(
        full.pending
            .iter()
            .map(|e| (e.sequence, e.producer, e.delta, e.expires_at))
            .collect::<Vec<_>>(),
        [
            (0, alice.account_id(), 2, 26),
            (1, bob.account_id(), 7, 26),
            (2, alice.account_id(), 13, 36),
            (3, bob.account_id(), 17, 36),
        ]
    );
    refused(chain.append(&alice, 1, 21), "inbox full");
    let other_tag = PrivateAccount::new(22).id().blinded(&OPENING);
    chain
        .producer_call(
            &alice,
            other_tag,
            &Request::Append {
                tag: other_tag,
                delta: 1,
                at_block: 21,
            },
            21,
        )
        .expect("another tag still accepts a post");
    let outstanding = chain
        .prove(chain.batch(&owner, &[0, 1], 9).authorized(&owner))
        .expect("prove before expiry");
    assert!(matches!(
        chain.reclaim(&bob, 1, 25),
        Err(LeeError::OutOfValidityWindow)
    ));
    let root = chain.state.commitment_set_digest();
    assert!(matches!(
        chain.settle(&outstanding, 26),
        Err(LeeError::OutOfValidityWindow)
    ));
    refused(
        chain.reclaim(&alice, 1, 26),
        "only the producer can reclaim",
    );
    assert_eq!(chain.inbox(), full);
    assert_eq!(chain.state.commitment_set_digest(), root);

    chain
        .reclaim(&bob, 1, 26)
        .expect("producer reclaims a middle entry");
    refused(chain.reclaim(&bob, 1, 26), "entry is not pending");
    refused(
        chain.settle(&outstanding, 26),
        "batch must match the oldest entries",
    );
    assert_eq!(chain.inbox().head(), 0);
    chain
        .append(&bob, 19, 26)
        .expect("freed slot has a new sequence");
    chain
        .reclaim(&alice, 0, 26)
        .expect("producer reclaims the expired head");
    let live = chain
        .prove(chain.batch(&owner, &[2, 3], 30).authorized(&owner))
        .expect("prove live prefix");
    chain.settle(&live, 35).expect("last block before expiry");
    owner.settle(&chain.state, chain.program, 30_u64.to_le_bytes().to_vec());
    let remaining = chain.inbox();
    assert_eq!(
        (
            remaining.head(),
            remaining.next_sequence,
            remaining.pending_count()
        ),
        (4, 5, 1)
    );
}

#[test]
fn append_requires_its_claimed_inclusion_block_and_a_positive_delta() {
    let owner = PrivateAccount::new(21);
    let mut chain = Chain::new(&owner);
    let alice = key(1);
    let request = Request::Append {
        tag: chain.tag,
        delta: 1,
        at_block: 20,
    };
    for block in [19, 21] {
        assert!(matches!(
            chain.producer_call(&alice, chain.tag, &request, block),
            Err(LeeError::OutOfValidityWindow)
        ));
    }
    refused(chain.append(&alice, 0, 21), "delta must be positive");
    refused(chain.append(&alice, 1, u64::MAX), "expiry overflow");
    chain.append(&alice, 1, 22).expect("valid first append");
    let inbox = chain.inbox();
    assert_eq!(
        (inbox.head(), inbox.next_sequence, inbox.pending_count()),
        (0, 1, 1)
    );
}
