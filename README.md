# zgame_aleo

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

This workspace intentionally has no dependency on zchain, Stwo,
`poker_texas_air`, or `poker_l1`. A future zchain integration must consume the
public Aleo boundary instead of becoming part of the proof or finality trust
model.

The first extracted crate, `aleo-finality`, owns the protocol-independent
bounded asynchronous state machine. Circuit and transaction adapters are
layered around it rather than embedded into it.

The current Aleo-native relation set contains independently keyed Check, Call,
Raise, Bet, Fold, `Check × RoundAdvance`, single-runout and run-it-twice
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
