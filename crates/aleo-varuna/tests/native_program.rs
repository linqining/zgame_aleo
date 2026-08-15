use std::{fs, str::FromStr};

use snarkvm_console::network::MainnetV0;
use snarkvm_synthesizer_program::Program;

#[test]
fn state_kernel_parses_and_owns_exact_aleo_finality() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_state_v1.aleo"
    ))
    .expect("Aleo-native state kernel");
    let program = Program::<MainnetV0>::from_str(&source).expect("parse state kernel");
    assert_eq!(program.id().to_string(), "zgame_poker_state_v1.aleo");

    for required in [
        "mapping table_head:",
        "function create_table_v1:",
        "async create_table_v1 r0 self.signer self.caller into r1;",
        "assert.eq r2 r1;",
        "assert.eq r0.pre_seq 0u32;",
        "assert.eq r0.post_seq 0u32;",
        "set r0.operator into table_operator[r0.table_id];",
        "value as table_head_state_v1.public;",
        "deadline_height as u32;",
        "last_transition_commitment as field;",
        "last_circuit_id as field;",
        "last_manifest_digest as field;",
        "assert.eq r6.state_root r0.pre_state_root;",
        "assert.eq r6.lifecycle_root r0.pre_lifecycle_root;",
        "assert.eq r6.overlay_root r0.pre_overlay_root;",
        "assert.eq r4.authority_kind 1u8;",
        "assert.neq r0.authority 0field;",
        "async commit_head_continue_v1 r0 self.caller into r1;",
        "assert.eq r0.pre_overlay_root r0.post_overlay_root;",
        "assert.eq r0.pre_overlay_root r1.pre_root;",
        "assert.eq r0.post_overlay_root r1.post_root;",
        "lte block.height r6.deadline_height into r8;",
        "lte block.height r7.deadline_height into r9;",
        "function commit_timeout_continue_v1:",
        "assert.eq r4.authority_kind 3u8;",
        "gt block.height r6.deadline_height into r8;",
        "function commit_reveal_complete_v1:",
        "assert.eq r4.effect_kind 1u8;",
        "assert.eq r4.authority_kind 3u8;",
        "assert.eq r6.overlay_status 2u8;",
        "function commit_timeout_terminal_v1:",
        "assert.eq r5.authority_kind 3u8;",
        "gt block.height r7.deadline_height into r9;",
        "mapping terminal_settlement:",
        "mapping terminal_custody:",
        "mapping showdown_terminal_receipt:",
        "assert.eq r5.effect_kind 3u8;",
        "async commit_showdown_terminal_v1 r0 r1 self.caller into r2;",
        "function commit_showdown_ready_v1:",
        "assert.eq r5.effect_kind 5u8;",
        "assert.eq r5.authority_kind 3u8;",
        "assert.eq r0.authority 0field;",
        "assert.eq r7.overlay_status 2u8;",
        "assert.eq r7.overlay_action r1.pre_action_index;",
        "assert.eq r9 r1.post_action_index;",
        "assert.eq r7.overlay_root r0.pre_overlay_root;",
        "cast r0.table_id r0.hand_id into r11 as terminal_key_v1;",
        "hash.psd2 r11 into r12 as field;",
        "set r1.settlement_commitment into terminal_settlement[r12];",
        "set r1.custody_commitment into terminal_custody[r12];",
        "add block.height r0.timeout_blocks into r14;",
        "add block.height r0.timeout_blocks",
    ] {
        assert!(source.contains(required), "missing invariant: {required}");
    }
}

#[test]
fn state_kernel_contains_no_external_chain_or_legacy_identity() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_state_v1.aleo"
    ))
    .expect("Aleo-native state kernel");
    for forbidden in [
        "zchain",
        "stwo",
        "chain_id",
        "execution_epoch",
        "execution_height",
        "execution_block_hash",
        "checkpoint_root",
        "checkpoint_authority",
        "execution_checkpoint",
        "execution_anchor",
        "register_checkpoint",
    ] {
        assert!(
            !source.to_ascii_lowercase().contains(forbidden),
            "state kernel retained forbidden concept: {forbidden}"
        );
    }
}

#[test]
fn check_continue_verifier_parses_and_forwards_exact_effect() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_betting_core_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    let program = Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    assert_eq!(program.id().to_string(), "zgame_poker_betting_core_v1.aleo");
    for required in [
        "input r0 as [field; 22u32].private;",
        "2196074316450661477560304497240431909957832112277340986806098728335793966066field",
        "input r2 as signature.private;",
        "sign.verify r2 r3 r0 into r6;",
        "input r4 as zgame_poker_state_v1.aleo/head_effect_v1.public;",
        "assert.eq r0[3u32] r4.manifest_digest;",
        "assert.eq r0[4u32] r4.table_id;",
        "assert.eq r0[20u32] r4.transition_commitment;",
        "assert.eq r0[18u32] r4.post_overlay_root;",
        "assert.eq r8 r4.timeout_blocks;",
        "snark.verify r10 22u8 r0 r1",
    ] {
        assert!(
            source.contains(required),
            "missing verifier invariant: {required}"
        );
    }
}

#[test]
fn call_continue_verifier_parses_and_forwards_exact_effect() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_betting_core_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    assert!(!source.contains("function init_reveal_complete_v1:"));
    assert!(!source.contains("reveal_complete_initialized"));
    for required in [
        "mapping call_continue_vk:",
        "async initialize_betting_core_v1 r0 r1 r2 into r3;",
        "set true into initialized[0u8];",
        "set r1 into call_continue_vk[0u8];",
        "function apply_call_continue_v1:",
        "input r0 as [field; 23u32].private;",
        "4494705863644933165869688189556392462051418600133838910337539232496309330399field",
        "sign.verify r2 r3 r0 into r6;",
        "assert.eq r0[3u32] r4.manifest_digest;",
        "assert.eq r0[4u32] r4.table_id;",
        "assert.eq r0[21u32] r4.transition_commitment;",
        "assert.eq r0[19u32] r4.post_overlay_root;",
        "assert.eq r8 r4.timeout_blocks;",
        "get call_continue_vk[0u8] into r10;",
        "snark.verify r10 23u8 r0 r1",
    ] {
        assert!(
            source.contains(required),
            "missing call verifier invariant: {required}"
        );
    }
}

#[test]
fn showdown_ready_rit_verifier_is_independently_keyed() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_settlement_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping showdown_ready_rit_vk:",
        "set r5 into showdown_ready_rit_vk[0u8];",
        "function apply_showdown_ready_rit_v1:",
        "2828320991027485473579011171465525859718341145397755844249561717541563160681field",
        "get showdown_ready_rit_vk[0u8] into r9;",
        "snark.verify r9 26u8 r0 r1",
        "call zgame_poker_state_v1.aleo/commit_showdown_ready_v1 r8 r9 into r10;",
        "assert.eq r2.authority 0field;",
    ] {
        assert!(
            source.contains(required),
            "missing RIT READY invariant: {required}"
        );
    }
}

#[test]
fn showdown_terminal_rit_verifier_is_independently_keyed_and_atomic() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_settlement_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping showdown_terminal_rit_vk:",
        "set r6 into showdown_terminal_rit_vk[0u8];",
        "function apply_showdown_terminal_rit_v1:",
        "2751625434323481196063622576293135158718434120731572714027493519507897316939field",
        "call zgame_poker_state_v1.aleo/commit_showdown_terminal_v1 r8 r9 into r10;",
        "get showdown_terminal_rit_vk[0u8] into r9;",
        "snark.verify r9 29u8 r0 r1",
        "await r4;",
    ] {
        assert!(
            source.contains(required),
            "missing RIT terminal invariant: {required}"
        );
    }
}

#[test]
fn fold_continue_verifier_parses_and_forwards_exact_effect() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_betting_core_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping fold_continue_vk:",
        "set r2 into fold_continue_vk[0u8];",
        "function apply_fold_continue_v1:",
        "input r0 as [field; 22u32].private;",
        "4494650651149765053137180229811962860306103056605329934752010674760384078303field",
        "assert.eq r0[20u32] r4.transition_commitment;",
        "assert.eq r0[18u32] r4.post_overlay_root;",
        "assert.eq r8 r4.timeout_blocks;",
        "sign.verify r2 r3 r0 into r6;",
        "get fold_continue_vk[0u8] into r10;",
        "snark.verify r10 22u8 r0 r1",
    ] {
        assert!(
            source.contains(required),
            "missing fold verifier invariant: {required}"
        );
    }
}

#[test]
fn bet_continue_verifier_parses_and_forwards_exact_effect() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_betting_amount_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping bet_continue_vk:",
        "set r1 into bet_continue_vk[0u8];",
        "function apply_bet_continue_v1:",
        "input r0 as [field; 24u32].private;",
        "5130415359571785581192747215076295596261330805187666254750577422426312492917field",
        "assert.eq r0[22u32] r4.transition_commitment;",
        "assert.eq r0[20u32] r4.post_overlay_root;",
        "assert.eq r9 r4.timeout_blocks;",
        "get bet_continue_vk[0u8] into r11;",
        "snark.verify r11 24u8 r0 r1",
    ] {
        assert!(
            source.contains(required),
            "missing bet verifier invariant: {required}"
        );
    }
}

#[test]
fn raise_continue_verifier_parses_and_forwards_exact_effect() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_betting_amount_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping raise_continue_vk:",
        "set r0 into raise_continue_vk[0u8];",
        "function apply_raise_continue_v1:",
        "input r0 as [field; 24u32].private;",
        "2185583769112311089616017062770486119997526159349639281096823761637440474098field",
        "assert.eq r0[3u32] r4.manifest_digest;",
        "assert.eq r0[4u32] r4.table_id;",
        "assert.eq r0[22u32] r4.transition_commitment;",
        "assert.eq r0[20u32] r4.post_overlay_root;",
        "assert.eq r9 r4.timeout_blocks;",
        "r0[23u32] 0field into r6 as [field; 25u32];",
        "sign.verify r2 r3 r6 into r7;",
        "get raise_continue_vk[0u8] into r11;",
        "snark.verify r11 24u8 r0 r1",
    ] {
        assert!(
            source.contains(required),
            "missing raise verifier invariant: {required}"
        );
    }
}

#[test]
fn round_advance_verifier_parses_and_atomically_forwards_both_relations() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_round_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping check_round_advance_vk:",
        "mapping round_advance_overlay_vk:",
        "set r0 into check_round_advance_vk[0u8];",
        "set r1 into round_advance_overlay_vk[0u8];",
        "function apply_check_round_advance_v1:",
        "input r0 as [field; 26u32].private;",
        "input r2 as [field; 20u32].private;",
        "4284613503852971751481808009751430345220644497924583036700930448435594475432field",
        "4458557483882083577047481727720391172010558138276198857551543867181754736089field",
        "input r4 as signature.private;",
        "r0[25u32] 0field into r9 as [field; 27u32];",
        "sign.verify r4 r5 r9 into r10;",
        "call zgame_poker_state_v1.aleo/commit_round_advance_v1 r11 r12 into r13;",
        "assert.eq r0[22u32] r2[19u32];",
        "assert.eq r0[24u32] r2[18u32];",
        "snark.verify r15 26u8 r0 r1",
        "snark.verify r17 20u8 r2 r3",
        "await r8;",
    ] {
        assert!(
            source.contains(required),
            "missing round verifier invariant: {required}"
        );
    }
}

#[test]
fn call_round_advance_verifier_is_independently_keyed_and_atomically_linked() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_round_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping call_round_advance_vk:",
        "mapping call_round_advance_overlay_vk:",
        "function initialize_round_v1:",
        "set r2 into call_round_advance_vk[0u8];",
        "set r3 into call_round_advance_overlay_vk[0u8];",
        "function apply_call_round_advance_v1:",
        "input r0 as [field; 27u32].private;",
        "input r2 as [field; 20u32].private;",
        "6943841444289861766136620021518679343915009862583245024857469339754075284299field",
        "2260799915083884048006833676720419101184487068777321984282587342988773060159field",
        "sign.verify r4 r5 r0 into r9;",
        "call zgame_poker_state_v1.aleo/commit_round_advance_v1 r11 r12 into r13;",
        "assert.eq r0[17u32] r2[12u32];",
        "assert.eq r0[23u32] r2[19u32];",
        "assert.eq r0[25u32] r2[18u32];",
        "snark.verify r14 27u8 r0 r1",
        "snark.verify r16 20u8 r2 r3",
        "await r8;",
    ] {
        assert!(
            source.contains(required),
            "missing call round verifier invariant: {required}"
        );
    }
}

#[test]
fn reveal_complete_verifier_resumes_betting_without_an_external_authority() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_betting_amount_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping reveal_complete_vk:",
        "set r2 into reveal_complete_vk[0u8];",
        "function apply_reveal_complete_v1:",
        "input r0 as [field; 26u32].private;",
        "1302985404350567810857377696471969385519138416478652982376530117129572852103field",
        "call zgame_poker_state_v1.aleo/commit_reveal_complete_v1 r6 into r7;",
        "assert.eq r2.authority 0field;",
        "assert.eq r0[20u32] r2.pre_overlay_root;",
        "assert.eq r0[21u32] r2.post_overlay_root;",
        "snark.verify r6 26u8 r0 r1",
        "await r3;",
    ] {
        assert!(
            source.contains(required),
            "missing reveal-complete verifier invariant: {required}"
        );
    }
}

#[test]
fn uncontested_terminal_verifier_parses_and_forwards_custody_atomically() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_round_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping fold_uncontested_terminal_vk:",
        "set r4 into fold_uncontested_terminal_vk[0u8];",
        "function apply_fold_terminal_v1:",
        "input r0 as [field; 29u32].private;",
        "2060646700077060885679855032604027318225230040624514247203880439380246826273field",
        "terminal_head_effect_v1;",
        "terminal_receipt_effect_v1;",
        "input r2 as signature.private;",
        "r0[28u32] 0field into r7 as [field; 30u32];",
        "sign.verify r2 r3 r7 into r8;",
        "call zgame_poker_state_v1.aleo/commit_terminal_v1 r9 r10 into r11;",
        "assert.eq r0[24u32] r5.custody_commitment;",
        "assert.eq r0[25u32] r5.settlement_commitment;",
        "assert.eq r11 r4.timeout_blocks;",
        "snark.verify r13 29u8 r0 r1",
        "await r6;",
    ] {
        assert!(
            source.contains(required),
            "missing terminal verifier invariant: {required}"
        );
    }
}

#[test]
fn betting_timeout_verifier_parses_and_owns_authenticated_expiry() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_settlement_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping betting_timeout_continue_vk:",
        "set r0 into betting_timeout_continue_vk[0u8];",
        "function apply_timeout_continue_v1:",
        "4615022676156381687543585770692816880206621259211286650125038380327676990038field",
        "call zgame_poker_state_v1.aleo/commit_timeout_continue_v1 r6 into r7;",
        "get betting_timeout_continue_vk[0u8] into r6;",
        "snark.verify r6 22u8 r0 r1",
        "await r3;",
    ] {
        assert!(
            source.contains(required),
            "missing timeout verifier invariant: {required}"
        );
    }
}

#[test]
fn betting_timeout_terminal_verifier_is_permissionless_and_atomic() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_settlement_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping betting_timeout_terminal_vk:",
        "set r1 into betting_timeout_terminal_vk[0u8];",
        "function apply_timeout_terminal_v1:",
        "3498490032423792931322273838847555480954387760042886507967607738055619686169field",
        "call zgame_poker_state_v1.aleo/commit_timeout_terminal_v1 r7 r8 into r9;",
        "assert.eq r0[24u32] r3.custody_commitment;",
        "get betting_timeout_terminal_vk[0u8] into r8;",
        "snark.verify r8 29u8 r0 r1",
        "await r4;",
    ] {
        assert!(
            source.contains(required),
            "missing timeout terminal invariant: {required}"
        );
    }
}

#[test]
fn next_hand_verifier_crosses_only_an_authenticated_terminal_boundary() {
    let state = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_state_v1.aleo"
    ))
    .expect("Aleo-native state kernel");
    let settlement = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_settlement_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&state).expect("parse state kernel");
    Program::<MainnetV0>::from_str(&settlement).expect("parse settlement verifier");

    for required in [
        "struct next_hand_effect_v1:",
        "function commit_next_hand_v1:",
        "assert.eq r5.effect_kind 4u8;",
        "assert.eq r5.authority_kind 2u8;",
        "assert.eq r8.overlay_status 0u8;",
        "assert.eq r8.overlay_action 0u16;",
        "assert.eq r8.overlay_opening_root 0field;",
        "get.or_use terminal_settlement[r12] 0field into r13;",
        "get.or_use terminal_custody[r12] 0field into r14;",
        "cast r0.post_state_root r0.post_lifecycle_root r8.rules_commitment r8.fee_config_hash r0.post_hand_id r0.post_seq 1u8 0u16 r0.overlay_opening_root",
    ] {
        assert!(
            state.contains(required),
            "missing next-hand state invariant: {required}"
        );
    }
    for required in [
        "mapping next_hand_vk:",
        "set r2 into next_hand_vk[0u8];",
        "function apply_next_hand_v1:",
        "input r0 as [field; 29u32].private;",
        "6812570454056828602642922786296089244090675108556736935127632998523440450954field",
        "call zgame_poker_state_v1.aleo/commit_next_hand_v1 r7 into r8;",
        "assert.eq r0[24u32] r2.overlay_opening_root;",
        "snark.verify r10 29u8 r0 r1",
        "await r3;",
    ] {
        assert!(
            settlement.contains(required),
            "missing next-hand verifier invariant: {required}"
        );
    }
}

#[test]
fn showdown_terminal_verifier_is_independently_keyed_and_atomic() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_settlement_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping showdown_terminal_vk:",
        "set r3 into showdown_terminal_vk[0u8];",
        "function apply_showdown_terminal_v1:",
        "input r0 as [field; 29u32].private;",
        "13313932744336215547354108929284637242758480382972043500645935275090799858field",
        "cast r6 r7 r0[19u32] r0[20u32] r0[24u32] r0[25u32] into r9 as zgame_poker_state_v1.aleo/showdown_receipt_effect_v1;",
        "call zgame_poker_state_v1.aleo/commit_showdown_terminal_v1 r8 r9 into r10;",
        "assert.eq r5 r3.winner_mask;",
        "assert.eq r6 r3.gross_pot;",
        "assert.eq r0[19u32] r3.ranks_root;",
        "assert.eq r0[20u32] r3.payouts_root;",
        "assert.eq r0[24u32] r3.custody_commitment;",
        "get showdown_terminal_vk[0u8] into r9;",
        "snark.verify r9 29u8 r0 r1",
        "await r4;",
    ] {
        assert!(
            source.contains(required),
            "missing showdown verifier invariant: {required}"
        );
    }
}

#[test]
fn showdown_ready_verifier_advances_the_authenticated_overlay_before_terminal() {
    let source = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/leo/zgame_poker_settlement_v1.aleo"
    ))
    .expect("Aleo-native betting verifier");
    Program::<MainnetV0>::from_str(&source).expect("parse betting verifier");
    for required in [
        "mapping showdown_ready_vk:",
        "set r4 into showdown_ready_vk[0u8];",
        "function apply_showdown_ready_v1:",
        "input r0 as [field; 26u32].private;",
        "1372660991312484414881988564313880939162175633345690096408763966542000169927field",
        "ready_overlay_effect_v1;",
        "call zgame_poker_state_v1.aleo/commit_showdown_ready_v1 r8 r9 into r10;",
        "assert.eq r2.authority 0field;",
        "assert.eq r5 r3.pre_action_index;",
        "assert.eq r6 r3.post_action_index;",
        "get showdown_ready_vk[0u8] into r9;",
        "snark.verify r9 26u8 r0 r1",
        "await r4;",
    ] {
        assert!(
            source.contains(required),
            "missing showdown-ready verifier invariant: {required}"
        );
    }
}
