//! Aleo-native incremental Varuna primitives.
//!
//! Circuit identities in this crate use `zgame.aleo.*` domains. They are not
//! compatible with historical `zchain.*` proving or verifying keys.

pub mod bet_continue;
pub mod betting_timeout_continue;
pub mod betting_timeout_terminal;
pub mod call_continue;
pub mod check_continue;
pub mod fold_continue;
pub mod fold_uncontested_terminal;
pub mod incremental_state;
pub mod next_hand;
pub mod raise_continue;
pub mod round_advance;
pub mod showdown;
pub mod transition;

pub use bet_continue::{
    BET_CONTINUE_PUBLIC_INPUT_COUNT, BetContinuePublicInputs, BetContinueWitness,
    bet_continue_circuit_id, derive_bet_continue_public_inputs, evaluate_bet_continue_assignment,
    validate_bet_continue_native,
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
    derive_betting_timeout_terminal_public_inputs, evaluate_betting_timeout_terminal_assignment,
    validate_betting_timeout_terminal_native,
};
pub use call_continue::{
    CALL_CONTINUE_PUBLIC_INPUT_COUNT, CallContinuePublicInputs, CallContinueWitness,
    call_continue_circuit_id, derive_call_continue_public_inputs,
    evaluate_call_continue_assignment, validate_call_continue_native,
};
pub use check_continue::{
    CHECK_CONTINUE_PUBLIC_INPUT_COUNT, CheckContinuePublicInputs, CheckContinueWitness,
    check_continue_circuit_id, derive_check_continue_public_inputs,
    evaluate_check_continue_assignment, validate_check_continue_native,
};
pub use fold_continue::{
    FOLD_CONTINUE_PUBLIC_INPUT_COUNT, FoldContinuePublicInputs, FoldContinueWitness,
    derive_fold_continue_public_inputs, evaluate_fold_continue_assignment,
    fold_continue_circuit_id, validate_fold_continue_native,
};
pub use fold_uncontested_terminal::{
    FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT, FoldUncontestedTerminalPublicInputs,
    FoldUncontestedTerminalWitness, derive_fold_uncontested_terminal_public_inputs,
    evaluate_fold_uncontested_terminal_assignment, fold_uncontested_terminal_circuit_id,
    validate_fold_uncontested_terminal_native,
};
pub use incremental_state::{
    BettingGlobal, BettingLifecycle, BettingRules, FeeConfig, IncrementalContinueWitness,
    MAX_SEATS, RevealLifecycle, SeatOpening, StatePath, TerminalLifecycle,
    compute_full_seat_root_native, hash_fee_config_native, hash_reveal_global_native,
    hash_reveal_lifecycle_native, hash_terminal_lifecycle_native,
};
pub use next_hand::{
    NEXT_HAND_PUBLIC_INPUT_COUNT, NextHandPublicInputs, NextHandTransition, NextHandWitness,
    derive_next_hand_public_inputs, evaluate_next_hand_assignment, next_hand_circuit_id,
    validate_next_hand_native,
};
pub use raise_continue::{
    RAISE_CONTINUE_PUBLIC_INPUT_COUNT, RaiseContinuePublicInputs, RaiseContinueWitness,
    derive_raise_continue_public_inputs, evaluate_raise_continue_assignment,
    raise_continue_circuit_id, validate_raise_continue_native,
};
pub use round_advance::{
    CHECK_ROUND_ADVANCE_PUBLIC_INPUT_COUNT, CheckRoundAdvancePublicInputs,
    ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT, RoundAdvanceOverlayPublicInputs, RoundAdvanceWitness,
    RoundOverlayState, check_round_advance_circuit_id, derive_check_round_advance_public_inputs,
    derive_round_advance_overlay_public_inputs, evaluate_check_round_advance_assignment,
    evaluate_round_advance_overlay_assignment, round_advance_overlay_circuit_id,
    validate_check_round_advance_native, validate_round_advance_link,
    validate_round_advance_overlay_native,
};
pub use showdown::{
    NO_CARD, SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT, ShowdownReadyOpening,
    ShowdownTerminalPublicInputs, ShowdownTerminalWitness, complete_showdown_terminal_witness,
    derive_showdown_terminal_public_inputs, evaluate_seven_cards,
    evaluate_showdown_terminal_assignment, showdown_terminal_circuit_id,
    validate_showdown_terminal_native,
};
pub use transition::{
    ASYNC_TRANSITION_DOMAIN, AsyncTransition, CircuitAsyncTransition, NativeField,
    hash_async_transition_circuit, inject_async_transition,
};
