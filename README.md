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
