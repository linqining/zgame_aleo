use snarkvm_circuit::prelude::{AleoV0, Assignment, Environment};
use snarkvm_console::{network::MainnetV0, types::Field as ConsoleField};

use crate::{
    fold_continue::{
        FoldContinuePublicInputs, FoldContinueWitness, derive_fold_like_public_inputs,
        evaluate_fold_like_assignment, validate_fold_like_native,
    },
    transition::NativeField,
};

pub const BETTING_TIMEOUT_CONTINUE_PUBLIC_INPUT_COUNT: usize = 21;
pub const BETTING_TIMEOUT_CONTINUE_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.betting-timeout-continue.incremental.async.v1";
pub const BETTING_TIMEOUT_CONTINUE_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.betting-timeout-continue.incremental.async.v1";

pub type BettingTimeoutContinuePublicInputs = FoldContinuePublicInputs;
pub type BettingTimeoutContinueWitness = FoldContinueWitness;

pub fn betting_timeout_continue_circuit_id() -> NativeField {
    ConsoleField::<MainnetV0>::new_domain_separator(BETTING_TIMEOUT_CONTINUE_CIRCUIT_ID_DOMAIN)
}

pub fn derive_betting_timeout_continue_public_inputs(
    witness: &BettingTimeoutContinueWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<BettingTimeoutContinuePublicInputs, String> {
    derive_fold_like_public_inputs(
        witness,
        manifest_digest,
        fee_config_hash,
        BETTING_TIMEOUT_CONTINUE_CIRCUIT_ID_DOMAIN,
        BETTING_TIMEOUT_CONTINUE_NULLIFIER_DOMAIN,
    )
}

pub fn validate_betting_timeout_continue_native(
    public: &BettingTimeoutContinuePublicInputs,
    witness: &BettingTimeoutContinueWitness,
) -> Result<(), String> {
    validate_fold_like_native(
        public,
        witness,
        BETTING_TIMEOUT_CONTINUE_CIRCUIT_ID_DOMAIN,
        BETTING_TIMEOUT_CONTINUE_NULLIFIER_DOMAIN,
    )
}

pub fn evaluate_betting_timeout_continue_assignment(
    inputs: &BettingTimeoutContinuePublicInputs,
    witness: &BettingTimeoutContinueWitness,
) -> (bool, Assignment<<AleoV0 as Environment>::BaseField>) {
    evaluate_fold_like_assignment(
        inputs,
        witness,
        BETTING_TIMEOUT_CONTINUE_CIRCUIT_ID_DOMAIN,
        BETTING_TIMEOUT_CONTINUE_NULLIFIER_DOMAIN,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fold_continue::{apply_fold_continue_native, fold_continue_circuit_id, roots},
        incremental_state::{
            BettingGlobal, BettingLifecycle, BettingRules, IncrementalContinueWitness, SeatOpening,
            StatePath, hash_rules_native,
        },
        transition::AsyncTransition,
    };

    fn witness() -> (BettingTimeoutContinueWitness, NativeField, NativeField) {
        let table = NativeField::from_u64(1_700);
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(1_701),
        };
        let pre_global = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 12,
            call_seq: 40,
            street: 3,
            current_turn: 1,
            seat_capacity: 3,
            button: 0,
            acted_mask: 0b011,
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask: 0b111,
            matched_mask: 0b101,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 100,
            min_raise: 50,
            pot: 300,
            chip_pool: 1_000,
            reveal_phase: 0,
            community_cards_count: 3,
            cards_dealt: 9,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(1_702),
        };
        let actor_pre = SeatOpening {
            address_commitment: NativeField::from_u64(1_703),
            key_commitment: NativeField::from_u64(1_704),
            stack: 500,
            bet: 50,
            total_bet: 150,
            pending_addon: 0,
            status: 2,
            folded: false,
            all_in: false,
            occupied: true,
        };
        let transition = IncrementalContinueWitness {
            pre_global,
            actor_pre,
            actor_path: StatePath {
                leaf_index: 1,
                siblings: [
                    NativeField::from_u64(1_801),
                    NativeField::from_u64(1_802),
                    NativeField::from_u64(1_803),
                    NativeField::from_u64(1_804),
                ],
            },
            seat_bets: [100, 50, 100, 0, 0, 0, 0, 0, 0],
            pre_lifecycle: BettingLifecycle {
                table_id: table,
                hand_id: 12,
                call_seq: 40,
                street: 3,
                current_turn: 1,
                deadline_subject: 1,
                timeout_blocks: 10,
                time_bank_root: NativeField::from_u64(1_705),
            },
            rules,
        };
        let manifest = NativeField::from_u64(1_706);
        let fee = NativeField::from_u64(1_708);
        let (post, actor_post, post_lifecycle) = apply_fold_continue_native(&transition).unwrap();
        let (pre_state, post_state, pre_lifecycle_root, post_lifecycle_root) =
            roots(&transition, &post, &actor_post, &post_lifecycle).unwrap();
        (
            BettingTimeoutContinueWitness {
                transition,
                async_transition: AsyncTransition {
                    table_id: table,
                    hand_id: 12,
                    pre_call_seq: 40,
                    post_call_seq: 41,
                    pre_state_root: pre_state,
                    post_state_root: post_state,
                    pre_lifecycle_root,
                    post_lifecycle_root,
                    pre_overlay_root: NativeField::from_u64(1_707),
                    post_overlay_root: NativeField::from_u64(1_707),
                    timeout_blocks: 10,
                    circuit_id: betting_timeout_continue_circuit_id(),
                    manifest_digest: manifest,
                },
            },
            manifest,
            fee,
        )
    }

    #[test]
    fn timeout_identity_is_independent_from_player_fold() {
        assert_ne!(
            betting_timeout_continue_circuit_id(),
            fold_continue_circuit_id()
        );
    }

    #[test]
    fn timeout_continue_binds_deterministic_fold_and_deadline_subject() {
        let (witness, manifest, fee) = witness();
        let public =
            derive_betting_timeout_continue_public_inputs(&witness, manifest, fee).unwrap();
        validate_betting_timeout_continue_native(&public, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_betting_timeout_continue_assignment(&public, &witness).0);

        let mut spliced = witness.clone();
        spliced.transition.pre_lifecycle.deadline_subject = 0;
        assert!(validate_betting_timeout_continue_native(&public, &spliced).is_err());

        let mut wrong_identity = public;
        wrong_identity.circuit_id = fold_continue_circuit_id();
        assert!(validate_betting_timeout_continue_native(&wrong_identity, &witness).is_err());
    }
}
