# zgame_aleo

The proposed trust-boundary migration that removes production dependence on
transaction replay is documented in
[`docs/TRUST_MODEL_NO_TRANSACTION_REPLAY.md`](docs/TRUST_MODEL_NO_TRANSACTION_REPLAY.md).

An Aleo-native implementation of incremental poker state proofs and bounded
asynchronous finality.

The authoritative pipeline is:

```text
Aleo-native tentative state
  -> relation-specific incremental witness
  -> durable bounded asynchronous Varuna proving
  -> ordered Aleo transaction
  -> exact transaction and table_head reconciliation
  -> confirmed state
```

Product gameplay now starts in `aleo-game`: its table state is the exact
`BettingGlobal` / `SeatOpening` / lifecycle opening consumed by the relations.
There is no `poker_l1::TexasPokerTable` compatibility projection. The
`aleo-service` crate packages those native transitions into durable coordinator
payloads and tentative-state artifacts.
`aleo-prover` now owns the migrated fixed-key worker core: it loads
manifest-authenticated PK artifacts, decodes the native witness codecs, builds
the relation assignment, and emits the exact parent/overlay Varuna proof bytes.
The server can run those workers on dedicated OS threads against the durable
coordinator repository; proving happens outside the coordinator lock and every
result is committed through the persisted lease fence. `/api/aleo/proving`
reports each configured worker's state, completed jobs and last error.
The server persists its Aleo-native `Betting` / `Reveal` / `Ready` /
`Terminal` phase snapshots under `ZGAME_ALEO_DATA_DIR/game/`. On restart it
reconciles those snapshots against the coordinator's authenticated tentative
head and restores the exact relation-produced state artifact; no legacy
`proving_service` state schema or host-game mapping is loaded.

For normal product play, set `ZGAME_ALEO_GAMEPLAY_MODE=server` (the default).
In this mode wallet authentication remains enforced, while the browser uses
`POST /api/aleo/tables/:table_id/actions/server` for check/call/bet/raise/fold.
Those actions do not request another wallet signature, build an Aleo action
statement, start a proof job, admit coordinator work, or call Aleo RPC. Street
transitions and hand resolution run in the durable server state machine. Table
genesis/buy-in remains the chain boundary: `POST /api/aleo/tables` accepts a
uniform `buy_in` (default `100`, minimum one big blind), records the same
three-seat chip pool in the Aleo genesis call, and initializes the server
stacks from that amount. The final settlement receipt commits the table, hand,
payouts, and buy-in. For the public-credit Testnet product path, a player first
creates a short-lived wallet-authenticated seat reservation, then their Aleo
wallet executes `credits.aleo/transfer_public` to the configured server
operator. The backend waits for canonical finality and verifies the
transaction's public-fee payer, recipient, and exact microcredit amount before
it credits a seat; each transaction ID is durable and can fund exactly one
seat. On cash-out the operator sends the player's remaining stack back through
`credits.aleo/transfer_public`. This is transparent operator custody, not a
trustless contract escrow; a private-record custody program remains a separate
future deployment.
The original proof pipeline is available explicitly with
`ZGAME_ALEO_GAMEPLAY_MODE=proof` for protocol/deployment validation.
Server mode submits one settlement-only receipt for each completed hand through
the configured Leo executor (`ZGAME_ALEO_SETTLEMENT_PRIVATE_KEY`) to
`zgame_poker_settlement_v1.aleo/settle_v1`. The endpoint
`/api/aleo/tables/:table_id/settlement` reports `pending`, `submitted`,
`confirmed`, or `failed`; it never labels an off-chain record as settled. A
`pending` or `failed` record without a transaction ID can be retried through
`POST /api/aleo/tables/:table_id/settlement/retry`; submitted transaction IDs
are never regenerated. Terminal actions return after the local next-hand state
is persisted; Leo/RPC settlement submission runs in the background, so
`pending` means that submission is queued or in progress. Deploy and initialize
`crates/aleo-varuna/leo/zgame_poker_settlement_v1.aleo` before enabling this
executor. `/actions/timeout` folds a stalled turn after
`ZGAME_ALEO_SERVER_TURN_TIMEOUT_SECONDS` and follows the same final receipt
path. With a `ZGAME_ALEO_DATA_DIR`, server mode uses atomic snapshot replacement
without a disk `fsync` on every action for lower latency; set
`ZGAME_ALEO_SYNC_PERSIST=1` when strict per-action durability is required.

`GET /api/aleo/tables` is the authenticated poker-lobby feed. It returns every
table created and retained by this server, ordered by current activity, using
the same public response shape as a direct table lookup. Set
`ZGAME_ALEO_DATA_DIR` in production so the lobby survives a backend restart;
the API never publishes deck order or hole cards.

The public product surfaces are split by responsibility:

- `aleo-mental-poker` is the shared Aleo-native BLS12-377 browser/service
  protocol implementation.
- The browser frontend lives in the sibling `/Users/mac/projects/zgame_web`
  repository and is deployed from its `dist/` directory. This repository no
  longer contains a deployable web application.
- `zgame-aleo-server` exposes one-time Aleo wallet challenge/session endpoints.

Build and verify these surfaces with:

```bash
cargo test --workspace
cd /Users/mac/projects/zgame_web && pnpm install --frozen-lockfile && pnpm build
```

The browser wallet/WASM smoke flow has been verified locally with two isolated
mock wallet identities. The Rust product core now executes a direct Aleo-native
happy path from preflop through flop/turn/river, ShowdownReady, terminal
settlement, and NextHand; each boundary has a durable witness/state codec,
service admission builder, and fixed-key prover dispatch. The production worker
loop and deployment manifest CLI now live here as well. This is not yet
evidence of a complete Testnet poker hand: product action routes, custody
submission, and finalized Aleo transactions still need to be exercised against
a deployed program before
Testnet completion can be claimed.

Deployment-only key generation now creates its canonical Aleo-native payload
sidecars directly from the authoritative `aleo-game` state machine. It writes
payloads and keys into brand-new directories, so the online server never loads
the universal SRS or replaces a fixed key:

```bash
cargo run -p aleo-deployment --bin deployment_programs -- \
  /secure/new-program-bundle
cargo run -p aleo-prover --features keygen-fixtures --bin native_key_tool -- \
  fixtures /secure/new-payload-directory
cargo run -p aleo-prover --bin native_key_tool -- \
  generate /secure/new-key-directory /secure/new-payload-directory/*.borsh
cargo run -p aleo-deployment --bin deployment_manifest -- \
  /secure/new-key-directory /secure/deployment.borsh product
cargo run -p aleo-deployment --bin deployment_bootstrap -- \
  /secure/deployment.borsh /secure/new-key-directory /secure/bootstrap-plan.txt
```

`deployment_programs` exports the four canonical Aleo instruction programs in
their required deployment order (state, betting, round, settlement), validates
the program IDs/import graph with snarkVM, and writes their authenticated
digests. The verifier programs are split so each stays below the Testnet
2,097,152-variable deployment limit.
These are AVM `.aleo` artifacts, not a synthetic Leo source translation. The
deployment manifest commits the same canonical program digests, so a manifest
cannot authenticate a different state kernel or verifier wrapper under the same
program names.

The output is also a Leo 4.4 deployment package. The helper program exists only
to make Leo load the four local AVM dependencies and must always be skipped:

```bash
./scripts/verify-deployment-package.sh
leo build --path /secure/new-program-bundle --network testnet
leo deploy --path /secure/new-program-bundle \
  --skip zgame_deploy_helper_v1 \
  --network testnet \
  --endpoint "$ZGAME_ALEO_RPC_URL" \
  --private-key "$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY" \
  --save /secure/new-deployment-transactions \
  --yes
```

Omit `--broadcast` first so the four exact deployment transactions can be
inspected and persisted. Re-run with `--broadcast` only after checking the fee,
program digests and deployment order.

The manifest command prints the exact artifact digest required by
`ZGAME_ALEO_DEPLOYMENT_DIGEST`. `product` is the default and contains the 14
relations actually hosted by the current worker. The generated bootstrap plan
contains the exact 673-byte VK arrays, Testnet initialization calls, derived
verifier-program addresses, per-relation state bindings, expected mapping checks,
and server environment values. Configure only the relations hosted by the
process in `ZGAME_ALEO_PROVER_RELATIONS`; each configured relation owns a
long-lived thread and decoded proving key. `BettingTimeoutContinue` and
`BettingTimeoutTerminal` remain protocol-reserved and are deliberately absent
until the product has an authenticated finalized-height timeout route.

This workspace intentionally has no dependency on zchain, Stwo,
`poker_texas_air`, or `poker_l1`; they are outside the product, proof, and
finality model.

The first extracted crate, `aleo-finality`, owns the protocol-independent
bounded asynchronous state machine. Circuit and transaction adapters are
layered around it rather than embedded into it.

The current Aleo-native relation set contains independently keyed Check, Call,
Raise, Bet, Fold, uncontested-fold terminal, `Check × RoundAdvance`,
`Call × RoundAdvance`, single-runout and run-it-twice
ShowdownReady, terminal settlement and NextHand relations. NextHand now commits
a complete private 52-card permutation before betting begins. Both
ShowdownReady variants are bounded asynchronous transitions that derive every
hole card and complete board material from that precommitted deck; their
corresponding ShowdownTerminal relations remain confirmed-only. The RIT
relations commit the shared board prefix once, derive the second-board suffix
from the remaining deck, split every net side-pot layer deterministically across
the two boards, and merge both board payouts into one custody settlement.
RoundAdvance
verifies a second independently keyed overlay proof and commits both effects in
one Aleo future. The durable coordinator authenticates a typed relation envelope
before dispatching work, persists proof and exact signed-transaction sidecars,
submits per table in confirmed-head order, and reconciles transaction inclusion
and the complete `table_head` mapping at one finalized Aleo height.

Production finality observation is provided by `aleo-runtime` over an injected,
already synchronized snarkVM ledger with history enabled. It locates the exact
submitted transaction in its canonical block, enforces a configured nonzero
confirmation depth, distinguishes accepted, rejected and aborted execution,
checks the transaction's exact `table_head[table_id]` finalize operation, and
decodes that key's plaintext value from the same historical height. Block hash,
state root, confirmation depth and terminal execution status are persisted with
the proof job. The adapter deliberately cannot combine transaction inclusion
with a latest-state mapping query.

The speculative window is also an exact persisted runtime configuration rather
than an environment-only override. A new deployment can use a strict window of
one transition per table and later move to the bounded responsive window of two
only after all unresolved jobs have drained; restart with a mismatched profile
is rejected.

Prover output is a versioned, relation-bound artifact rather than opaque bytes.
Ordinary relations contain one parent proof; `Check × RoundAdvance` contains an
independently keyed parent and overlay proof. Transaction preparation consumes
the authenticated deployment ABI and emits a transport-independent exact Aleo
execution request before signing. The manifest binds the argument order
(`statement`, `proof`, optional overlay pair, optional actor signature and actor
address). For actor-bound relations, the player signs the complete Leo parent
statement once when the action is admitted. Admission verifies that signature
with the concrete Aleo network adapter before consuming prover capacity. The
background executor may then use its own account to generate and pay for the
outer Aleo execution while the betting wrapper repeats `sign.verify` on-chain;
the executor cannot change the relation, amount, roots, sequence, transition or
nullifier. ShowdownReady and its run-it-twice variant contain no actor public
input and are therefore permissionless proof-driven relations with zero
authority, not synthetic ActorSigner actions.

`aleo-runtime` is the concrete snarkVM 4.7.3 signing boundary. It accepts an
already synchronized VM, an executor private key, explicit public/private fee
policy and RNG, converts the authenticated request into exact snarkVM values,
and calls `VM::execute`. The executor key is intentionally independent of the
one-shot player authorization embedded in actor-bound payloads. That call
generates the outer Aleo execution proof and is intentionally excluded from
normal tests; VM/storage initialization and RPC selection remain deployment
responsibilities rather than hidden coordinator side effects.

For hosts that do not embed a synchronized VM, `aleo-runtime` also provides a
durable Leo CLI path. Leo generates the exact signed transaction JSON without
broadcasting it; the coordinator persists that JSON in its outbox before an
Explorer broadcaster sends it. Restart retries reuse the same transaction
bytes, while the Explorer observer checks canonical block inclusion,
confirmation depth, the exact deployed program/function, the block state root,
and the complete resulting `table_head`. This keeps the browser responsive:
the wallet signs the action statement once, Varuna and the outer Aleo execution
proof run in backend workers, and the UI follows accepted → proving → prepared
→ submitted → finalized asynchronously.

Terminal settlement remains a separate relation family. It must bind terminal
economics, overlay closure or READY-showdown material, custody output and the
reset projection; it is not represented by a permissive branch in a Continue
or RoundAdvance circuit.

`aleo-deployment` is the authenticated production boundary between Rust,
pre-generated Varuna keys and the deployed Leo programs. A deployment manifest
binds every relation to its circuit ID, public-input ABI, Leo function and VK
mapping, effect and authority policy, bounded-async or confirmed-only policy,
and the exact PK/VK artifact digests. Coordinator admission, worker dispatch and
transaction preparation all reject payloads that differ from this registry.
Normal tests use small fixture key bytes only to exercise digest validation;
they never generate an SRS, PK, proof, or deployment transaction.
