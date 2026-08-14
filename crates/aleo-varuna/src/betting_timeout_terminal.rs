use snarkvm_circuit::prelude::{AleoV0, Assignment, Environment};
use snarkvm_console::{network::MainnetV0, types::Field as ConsoleField};

use crate::{
    fold_uncontested_terminal::{
        FoldUncontestedTerminalPublicInputs, FoldUncontestedTerminalStateTransition,
        FoldUncontestedTerminalWitness, complete_terminal_like_witness,
        derive_terminal_like_public_inputs, evaluate_terminal_like_assignment,
        validate_terminal_like_native,
    },
    transition::NativeField,
};

pub const BETTING_TIMEOUT_TERMINAL_PUBLIC_INPUT_COUNT: usize = 28;
pub const BETTING_TIMEOUT_TERMINAL_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.betting-timeout-terminal.incremental.async.v1";
pub const BETTING_TIMEOUT_TERMINAL_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.betting-timeout-terminal.incremental.async.v1";

pub type BettingTimeoutTerminalPublicInputs = FoldUncontestedTerminalPublicInputs;
pub type BettingTimeoutTerminalWitness = FoldUncontestedTerminalWitness;

pub fn betting_timeout_terminal_circuit_id() -> NativeField {
    ConsoleField::<MainnetV0>::new_domain_separator(BETTING_TIMEOUT_TERMINAL_CIRCUIT_ID_DOMAIN)
}

pub fn complete_betting_timeout_terminal_witness(
    witness: &mut BettingTimeoutTerminalWitness,
    manifest_digest: NativeField,
) -> Result<FoldUncontestedTerminalStateTransition, String> {
    complete_terminal_like_witness(
        witness,
        manifest_digest,
        BETTING_TIMEOUT_TERMINAL_CIRCUIT_ID_DOMAIN,
    )
}

pub fn derive_betting_timeout_terminal_public_inputs(
    witness: &BettingTimeoutTerminalWitness,
    manifest_digest: NativeField,
) -> Result<BettingTimeoutTerminalPublicInputs, String> {
    derive_terminal_like_public_inputs(
        witness,
        manifest_digest,
        BETTING_TIMEOUT_TERMINAL_CIRCUIT_ID_DOMAIN,
        BETTING_TIMEOUT_TERMINAL_NULLIFIER_DOMAIN,
    )
}

pub fn validate_betting_timeout_terminal_native(
    public: &BettingTimeoutTerminalPublicInputs,
    witness: &BettingTimeoutTerminalWitness,
) -> Result<(), String> {
    validate_terminal_like_native(
        public,
        witness,
        BETTING_TIMEOUT_TERMINAL_CIRCUIT_ID_DOMAIN,
        BETTING_TIMEOUT_TERMINAL_NULLIFIER_DOMAIN,
    )
}

pub fn evaluate_betting_timeout_terminal_assignment(
    inputs: &BettingTimeoutTerminalPublicInputs,
    witness: &BettingTimeoutTerminalWitness,
) -> (bool, Assignment<<AleoV0 as Environment>::BaseField>) {
    evaluate_terminal_like_assignment(
        inputs,
        witness,
        BETTING_TIMEOUT_TERMINAL_CIRCUIT_ID_DOMAIN,
        BETTING_TIMEOUT_TERMINAL_NULLIFIER_DOMAIN,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fold_uncontested_terminal::{fold_uncontested_terminal_circuit_id, tests::fixture};

    #[test]
    fn timeout_terminal_reuses_full_economics_under_independent_identity() {
        let (fold_public, mut witness) = fixture();
        let manifest = fold_public.manifest_digest;
        witness.async_transition.circuit_id = betting_timeout_terminal_circuit_id();
        let public = derive_betting_timeout_terminal_public_inputs(&witness, manifest).unwrap();

        assert_ne!(public.circuit_id, fold_uncontested_terminal_circuit_id());
        assert_ne!(public.nullifier, fold_public.nullifier);
        assert_eq!(public.custody_commitment, fold_public.custody_commitment);
        assert_eq!(
            public.settlement_commitment,
            fold_public.settlement_commitment
        );
        validate_betting_timeout_terminal_native(&public, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_betting_timeout_terminal_assignment(&public, &witness).0);

        let mut spliced = witness;
        spliced.pre_lifecycle.deadline_subject = 1;
        assert!(validate_betting_timeout_terminal_native(&public, &spliced).is_err());
    }
}
