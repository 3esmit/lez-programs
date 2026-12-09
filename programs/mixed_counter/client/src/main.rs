//! Arguments: guest binary, deployed program header, owned private visitor, funded public tally.
use anyhow::{ensure, Context, Result};
use lee::{privacy_preserving_transaction::circuit::ProgramCatalog, program::Program, AccountId};
use wallet::{account::AccountIdWithPrivacy, AccountIdentity, FeeParams, WalletCore};

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [file, program, private, public] = args.as_slice() else {
        anyhow::bail!("expected: GUEST PROGRAM PRIVATE_VISITOR PUBLIC_TALLY");
    };
    let (program, private, public): (AccountId, AccountId, AccountId) =
        (program.parse()?, private.parse()?, public.parse()?);
    let catalog = ProgramCatalog::from([(program, Program::new(std::fs::read(file)?.into())?)]);
    let mut wallet = WalletCore::from_env()?;
    wallet.sync_to_latest_block().await?;
    let read_private = |wallet: &WalletCore<_>| -> Result<u64> {
        let account = wallet.get_account_private(private).unwrap_or_default();
        let state = account.data.actor_state(program);
        Ok(if state.is_empty() {
            0
        } else {
            u64::from_le_bytes(state.as_ref().try_into().context("invalid private tally")?)
        })
    };
    let before = read_private(&wallet)?;
    println!("Private tally before: {before}");
    wallet.set_fee_params(FeeParams {
        payer: Some(AccountIdWithPrivacy::Public(public)),
        ..FeeParams::default()
    });
    let actors = vec![
        AccountIdentity::PrivateOwned(private).select_program_actor_state(program),
        AccountIdentity::Public(public).select_program_actor_state(program),
        // Fee pricing reads the payer's native balance from its declared actor views.
        AccountIdentity::Public(public).balance(),
    ];
    let (hash, _) = wallet
        .send_privacy_preserving_tx(actors, 0, borsh::to_vec(&public)?, &catalog)
        .await?;
    println!("Submitted {hash}");
    let (_, block) = wallet.poll_transaction(hash).await?;
    wallet.sync_to_block(block).await?;
    let after = read_private(&wallet)?;
    println!("Block {block}. Private tally after: {after}");
    ensure!(
        before.checked_add(1) == Some(after),
        "private tally did not increase"
    );
    Ok(())
}
