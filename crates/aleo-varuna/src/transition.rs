use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::{Field as ConsoleField, U32 as ConsoleU32},
};

pub type NativeField = ConsoleField<MainnetV0>;

type E = AleoV0;
type CircuitField = Field<E>;

pub const ASYNC_TRANSITION_DOMAIN: &str = "zgame.aleo.poker.transition.incremental.async.v1";

/// Complete proof-bound opening for one Aleo-native incremental transition.
///
/// Absolute time and external-chain material are intentionally absent. The
/// proof binds `timeout_blocks`; Aleo finalize derives the authoritative
/// deadline from its own block height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsyncTransition {
    pub table_id: NativeField,
    pub hand_id: u32,
    pub pre_call_seq: u32,
    pub post_call_seq: u32,
    pub pre_state_root: NativeField,
    pub post_state_root: NativeField,
    pub pre_lifecycle_root: NativeField,
    pub post_lifecycle_root: NativeField,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub timeout_blocks: u32,
    pub circuit_id: NativeField,
    pub manifest_digest: NativeField,
}

impl AsyncTransition {
    pub fn validate(&self) -> Result<(), String> {
        let zero = NativeField::from_u64(0);
        if self.table_id == zero
            || self.pre_state_root == zero
            || self.post_state_root == zero
            || self.pre_lifecycle_root == zero
            || self.post_lifecycle_root == zero
            || self.pre_overlay_root == zero
            || self.post_overlay_root == zero
            || self.timeout_blocks == 0
            || self.circuit_id == zero
            || self.manifest_digest == zero
            || self.pre_call_seq.checked_add(1) != Some(self.post_call_seq)
        {
            return Err("Aleo incremental transition is not canonical".into());
        }
        Ok(())
    }

    pub fn digest(&self) -> Result<NativeField, String> {
        self.validate()?;
        MainnetV0::hash_psd8(&[
            ConsoleField::new_domain_separator(ASYNC_TRANSITION_DOMAIN),
            self.table_id,
            NativeField::from_u32(self.hand_id),
            NativeField::from_u32(self.pre_call_seq),
            NativeField::from_u32(self.post_call_seq),
            self.pre_state_root,
            self.post_state_root,
            self.pre_lifecycle_root,
            self.post_lifecycle_root,
            self.pre_overlay_root,
            self.post_overlay_root,
            NativeField::from_u32(self.timeout_blocks),
            self.circuit_id,
            self.manifest_digest,
        ])
        .map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
pub struct CircuitAsyncTransition {
    pub table_id: CircuitField,
    pub hand_id: U32<E>,
    pub pre_call_seq: U32<E>,
    pub post_call_seq: U32<E>,
    pub pre_state_root: CircuitField,
    pub post_state_root: CircuitField,
    pub pre_lifecycle_root: CircuitField,
    pub post_lifecycle_root: CircuitField,
    pub pre_overlay_root: CircuitField,
    pub post_overlay_root: CircuitField,
    pub timeout_blocks: U32<E>,
    pub circuit_id: CircuitField,
    pub manifest_digest: CircuitField,
}

pub fn inject_async_transition(transition: &AsyncTransition) -> CircuitAsyncTransition {
    CircuitAsyncTransition {
        table_id: CircuitField::new(Mode::Private, transition.table_id),
        hand_id: U32::new(Mode::Private, ConsoleU32::new(transition.hand_id)),
        pre_call_seq: U32::new(Mode::Private, ConsoleU32::new(transition.pre_call_seq)),
        post_call_seq: U32::new(Mode::Private, ConsoleU32::new(transition.post_call_seq)),
        pre_state_root: CircuitField::new(Mode::Private, transition.pre_state_root),
        post_state_root: CircuitField::new(Mode::Private, transition.post_state_root),
        pre_lifecycle_root: CircuitField::new(Mode::Private, transition.pre_lifecycle_root),
        post_lifecycle_root: CircuitField::new(Mode::Private, transition.post_lifecycle_root),
        pre_overlay_root: CircuitField::new(Mode::Private, transition.pre_overlay_root),
        post_overlay_root: CircuitField::new(Mode::Private, transition.post_overlay_root),
        timeout_blocks: U32::new(Mode::Private, ConsoleU32::new(transition.timeout_blocks)),
        circuit_id: CircuitField::new(Mode::Private, transition.circuit_id),
        manifest_digest: CircuitField::new(Mode::Private, transition.manifest_digest),
    }
}

pub fn hash_async_transition_circuit(transition: &CircuitAsyncTransition) -> CircuitField {
    E::assert_eq(
        transition.post_call_seq.to_field(),
        (&transition.pre_call_seq + U32::constant(ConsoleU32::new(1))).to_field(),
    )
    .expect("Aleo incremental sequence equality failed");
    E::hash_psd8(&[
        CircuitField::constant(NativeField::new_domain_separator(ASYNC_TRANSITION_DOMAIN)),
        transition.table_id.clone(),
        transition.hand_id.to_field(),
        transition.pre_call_seq.to_field(),
        transition.post_call_seq.to_field(),
        transition.pre_state_root.clone(),
        transition.post_state_root.clone(),
        transition.pre_lifecycle_root.clone(),
        transition.post_lifecycle_root.clone(),
        transition.pre_overlay_root.clone(),
        transition.post_overlay_root.clone(),
        transition.timeout_blocks.to_field(),
        transition.circuit_id.clone(),
        transition.manifest_digest.clone(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> AsyncTransition {
        AsyncTransition {
            table_id: NativeField::from_u64(1),
            hand_id: 2,
            pre_call_seq: 3,
            post_call_seq: 4,
            pre_state_root: NativeField::from_u64(5),
            post_state_root: NativeField::from_u64(6),
            pre_lifecycle_root: NativeField::from_u64(7),
            post_lifecycle_root: NativeField::from_u64(8),
            pre_overlay_root: NativeField::from_u64(9),
            post_overlay_root: NativeField::from_u64(10),
            timeout_blocks: 11,
            circuit_id: NativeField::from_u64(12),
            manifest_digest: NativeField::from_u64(13),
        }
    }

    #[test]
    fn native_commitment_binds_every_incremental_endpoint_and_timeout() {
        let base = fixture();
        let digest = base.digest().unwrap();
        for changed in [
            AsyncTransition {
                pre_state_root: NativeField::from_u64(99),
                ..base
            },
            AsyncTransition {
                post_state_root: NativeField::from_u64(99),
                ..base
            },
            AsyncTransition {
                pre_lifecycle_root: NativeField::from_u64(99),
                ..base
            },
            AsyncTransition {
                post_lifecycle_root: NativeField::from_u64(99),
                ..base
            },
            AsyncTransition {
                pre_overlay_root: NativeField::from_u64(99),
                ..base
            },
            AsyncTransition {
                post_overlay_root: NativeField::from_u64(99),
                ..base
            },
            AsyncTransition {
                timeout_blocks: 99,
                ..base
            },
            AsyncTransition {
                circuit_id: NativeField::from_u64(99),
                ..base
            },
            AsyncTransition {
                manifest_digest: NativeField::from_u64(99),
                ..base
            },
        ] {
            assert_ne!(changed.digest().unwrap(), digest);
        }
    }

    #[test]
    fn circuit_commitment_matches_native() {
        let transition = fixture();
        Circuit::reset();
        let circuit = inject_async_transition(&transition);
        let digest = hash_async_transition_circuit(&circuit);
        E::assert_eq(digest, CircuitField::constant(transition.digest().unwrap())).unwrap();
        assert!(Circuit::is_satisfied());
    }

    #[test]
    fn invalid_sequence_is_rejected_natively() {
        let invalid = AsyncTransition {
            post_call_seq: 9,
            ..fixture()
        };
        assert!(invalid.digest().is_err());
    }
}
