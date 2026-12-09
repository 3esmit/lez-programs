//! A signed root counts its visits and sends one unit message to a second tally.
//! The caller chooses private execution for the first actor and public execution for the second.
use lee_core::{
    account::{AccountId, Actor},
    program::{ReceiveInput, Response},
};

lee_core::actor_entrypoint!(raw visit);

fn visit(input: &ReceiveInput) -> Response {
    let previous = if input.pre_state.is_empty() {
        0
    } else {
        u64::from_le_bytes(input.pre_state.as_ref().try_into().expect("invalid tally"))
    };
    let next = previous.checked_add(1).expect("tally overflow");
    let updated = Response::set_state(next.to_le_bytes().to_vec());

    if input.from.is_none() {
        assert!(
            input.is_authorized(),
            "visit requires the root account grant"
        );
        let counter: AccountId =
            borsh::from_slice(&input.message).expect("expected counter address");
        assert_ne!(counter, input.receiver.account_id, "expected two actors");
        let to = Actor::new(counter, input.receiver.program_account_id);
        // The public side receives no visitor count or canonical private address in the payload.
        updated.send_sync(to, &())
    } else {
        assert!(
            input.from_own_program() && input.message.is_empty(),
            "invalid increment"
        );
        updated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn increment_uses_the_receivers_current_tally() {
        let program = AccountId::new([1; 32]);
        let input = ReceiveInput {
            receiver: Actor::new(AccountId::new([2; 32]), program),
            from: Some(Actor::new(AccountId::new([3; 32]), program)),
            message: Vec::new(),
            grants: Default::default(),
            pre_state: 41_u64.to_le_bytes().to_vec().into(),
        };
        assert_eq!(
            visit(&input).post_state.expect("new tally").as_ref(),
            42_u64.to_le_bytes()
        );
    }
}
