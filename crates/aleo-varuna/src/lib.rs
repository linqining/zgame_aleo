//! Aleo-native incremental Varuna primitives.
//!
//! Circuit identities in this crate use `zgame.aleo.*` domains. They are not
//! compatible with historical `zchain.*` proving or verifying keys.

pub mod bet_continue;
pub mod betting_timeout_continue;
pub mod betting_timeout_terminal;
pub mod call_continue;
pub mod check_continue;
pub mod deck;
pub mod fold_continue;
pub mod fold_uncontested_terminal;
pub mod incremental_state;
pub mod next_hand;
pub mod raise_continue;
pub mod reveal_complete;
pub mod round_advance;
pub mod showdown;
pub mod showdown_ready;
pub mod transition;

pub use bet_continue::{
    BET_CONTINUE_PUBLIC_INPUT_COUNT, BetContinuePublicInputs, BetContinueWitness,
    apply_bet_continue_native, bet_continue_circuit_id, derive_bet_continue_public_inputs,
    evaluate_bet_continue_assignment, validate_bet_continue_native,
};
pub use betting_timeout_continue::{
    BETTING_TIMEOUT_CONTINUE_PUBLIC_INPUT_COUNT, BettingTimeoutContinuePublicInputs,
    BettingTimeoutContinueWitness, betting_timeout_continue_circuit_id,
    derive_betting_timeout_continue_public_inputs, evaluate_betting_timeout_continue_assignment,
    validate_betting_timeout_continue_native,
};
pub use betting_timeout_terminal::{
    BETTING_TIMEOUT_TERMINAL_PUBLIC_INPUT_COUNT, BettingTimeoutTerminalPublicInputs,
    BettingTimeoutTerminalWitness, betting_timeout_terminal_circuit_id,
    complete_betting_timeout_terminal_witness, derive_betting_timeout_terminal_public_inputs,
    evaluate_betting_timeout_terminal_assignment, validate_betting_timeout_terminal_native,
};
pub use call_continue::{
    CALL_CONTINUE_PUBLIC_INPUT_COUNT, CallContinuePublicInputs, CallContinueWitness,
    apply_call_continue_native, call_continue_circuit_id, derive_call_continue_public_inputs,
    evaluate_call_continue_assignment, validate_call_continue_native,
};
pub use check_continue::{
    CHECK_CONTINUE_PUBLIC_INPUT_COUNT, CheckContinuePublicInputs, CheckContinueWitness,
    apply_check_continue_native, check_continue_circuit_id, derive_check_continue_public_inputs,
    evaluate_check_continue_assignment, validate_check_continue_native,
};
pub use deck::{
    DECK_OPENING_DOMAIN, DECK_SIZE, deck_opening_root_native, validate_deck_permutation,
};
pub use fold_continue::{
    FOLD_CONTINUE_PUBLIC_INPUT_COUNT, FoldContinuePublicInputs, FoldContinueWitness,
    apply_fold_continue_native, derive_fold_continue_public_inputs,
    evaluate_fold_continue_assignment, fold_continue_circuit_id, validate_fold_continue_native,
};
pub use fold_uncontested_terminal::{
    FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT, FoldUncontestedTerminalPublicInputs,
    FoldUncontestedTerminalStateTransition, FoldUncontestedTerminalWitness,
    complete_fold_uncontested_terminal_witness, derive_fold_uncontested_terminal_public_inputs,
    evaluate_fold_uncontested_terminal_assignment, fold_uncontested_terminal_circuit_id,
    validate_fold_uncontested_terminal_native,
};
pub use incremental_state::{
    BettingGlobal, BettingLifecycle, BettingRules, FeeConfig, IncrementalContinueWitness,
    MAX_SEATS, RevealLifecycle, SeatOpening, StatePath, TerminalLifecycle, build_state_path_native,
    compute_full_seat_root_native, hash_fee_config_native, hash_reveal_global_native,
    hash_reveal_lifecycle_native, hash_terminal_global_native, hash_terminal_lifecycle_native,
};
pub use next_hand::{
    NEXT_HAND_PUBLIC_INPUT_COUNT, NextHandPublicInputs, NextHandStateTransition,
    NextHandTransition, NextHandWitness, complete_next_hand_witness,
    derive_next_hand_public_inputs, evaluate_next_hand_assignment, next_hand_circuit_id,
    validate_next_hand_native,
};
pub use raise_continue::{
    RAISE_CONTINUE_PUBLIC_INPUT_COUNT, RaiseContinuePublicInputs, RaiseContinueWitness,
    apply_raise_continue_native, derive_raise_continue_public_inputs,
    evaluate_raise_continue_assignment, raise_continue_circuit_id, validate_raise_continue_native,
};
pub use reveal_complete::{
    REVEAL_COMPLETE_PUBLIC_INPUT_COUNT, RevealCompletePublicInputs, RevealCompleteTransition,
    RevealCompleteWitness, complete_reveal_complete_witness, derive_reveal_complete_public_inputs,
    evaluate_reveal_complete_assignment, reveal_complete_circuit_id, revealed_board_root_native,
    validate_reveal_complete_native,
};
pub use round_advance::{
    CALL_ROUND_ADVANCE_PUBLIC_INPUT_COUNT, CHECK_ROUND_ADVANCE_PUBLIC_INPUT_COUNT,
    CallRoundAdvanceOverlayPublicInputs, CallRoundAdvancePublicInputs, CallRoundAdvanceTransition,
    CallRoundAdvanceWitness, CheckRoundAdvancePublicInputs,
    ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT, RoundAdvanceOverlayPublicInputs,
    RoundAdvanceTransition, RoundAdvanceWitness, RoundOverlayState, call_round_advance_circuit_id,
    call_round_advance_overlay_circuit_id, check_round_advance_circuit_id,
    derive_call_round_advance_overlay_public_inputs, derive_call_round_advance_public_inputs,
    derive_check_round_advance_public_inputs, derive_round_advance_overlay_public_inputs,
    evaluate_call_round_advance_assignment, evaluate_call_round_advance_overlay_assignment,
    evaluate_check_round_advance_assignment, evaluate_round_advance_overlay_assignment,
    prepare_call_round_advance_native, prepare_check_round_advance_native,
    round_advance_overlay_circuit_id, round_deal_schedule_root_native,
    validate_call_round_advance_link, validate_call_round_advance_native,
    validate_call_round_advance_overlay_native, validate_check_round_advance_native,
    validate_round_advance_link, validate_round_advance_overlay_native,
};
pub use showdown::{
    NO_CARD, SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT, ShowdownReadyOpening,
    ShowdownTerminalPublicInputs, ShowdownTerminalRitPublicInputs, ShowdownTerminalRitWitness,
    ShowdownTerminalTransition, ShowdownTerminalWitness, complete_showdown_terminal_rit_witness,
    complete_showdown_terminal_witness, derive_showdown_terminal_public_inputs,
    derive_showdown_terminal_rit_public_inputs, evaluate_seven_cards,
    evaluate_showdown_terminal_assignment, evaluate_showdown_terminal_rit_assignment,
    showdown_terminal_circuit_id, showdown_terminal_rit_circuit_id,
    validate_showdown_terminal_native, validate_showdown_terminal_rit_native,
};
pub use showdown_ready::{
    SHOWDOWN_READY_PUBLIC_INPUT_COUNT, ShowdownReadyPublicInputs, ShowdownReadyRitPublicInputs,
    ShowdownReadyRitWitness, ShowdownReadyTransition, ShowdownReadyWitness,
    complete_showdown_ready_rit_witness, complete_showdown_ready_witness,
    derive_showdown_ready_public_inputs, derive_showdown_ready_rit_public_inputs,
    evaluate_showdown_ready_assignment, evaluate_showdown_ready_rit_assignment,
    showdown_ready_circuit_id, showdown_ready_rit_circuit_id, validate_showdown_ready_native,
    validate_showdown_ready_rit_native,
};
pub use transition::{
    ASYNC_TRANSITION_DOMAIN, AsyncTransition, CircuitAsyncTransition, NativeField,
    hash_async_transition_circuit, inject_async_transition,
};
