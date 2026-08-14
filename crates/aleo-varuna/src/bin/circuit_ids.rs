use aleo_varuna::{
    bet_continue_circuit_id, betting_timeout_continue_circuit_id,
    betting_timeout_terminal_circuit_id, call_continue_circuit_id, call_round_advance_circuit_id,
    call_round_advance_overlay_circuit_id, check_continue_circuit_id,
    check_round_advance_circuit_id, fold_continue_circuit_id, fold_uncontested_terminal_circuit_id,
    next_hand_circuit_id, raise_continue_circuit_id, reveal_complete_circuit_id,
    round_advance_overlay_circuit_id, showdown_ready_circuit_id, showdown_ready_rit_circuit_id,
    showdown_terminal_circuit_id, showdown_terminal_rit_circuit_id,
};

fn main() {
    println!("check_continue={}", check_continue_circuit_id());
    println!("call_continue={}", call_continue_circuit_id());
    println!("raise_continue={}", raise_continue_circuit_id());
    println!("bet_continue={}", bet_continue_circuit_id());
    println!("fold_continue={}", fold_continue_circuit_id());
    println!(
        "betting_timeout_continue={}",
        betting_timeout_continue_circuit_id()
    );
    println!(
        "betting_timeout_terminal={}",
        betting_timeout_terminal_circuit_id()
    );
    println!("check_round_advance={}", check_round_advance_circuit_id());
    println!("call_round_advance={}", call_round_advance_circuit_id());
    println!("reveal_complete={}", reveal_complete_circuit_id());
    println!(
        "round_advance_overlay={}",
        round_advance_overlay_circuit_id()
    );
    println!(
        "call_round_advance_overlay={}",
        call_round_advance_overlay_circuit_id()
    );
    println!(
        "fold_uncontested_terminal={}",
        fold_uncontested_terminal_circuit_id()
    );
    println!("next_hand={}", next_hand_circuit_id());
    println!("showdown_terminal={}", showdown_terminal_circuit_id());
    println!("showdown_ready={}", showdown_ready_circuit_id());
    println!("showdown_ready_rit={}", showdown_ready_rit_circuit_id());
    println!(
        "showdown_terminal_rit={}",
        showdown_terminal_rit_circuit_id()
    );
}
