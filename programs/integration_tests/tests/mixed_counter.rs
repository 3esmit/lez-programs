//! Set MIXED_COUNTER_GUEST to test the same packaged image used for deployment.
use integration_tests::{
    deploy, key,
    private::{PrivateAccount, PrivateCall},
};
use lee_core::account::Actor;

fn guest() -> &'static [u8] {
    match std::env::var_os("MIXED_COUNTER_GUEST") {
        Some(path) => Box::leak(
            std::fs::read(path)
                .expect("read packaged guest")
                .into_boxed_slice(),
        ),
        None => mixed_counter_methods::MIXED_COUNTER_ELF,
    }
}

#[test]
fn a_private_visit_updates_both_tallies() {
    let guest = guest();
    let (mut state, ids) = deploy(&[guest]);
    let program = ids[0];
    let public = key(4);
    let counter = Actor::new(public.account_id(), program);
    let mut visitor = PrivateAccount::new(2);
    let root = Actor::new(visitor.id(), program);

    for n in 1_u64..=2 {
        PrivateCall::to(root, &counter.account_id)
            .authorized(&visitor)
            .public(counter)
            .signer(&public)
            .blinded()
            .submit(&mut state, &[(program, guest)])
            .expect("both actors run");
        visitor.settle(&state, program, n.to_le_bytes().to_vec());
        assert_eq!(
            state
                .get_account_by_id(counter.account_id)
                .data
                .actor_state(program)
                .as_ref(),
            n.to_le_bytes()
        );
    }

    assert!(PrivateCall::to(root, &counter.account_id)
        .witnessed(&visitor)
        .public(counter)
        .blinded()
        .submit(&mut state, &[(program, guest)])
        .is_err());
    assert_eq!(
        state
            .get_account_by_id(counter.account_id)
            .data
            .actor_state(program)
            .as_ref(),
        2_u64.to_le_bytes()
    );
}
