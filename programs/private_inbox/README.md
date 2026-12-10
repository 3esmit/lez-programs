# Private inbox

Several producers can add positive counter deltas while the owner is offline. A public queue holds the deltas. The owner later selects the oldest one or two entries and adds their sum to a private `u64` tally in one mixed transaction.

| Request | Caller and effect |
| --- | --- |
| `Append` | A producer signs a public root call with the recipient tag, delta and target inclusion block. The queue assigns a sequence number. It holds up to four entries per tag. |
| `Process` | The owner authorizes a private root call with the tag, its opening, the ordered sequence numbers and their sum. The guest checks the tag and adds the sum. The public queue checks the same prefix at inclusion and removes it. |
| `Reclaim` | From the expiry block onward, the original producer can remove its own entry at any position. Reclaim cancels counter units. The example handles no tokens. |

The owner computes the tag with `owner_id.blinded(&opening)` and shares the tag with producers. Use a private root and a blinded sender presentation for processing. The tag is the public queue's PDA seed. Public observers can read the deltas, deadlines and batch totals. A known initial tally and complete posting and processing history can reveal the resulting tally.

A post for block `B` can settle only in that block. Retarget a missed post. Processing must settle before `B + 16`. Expiry leaves the entry in the queue until its producer reclaims it. The queue compares the sender address on both calls. The example uses public producers, whose address stays stable. An abandoned expired head can block later entries.

## Build and test

From the repository root, use the RISC Zero guest toolchain and a 3.1-compatible `r0vm`. Set `RISC0_SERVER_PATH` if the compatible server is outside your path.

```sh
cargo build -p private-inbox-methods
RISC0_DEV_MODE=1 cargo test -p integration_tests --test private_inbox
```

The [wire types](core/src/lib.rs) define the Borsh requests and public state. The [guest](methods/guest/src/bin/private_inbox.rs) checks authority, order and block windows. The [integration test](../integration_tests/tests/private_inbox.rs) builds a proof, changes the public queue, and settles against its live state. Development mode runs the circuit with a development receipt. Unset `RISC0_DEV_MODE` to run the same test with normal proving.
