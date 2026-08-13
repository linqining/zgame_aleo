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
Raise, Bet, Fold and `Check × RoundAdvance` relations. RoundAdvance verifies a
second independently keyed overlay proof and commits both effects in one Aleo
future. The durable coordinator authenticates a typed relation envelope before
dispatching work, persists proof and exact signed-transaction sidecars, submits
per table in confirmed-head order, and reconciles transaction inclusion and the
complete `table_head` mapping at one finalized Aleo height.

Terminal settlement remains a separate relation family. It must bind terminal
economics, overlay closure or READY-showdown material, custody output and the
reset projection; it is not represented by a permissive branch in a Continue
or RoundAdvance circuit.
