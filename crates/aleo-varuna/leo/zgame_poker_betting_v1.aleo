// Independently keyed Aleo-native incremental betting relations.

import zgame_poker_state_v1.aleo;

program zgame_poker_betting_v1.aleo;

mapping initialized:
    key as u8.public;
    value as boolean.public;

mapping protocol_admin:
    key as u8.public;
    value as address.public;

mapping call_round_initialized:
    key as u8.public;
    value as boolean.public;

mapping reveal_complete_initialized:
    key as u8.public;
    value as boolean.public;

mapping check_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping call_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping raise_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping bet_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping fold_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping check_round_advance_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping round_advance_overlay_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping call_round_advance_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping call_round_advance_overlay_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping reveal_complete_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping fold_uncontested_terminal_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping betting_timeout_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping betting_timeout_terminal_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping next_hand_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping showdown_terminal_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping showdown_ready_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping showdown_ready_rit_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping showdown_terminal_rit_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function initialize_betting_v1:
    input r0 as [u8; 673u32].private;
    input r1 as [u8; 673u32].private;
    input r2 as [u8; 673u32].private;
    input r3 as [u8; 673u32].private;
    input r4 as [u8; 673u32].private;
    input r5 as [u8; 673u32].private;
    input r6 as [u8; 673u32].private;
    input r7 as [u8; 673u32].private;
    input r8 as [u8; 673u32].private;
    input r9 as [u8; 673u32].private;
    input r10 as [u8; 673u32].private;
    input r11 as [u8; 673u32].private;
    input r12 as [u8; 673u32].private;
    input r13 as [u8; 673u32].private;
    input r14 as [u8; 673u32].private;
    async initialize_betting_v1 r0 r1 r2 r3 r4 r5 r6 r7 r8 r9 r10 r11 r12 r13 r14 self.caller into r15;
    output r15 as zgame_poker_betting_v1.aleo/initialize_betting_v1.future;

finalize initialize_betting_v1:
    input r0 as [u8; 673u32].public;
    input r1 as [u8; 673u32].public;
    input r2 as [u8; 673u32].public;
    input r3 as [u8; 673u32].public;
    input r4 as [u8; 673u32].public;
    input r5 as [u8; 673u32].public;
    input r6 as [u8; 673u32].public;
    input r7 as [u8; 673u32].public;
    input r8 as [u8; 673u32].public;
    input r9 as [u8; 673u32].public;
    input r10 as [u8; 673u32].public;
    input r11 as [u8; 673u32].public;
    input r12 as [u8; 673u32].public;
    input r13 as [u8; 673u32].public;
    input r14 as [u8; 673u32].public;
    input r15 as address.public;
    get.or_use initialized[0u8] false into r16;
    assert.eq r16 false;
    set true into initialized[0u8];
    set r15 into protocol_admin[0u8];
    set r0 into check_continue_vk[0u8];
    set r1 into call_continue_vk[0u8];
    set r2 into raise_continue_vk[0u8];
    set r3 into bet_continue_vk[0u8];
    set r4 into fold_continue_vk[0u8];
    set r5 into check_round_advance_vk[0u8];
    set r6 into round_advance_overlay_vk[0u8];
    set r7 into fold_uncontested_terminal_vk[0u8];
    set r8 into betting_timeout_continue_vk[0u8];
    set r9 into betting_timeout_terminal_vk[0u8];
    set r10 into next_hand_vk[0u8];
    set r11 into showdown_terminal_vk[0u8];
    set r12 into showdown_ready_vk[0u8];
    set r13 into showdown_ready_rit_vk[0u8];
    set r14 into showdown_terminal_rit_vk[0u8];

function init_call_round_v1:
    input r0 as [u8; 673u32].private;
    input r1 as [u8; 673u32].private;
    async init_call_round_v1 r0 r1 self.caller into r2;
    output r2 as zgame_poker_betting_v1.aleo/init_call_round_v1.future;

finalize init_call_round_v1:
    input r0 as [u8; 673u32].public;
    input r1 as [u8; 673u32].public;
    input r2 as address.public;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get protocol_admin[0u8] into r4;
    assert.eq r2 r4;
    get.or_use call_round_initialized[0u8] false into r5;
    assert.eq r5 false;
    set true into call_round_initialized[0u8];
    set r0 into call_round_advance_vk[0u8];
    set r1 into call_round_advance_overlay_vk[0u8];

function init_reveal_complete_v1:
    input r0 as [u8; 673u32].private;
    async init_reveal_complete_v1 r0 self.caller into r1;
    output r1 as zgame_poker_betting_v1.aleo/init_reveal_complete_v1.future;

finalize init_reveal_complete_v1:
    input r0 as [u8; 673u32].public;
    input r1 as address.public;
    get initialized[0u8] into r2;
    assert.eq r2 true;
    get protocol_admin[0u8] into r3;
    assert.eq r1 r3;
    get.or_use reveal_complete_initialized[0u8] false into r4;
    assert.eq r4 false;
    set true into reveal_complete_initialized[0u8];
    set r0 into reveal_complete_vk[0u8];

function apply_check_continue_v1:
    input r0 as [field; 22u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[5u32] into r4 as u32;
    cast r0[6u32] into r5 as u32;
    cast r0[7u32] into r6 as u32;
    cast r0[19u32] into r7 as u32;
    cast r0[2u32] r0[3u32] r0[4u32] r4 r5 r6 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[17u32] r0[18u32] r0[20u32] r7 r0[21u32] into r8 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r8 into r9;
    async apply_check_continue_v1 r0 r1 r2 r3 r8 r9 into r10;
    output r10 as zgame_poker_betting_v1.aleo/apply_check_continue_v1.future;

finalize apply_check_continue_v1:
    input r0 as [field; 22u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r5 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2196074316450661477560304497240431909957832112277340986806098728335793966066field;
    sign.verify r2 r3 r0 into r6;
    assert.eq r6 true;
    cast r3 into r7 as field;
    assert.eq r7 r0[15u32];
    assert.eq r0[3u32] r4.manifest_digest;
    assert.eq r0[4u32] r4.table_id;
    assert.eq r0[20u32] r4.transition_commitment;
    assert.eq r0[18u32] r4.post_overlay_root;
    cast r0[19u32] into r8 as u32;
    assert.eq r8 r4.timeout_blocks;
    get initialized[0u8] into r9;
    assert.eq r9 true;
    get check_continue_vk[0u8] into r10;
    snark.verify r10 22u8 r0 r1 into r11;
    assert.eq r11 true;
    await r5;

function apply_fold_continue_v1:
    input r0 as [field; 22u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[5u32] into r4 as u32;
    cast r0[6u32] into r5 as u32;
    cast r0[7u32] into r6 as u32;
    cast r0[19u32] into r7 as u32;
    cast r0[2u32] r0[3u32] r0[4u32] r4 r5 r6 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[17u32] r0[18u32] r0[20u32] r7 r0[21u32] into r8 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r8 into r9;
    async apply_fold_continue_v1 r0 r1 r2 r3 r8 r9 into r10;
    output r10 as zgame_poker_betting_v1.aleo/apply_fold_continue_v1.future;

finalize apply_fold_continue_v1:
    input r0 as [field; 22u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r5 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 4494650651149765053137180229811962860306103056605329934752010674760384078303field;
    sign.verify r2 r3 r0 into r6;
    assert.eq r6 true;
    cast r3 into r7 as field;
    assert.eq r7 r0[15u32];
    assert.eq r0[3u32] r4.manifest_digest;
    assert.eq r0[4u32] r4.table_id;
    assert.eq r0[20u32] r4.transition_commitment;
    assert.eq r0[18u32] r4.post_overlay_root;
    cast r0[19u32] into r8 as u32;
    assert.eq r8 r4.timeout_blocks;
    get initialized[0u8] into r9;
    assert.eq r9 true;
    get fold_continue_vk[0u8] into r10;
    snark.verify r10 22u8 r0 r1 into r11;
    assert.eq r11 true;
    await r5;

function apply_timeout_continue_v1:
    input r0 as [field; 22u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[5u32] into r2 as u32;
    cast r0[6u32] into r3 as u32;
    cast r0[7u32] into r4 as u32;
    cast r0[19u32] into r5 as u32;
    cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[17u32] r0[18u32] r0[20u32] r5 r0[21u32] into r6 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_timeout_continue_v1 r6 into r7;
    async apply_timeout_continue_v1 r0 r1 r6 r7 into r8;
    output r8 as zgame_poker_betting_v1.aleo/apply_timeout_continue_v1.future;

finalize apply_timeout_continue_v1:
    input r0 as [field; 22u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/commit_timeout_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 4615022676156381687543585770692816880206621259211286650125038380327676990038field;
    assert.eq r0[3u32] r2.manifest_digest;
    assert.eq r0[4u32] r2.table_id;
    assert.eq r0[20u32] r2.transition_commitment;
    assert.eq r0[18u32] r2.post_overlay_root;
    cast r0[19u32] into r4 as u32;
    assert.eq r4 r2.timeout_blocks;
    get initialized[0u8] into r5;
    assert.eq r5 true;
    get betting_timeout_continue_vk[0u8] into r6;
    snark.verify r6 22u8 r0 r1 into r7;
    assert.eq r7 true;
    await r3;

function apply_bet_continue_v1:
    input r0 as [field; 24u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[5u32] into r4 as u32;
    cast r0[6u32] into r5 as u32;
    cast r0[7u32] into r6 as u32;
    cast r0[21u32] into r7 as u32;
    cast r0[2u32] r0[3u32] r0[4u32] r4 r5 r6 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[19u32] r0[20u32] r0[22u32] r7 r0[23u32] into r8 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r8 into r9;
    async apply_bet_continue_v1 r0 r1 r2 r3 r8 r9 into r10;
    output r10 as zgame_poker_betting_v1.aleo/apply_bet_continue_v1.future;

finalize apply_bet_continue_v1:
    input r0 as [field; 24u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r5 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 5130415359571785581192747215076295596261330805187666254750577422426312492917field;
    cast r0[0u32] r0[1u32] r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[14u32] r0[15u32] r0[16u32] r0[17u32] r0[18u32] r0[19u32] r0[20u32] r0[21u32] r0[22u32] r0[23u32] 0field into r6 as [field; 25u32];
    sign.verify r2 r3 r6 into r7;
    assert.eq r7 true;
    cast r3 into r8 as field;
    assert.eq r8 r0[15u32];
    assert.eq r0[3u32] r4.manifest_digest;
    assert.eq r0[4u32] r4.table_id;
    assert.eq r0[22u32] r4.transition_commitment;
    assert.eq r0[20u32] r4.post_overlay_root;
    cast r0[21u32] into r9 as u32;
    assert.eq r9 r4.timeout_blocks;
    get initialized[0u8] into r10;
    assert.eq r10 true;
    get bet_continue_vk[0u8] into r11;
    snark.verify r11 24u8 r0 r1 into r12;
    assert.eq r12 true;
    await r5;

function apply_raise_continue_v1:
    input r0 as [field; 24u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[5u32] into r4 as u32;
    cast r0[6u32] into r5 as u32;
    cast r0[7u32] into r6 as u32;
    cast r0[21u32] into r7 as u32;
    cast r0[2u32] r0[3u32] r0[4u32] r4 r5 r6 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[19u32] r0[20u32] r0[22u32] r7 r0[23u32] into r8 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r8 into r9;
    async apply_raise_continue_v1 r0 r1 r2 r3 r8 r9 into r10;
    output r10 as zgame_poker_betting_v1.aleo/apply_raise_continue_v1.future;

finalize apply_raise_continue_v1:
    input r0 as [field; 24u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r5 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2185583769112311089616017062770486119997526159349639281096823761637440474098field;
    cast r0[0u32] r0[1u32] r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[14u32] r0[15u32] r0[16u32] r0[17u32] r0[18u32] r0[19u32] r0[20u32] r0[21u32] r0[22u32] r0[23u32] 0field into r6 as [field; 25u32];
    sign.verify r2 r3 r6 into r7;
    assert.eq r7 true;
    cast r3 into r8 as field;
    assert.eq r8 r0[15u32];
    assert.eq r0[3u32] r4.manifest_digest;
    assert.eq r0[4u32] r4.table_id;
    assert.eq r0[22u32] r4.transition_commitment;
    assert.eq r0[20u32] r4.post_overlay_root;
    cast r0[21u32] into r9 as u32;
    assert.eq r9 r4.timeout_blocks;
    get initialized[0u8] into r10;
    assert.eq r10 true;
    get raise_continue_vk[0u8] into r11;
    snark.verify r11 24u8 r0 r1 into r12;
    assert.eq r12 true;
    await r5;

function apply_call_continue_v1:
    input r0 as [field; 23u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[5u32] into r4 as u32;
    cast r0[6u32] into r5 as u32;
    cast r0[7u32] into r6 as u32;
    cast r0[20u32] into r7 as u32;
    cast r0[2u32] r0[3u32] r0[4u32] r4 r5 r6 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[18u32] r0[19u32] r0[21u32] r7 r0[22u32] into r8 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r8 into r9;
    async apply_call_continue_v1 r0 r1 r2 r3 r8 r9 into r10;
    output r10 as zgame_poker_betting_v1.aleo/apply_call_continue_v1.future;

finalize apply_call_continue_v1:
    input r0 as [field; 23u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r5 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 4494705863644933165869688189556392462051418600133838910337539232496309330399field;
    sign.verify r2 r3 r0 into r6;
    assert.eq r6 true;
    cast r3 into r7 as field;
    assert.eq r7 r0[15u32];
    assert.eq r0[3u32] r4.manifest_digest;
    assert.eq r0[4u32] r4.table_id;
    assert.eq r0[21u32] r4.transition_commitment;
    assert.eq r0[19u32] r4.post_overlay_root;
    cast r0[20u32] into r8 as u32;
    assert.eq r8 r4.timeout_blocks;
    get initialized[0u8] into r9;
    assert.eq r9 true;
    get call_continue_vk[0u8] into r10;
    snark.verify r10 23u8 r0 r1 into r11;
    assert.eq r11 true;
    await r5;

function apply_check_round_advance_v1:
    input r0 as [field; 26u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as [field; 20u32].private;
    input r3 as [u8; 957u32].private;
    input r4 as signature.private;
    input r5 as address.private;
    cast r0[5u32] into r6 as u32;
    cast r0[6u32] into r7 as u32;
    cast r0[7u32] into r8 as u32;
    cast r0[23u32] into r9 as u32;
    cast r2[13u32] into r10 as u16;
    cast r0[2u32] r0[3u32] r0[4u32] r6 r7 r8 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[20u32] r0[21u32] r0[24u32] r9 r0[25u32] into r11 as zgame_poker_state_v1.aleo/head_effect_v1;
    cast r10 r2[14u32] r2[15u32] r2[16u32] r2[19u32] into r12 as zgame_poker_state_v1.aleo/round_overlay_effect_v1;
    call zgame_poker_state_v1.aleo/commit_round_advance_v1 r11 r12 into r13;
    async apply_check_round_advance_v1 r0 r1 r2 r3 r4 r5 r11 r12 r13 into r14;
    output r14 as zgame_poker_betting_v1.aleo/apply_check_round_advance_v1.future;

finalize apply_check_round_advance_v1:
    input r0 as [field; 26u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as [field; 20u32].public;
    input r3 as [u8; 957u32].public;
    input r4 as signature.public;
    input r5 as address.public;
    input r6 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r7 as zgame_poker_state_v1.aleo/round_overlay_effect_v1.public;
    input r8 as zgame_poker_state_v1.aleo/commit_round_advance_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 4284613503852971751481808009751430345220644497924583036700930448435594475432field;
    assert.eq r2[0u32] 1field;
    assert.eq r2[1u32] 1field;
    assert.eq r2[2u32] 4458557483882083577047481727720391172010558138276198857551543867181754736089field;
    cast r0[0u32] r0[1u32] r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[14u32] r0[15u32] r0[16u32] r0[17u32] r0[18u32] r0[19u32] r0[20u32] r0[21u32] r0[22u32] r0[23u32] r0[24u32] r0[25u32] 0field into r9 as [field; 27u32];
    sign.verify r4 r5 r9 into r10;
    assert.eq r10 true;
    cast r5 into r11 as field;
    assert.eq r11 r0[15u32];
    assert.eq r0[3u32] r2[3u32];
    assert.eq r0[4u32] r2[4u32];
    assert.eq r0[5u32] r2[5u32];
    assert.eq r0[6u32] r2[6u32];
    assert.eq r0[7u32] r2[7u32];
    assert.eq r0[8u32] r2[8u32];
    assert.eq r0[9u32] r2[9u32];
    assert.eq r0[10u32] r2[10u32];
    assert.eq r0[11u32] r2[11u32];
    assert.eq r0[16u32] r2[12u32];
    assert.eq r0[18u32] r2[13u32];
    assert.eq r0[19u32] r2[14u32];
    assert.eq r0[20u32] r2[15u32];
    assert.eq r0[21u32] r2[16u32];
    assert.eq r0[22u32] r2[19u32];
    assert.eq r0[23u32] r2[17u32];
    assert.eq r0[24u32] r2[18u32];
    assert.eq r0[25u32] r6.nullifier;
    assert.eq r2[19u32] r7.nullifier;
    assert.eq r0[3u32] r6.manifest_digest;
    assert.eq r0[4u32] r6.table_id;
    cast r0[18u32] into r12 as u16;
    assert.eq r12 r7.action_index;
    assert.eq r0[19u32] r7.opening_root;
    assert.eq r0[20u32] r7.pre_root;
    assert.eq r0[21u32] r7.post_root;
    assert.eq r0[24u32] r6.transition_commitment;
    cast r0[23u32] into r13 as u32;
    assert.eq r13 r6.timeout_blocks;
    get initialized[0u8] into r14;
    assert.eq r14 true;
    get check_round_advance_vk[0u8] into r15;
    snark.verify r15 26u8 r0 r1 into r16;
    assert.eq r16 true;
    get round_advance_overlay_vk[0u8] into r17;
    snark.verify r17 20u8 r2 r3 into r18;
    assert.eq r18 true;
    await r8;

function apply_call_round_advance_v1:
    input r0 as [field; 27u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as [field; 20u32].private;
    input r3 as [u8; 957u32].private;
    input r4 as signature.private;
    input r5 as address.private;
    cast r0[5u32] into r6 as u32;
    cast r0[6u32] into r7 as u32;
    cast r0[7u32] into r8 as u32;
    cast r0[24u32] into r9 as u32;
    cast r2[13u32] into r10 as u16;
    cast r0[2u32] r0[3u32] r0[4u32] r6 r7 r8 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[21u32] r0[22u32] r0[25u32] r9 r0[26u32] into r11 as zgame_poker_state_v1.aleo/head_effect_v1;
    cast r10 r2[14u32] r2[15u32] r2[16u32] r2[19u32] into r12 as zgame_poker_state_v1.aleo/round_overlay_effect_v1;
    call zgame_poker_state_v1.aleo/commit_round_advance_v1 r11 r12 into r13;
    async apply_call_round_advance_v1 r0 r1 r2 r3 r4 r5 r11 r12 r13 into r14;
    output r14 as zgame_poker_betting_v1.aleo/apply_call_round_advance_v1.future;

finalize apply_call_round_advance_v1:
    input r0 as [field; 27u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as [field; 20u32].public;
    input r3 as [u8; 957u32].public;
    input r4 as signature.public;
    input r5 as address.public;
    input r6 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r7 as zgame_poker_state_v1.aleo/round_overlay_effect_v1.public;
    input r8 as zgame_poker_state_v1.aleo/commit_round_advance_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 6943841444289861766136620021518679343915009862583245024857469339754075284299field;
    assert.eq r2[0u32] 1field;
    assert.eq r2[1u32] 1field;
    assert.eq r2[2u32] 2260799915083884048006833676720419101184487068777321984282587342988773060159field;
    sign.verify r4 r5 r0 into r9;
    assert.eq r9 true;
    cast r5 into r10 as field;
    assert.eq r10 r0[15u32];
    assert.eq r0[3u32] r2[3u32];
    assert.eq r0[4u32] r2[4u32];
    assert.eq r0[5u32] r2[5u32];
    assert.eq r0[6u32] r2[6u32];
    assert.eq r0[7u32] r2[7u32];
    assert.eq r0[8u32] r2[8u32];
    assert.eq r0[9u32] r2[9u32];
    assert.eq r0[10u32] r2[10u32];
    assert.eq r0[11u32] r2[11u32];
    assert.eq r0[17u32] r2[12u32];
    assert.eq r0[19u32] r2[13u32];
    assert.eq r0[20u32] r2[14u32];
    assert.eq r0[21u32] r2[15u32];
    assert.eq r0[22u32] r2[16u32];
    assert.eq r0[23u32] r2[19u32];
    assert.eq r0[24u32] r2[17u32];
    assert.eq r0[25u32] r2[18u32];
    assert.eq r0[26u32] r6.nullifier;
    assert.eq r2[19u32] r7.nullifier;
    assert.eq r0[3u32] r6.manifest_digest;
    assert.eq r0[4u32] r6.table_id;
    cast r0[19u32] into r11 as u16;
    assert.eq r11 r7.action_index;
    assert.eq r0[20u32] r7.opening_root;
    assert.eq r0[21u32] r7.pre_root;
    assert.eq r0[22u32] r7.post_root;
    assert.eq r0[25u32] r6.transition_commitment;
    cast r0[24u32] into r12 as u32;
    assert.eq r12 r6.timeout_blocks;
    get initialized[0u8] into r13;
    assert.eq r13 true;
    get call_round_advance_vk[0u8] into r14;
    snark.verify r14 27u8 r0 r1 into r15;
    assert.eq r15 true;
    get call_round_advance_overlay_vk[0u8] into r16;
    snark.verify r16 20u8 r2 r3 into r17;
    assert.eq r17 true;
    await r8;

function apply_reveal_complete_v1:
    input r0 as [field; 26u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[5u32] into r2 as u32;
    cast r0[6u32] into r3 as u32;
    cast r0[7u32] into r4 as u32;
    cast r0[22u32] into r5 as u32;
    cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[20u32] r0[21u32] r0[23u32] r5 r0[24u32] into r6 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_reveal_complete_v1 r6 into r7;
    async apply_reveal_complete_v1 r0 r1 r6 r7 into r8;
    output r8 as zgame_poker_betting_v1.aleo/apply_reveal_complete_v1.future;

finalize apply_reveal_complete_v1:
    input r0 as [field; 26u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/commit_reveal_complete_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 1302985404350567810857377696471969385519138416478652982376530117129572852103field;
    assert.eq r2.authority 0field;
    assert.eq r0[3u32] r2.manifest_digest;
    assert.eq r0[4u32] r2.table_id;
    assert.eq r0[20u32] r2.pre_overlay_root;
    assert.eq r0[21u32] r2.post_overlay_root;
    cast r0[22u32] into r4 as u32;
    assert.eq r4 r2.timeout_blocks;
    assert.eq r0[23u32] r2.transition_commitment;
    assert.eq r0[24u32] r2.nullifier;
    get initialized[0u8] into r5;
    assert.eq r5 true;
    get reveal_complete_initialized[0u8] into r6;
    assert.eq r6 true;
    get reveal_complete_vk[0u8] into r7;
    snark.verify r7 26u8 r0 r1 into r8;
    assert.eq r8 true;
    await r3;

function apply_fold_terminal_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[5u32] into r4 as u32;
    cast r0[6u32] into r5 as u32;
    cast r0[7u32] into r6 as u32;
    cast r0[26u32] into r7 as u32;
    cast r0[16u32] into r8 as u8;
    cast r0[2u32] r0[3u32] r0[4u32] r4 r5 r6 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[22u32] r0[23u32] r0[27u32] r7 r0[28u32] into r9 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;
    cast r8 r0[17u32] r0[24u32] r0[25u32] into r10 as zgame_poker_state_v1.aleo/terminal_receipt_effect_v1;
    call zgame_poker_state_v1.aleo/commit_terminal_v1 r9 r10 into r11;
    async apply_fold_terminal_v1 r0 r1 r2 r3 r9 r10 r11 into r12;
    output r12 as zgame_poker_betting_v1.aleo/apply_fold_terminal_v1.future;

finalize apply_fold_terminal_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/terminal_head_effect_v1.public;
    input r5 as zgame_poker_state_v1.aleo/terminal_receipt_effect_v1.public;
    input r6 as zgame_poker_state_v1.aleo/commit_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2060646700077060885679855032604027318225230040624514247203880439380246826273field;
    cast r0[0u32] r0[1u32] r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[14u32] r0[15u32] r0[16u32] r0[17u32] r0[18u32] r0[19u32] r0[20u32] r0[21u32] r0[22u32] r0[23u32] r0[24u32] r0[25u32] r0[26u32] r0[27u32] r0[28u32] 0field into r7 as [field; 30u32];
    sign.verify r2 r3 r7 into r8;
    assert.eq r8 true;
    cast r3 into r9 as field;
    assert.eq r9 r0[15u32];
    assert.eq r0[3u32] r4.manifest_digest;
    assert.eq r0[4u32] r4.table_id;
    cast r0[16u32] into r10 as u8;
    assert.eq r10 r5.winner_seat;
    assert.eq r0[17u32] r5.winner;
    assert.eq r0[22u32] r4.pre_overlay_root;
    assert.eq r0[23u32] r4.post_overlay_root;
    assert.eq r0[24u32] r5.custody_commitment;
    assert.eq r0[25u32] r5.settlement_commitment;
    cast r0[26u32] into r11 as u32;
    assert.eq r11 r4.timeout_blocks;
    assert.eq r0[27u32] r4.transition_commitment;
    assert.eq r0[28u32] r4.nullifier;
    get initialized[0u8] into r12;
    assert.eq r12 true;
    get fold_uncontested_terminal_vk[0u8] into r13;
    snark.verify r13 29u8 r0 r1 into r14;
    assert.eq r14 true;
    await r6;

function apply_timeout_terminal_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[5u32] into r2 as u32;
    cast r0[6u32] into r3 as u32;
    cast r0[7u32] into r4 as u32;
    cast r0[26u32] into r5 as u32;
    cast r0[16u32] into r6 as u8;
    cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[22u32] r0[23u32] r0[27u32] r5 r0[28u32] into r7 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;
    cast r6 r0[17u32] r0[24u32] r0[25u32] into r8 as zgame_poker_state_v1.aleo/terminal_receipt_effect_v1;
    call zgame_poker_state_v1.aleo/commit_timeout_terminal_v1 r7 r8 into r9;
    async apply_timeout_terminal_v1 r0 r1 r7 r8 r9 into r10;
    output r10 as zgame_poker_betting_v1.aleo/apply_timeout_terminal_v1.future;

finalize apply_timeout_terminal_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/terminal_head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/terminal_receipt_effect_v1.public;
    input r4 as zgame_poker_state_v1.aleo/commit_timeout_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 3498490032423792931322273838847555480954387760042886507967607738055619686169field;
    assert.eq r0[3u32] r2.manifest_digest;
    assert.eq r0[4u32] r2.table_id;
    cast r0[16u32] into r5 as u8;
    assert.eq r5 r3.winner_seat;
    assert.eq r0[17u32] r3.winner;
    assert.eq r0[24u32] r3.custody_commitment;
    assert.eq r0[25u32] r3.settlement_commitment;
    cast r0[26u32] into r6 as u32;
    assert.eq r6 r2.timeout_blocks;
    assert.eq r0[27u32] r2.transition_commitment;
    assert.eq r0[28u32] r2.nullifier;
    get initialized[0u8] into r7;
    assert.eq r7 true;
    get betting_timeout_terminal_vk[0u8] into r8;
    snark.verify r8 29u8 r0 r1 into r9;
    assert.eq r9 true;
    await r4;

function apply_next_hand_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[5u32] into r2 as u32;
    cast r0[6u32] into r3 as u32;
    cast r0[7u32] into r4 as u32;
    cast r0[8u32] into r5 as u32;
    cast r0[26u32] into r6 as u32;
    cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r5 r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[14u32] r0[22u32] r0[23u32] r0[24u32] r0[27u32] r6 r0[28u32] into r7 as zgame_poker_state_v1.aleo/next_hand_effect_v1;
    call zgame_poker_state_v1.aleo/commit_next_hand_v1 r7 into r8;
    async apply_next_hand_v1 r0 r1 r7 r8 into r9;
    output r9 as zgame_poker_betting_v1.aleo/apply_next_hand_v1.future;

finalize apply_next_hand_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/next_hand_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/commit_next_hand_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 6812570454056828602642922786296089244090675108556736935127632998523440450954field;
    assert.eq r0[3u32] r2.manifest_digest;
    assert.eq r0[4u32] r2.table_id;
    cast r0[5u32] into r4 as u32;
    cast r0[6u32] into r5 as u32;
    cast r0[7u32] into r6 as u32;
    cast r0[8u32] into r7 as u32;
    assert.eq r4 r2.pre_hand_id;
    assert.eq r5 r2.post_hand_id;
    assert.eq r6 r2.pre_seq;
    assert.eq r7 r2.post_seq;
    assert.eq r0[22u32] r2.pre_overlay_root;
    assert.eq r0[23u32] r2.post_overlay_root;
    assert.eq r0[24u32] r2.overlay_opening_root;
    cast r0[26u32] into r8 as u32;
    assert.eq r8 r2.timeout_blocks;
    assert.eq r0[27u32] r2.transition_commitment;
    assert.eq r0[28u32] r2.nullifier;
    get initialized[0u8] into r9;
    assert.eq r9 true;
    get next_hand_vk[0u8] into r10;
    snark.verify r10 29u8 r0 r1 into r11;
    assert.eq r11 true;
    await r3;

function apply_showdown_ready_v1:
    input r0 as [field; 26u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[5u32] into r2 as u32;
    cast r0[6u32] into r3 as u32;
    cast r0[7u32] into r4 as u32;
    cast r0[23u32] into r5 as u32;
    cast r0[15u32] into r6 as u16;
    cast r0[16u32] into r7 as u16;
    cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[21u32] r0[22u32] r0[24u32] r5 r0[25u32] into r8 as zgame_poker_state_v1.aleo/head_effect_v1;
    cast r6 r7 r0[17u32] r0[21u32] r0[22u32] into r9 as zgame_poker_state_v1.aleo/ready_overlay_effect_v1;
    call zgame_poker_state_v1.aleo/commit_showdown_ready_v1 r8 r9 into r10;
    async apply_showdown_ready_v1 r0 r1 r8 r9 r10 into r11;
    output r11 as zgame_poker_betting_v1.aleo/apply_showdown_ready_v1.future;

finalize apply_showdown_ready_v1:
    input r0 as [field; 26u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/ready_overlay_effect_v1.public;
    input r4 as zgame_poker_state_v1.aleo/commit_showdown_ready_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 1372660991312484414881988564313880939162175633345690096408763966542000169927field;
    assert.eq r2.authority 0field;
    assert.eq r0[3u32] r2.manifest_digest;
    assert.eq r0[4u32] r2.table_id;
    assert.eq r0[8u32] r2.pre_state_root;
    assert.eq r0[9u32] r2.post_state_root;
    cast r0[15u32] into r5 as u16;
    cast r0[16u32] into r6 as u16;
    assert.eq r5 r3.pre_action_index;
    assert.eq r6 r3.post_action_index;
    assert.eq r0[17u32] r3.opening_root;
    assert.eq r0[21u32] r3.pre_root;
    assert.eq r0[22u32] r3.post_root;
    cast r0[23u32] into r7 as u32;
    assert.eq r7 r2.timeout_blocks;
    assert.eq r0[24u32] r2.transition_commitment;
    assert.eq r0[25u32] r2.nullifier;
    get initialized[0u8] into r8;
    assert.eq r8 true;
    get showdown_ready_vk[0u8] into r9;
    snark.verify r9 26u8 r0 r1 into r10;
    assert.eq r10 true;
    await r4;

function apply_showdown_ready_rit_v1:
    input r0 as [field; 26u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[5u32] into r2 as u32;
    cast r0[6u32] into r3 as u32;
    cast r0[7u32] into r4 as u32;
    cast r0[23u32] into r5 as u32;
    cast r0[15u32] into r6 as u16;
    cast r0[16u32] into r7 as u16;
    cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[21u32] r0[22u32] r0[24u32] r5 r0[25u32] into r8 as zgame_poker_state_v1.aleo/head_effect_v1;
    cast r6 r7 r0[17u32] r0[21u32] r0[22u32] into r9 as zgame_poker_state_v1.aleo/ready_overlay_effect_v1;
    call zgame_poker_state_v1.aleo/commit_showdown_ready_v1 r8 r9 into r10;
    async apply_showdown_ready_rit_v1 r0 r1 r8 r9 r10 into r11;
    output r11 as zgame_poker_betting_v1.aleo/apply_showdown_ready_rit_v1.future;

finalize apply_showdown_ready_rit_v1:
    input r0 as [field; 26u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/ready_overlay_effect_v1.public;
    input r4 as zgame_poker_state_v1.aleo/commit_showdown_ready_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2828320991027485473579011171465525859718341145397755844249561717541563160681field;
    assert.eq r2.authority 0field;
    assert.eq r0[3u32] r2.manifest_digest;
    assert.eq r0[4u32] r2.table_id;
    assert.eq r0[8u32] r2.pre_state_root;
    assert.eq r0[9u32] r2.post_state_root;
    cast r0[15u32] into r5 as u16;
    cast r0[16u32] into r6 as u16;
    assert.eq r5 r3.pre_action_index;
    assert.eq r6 r3.post_action_index;
    assert.eq r0[17u32] r3.opening_root;
    assert.eq r0[21u32] r3.pre_root;
    assert.eq r0[22u32] r3.post_root;
    cast r0[23u32] into r7 as u32;
    assert.eq r7 r2.timeout_blocks;
    assert.eq r0[24u32] r2.transition_commitment;
    assert.eq r0[25u32] r2.nullifier;
    get initialized[0u8] into r8;
    assert.eq r8 true;
    get showdown_ready_rit_vk[0u8] into r9;
    snark.verify r9 26u8 r0 r1 into r10;
    assert.eq r10 true;
    await r4;

function apply_showdown_terminal_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[5u32] into r2 as u32;
    cast r0[6u32] into r3 as u32;
    cast r0[7u32] into r4 as u32;
    cast r0[26u32] into r5 as u32;
    cast r0[13u32] into r6 as u16;
    cast r0[14u32] into r7 as u64;
    cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[22u32] r0[23u32] r0[27u32] r5 r0[28u32] into r8 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;
    cast r6 r7 r0[19u32] r0[20u32] r0[24u32] r0[25u32] into r9 as zgame_poker_state_v1.aleo/showdown_receipt_effect_v1;
    call zgame_poker_state_v1.aleo/commit_showdown_terminal_v1 r8 r9 into r10;
    async apply_showdown_terminal_v1 r0 r1 r8 r9 r10 into r11;
    output r11 as zgame_poker_betting_v1.aleo/apply_showdown_terminal_v1.future;

finalize apply_showdown_terminal_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/terminal_head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/showdown_receipt_effect_v1.public;
    input r4 as zgame_poker_state_v1.aleo/commit_showdown_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 13313932744336215547354108929284637242758480382972043500645935275090799858field;
    assert.eq r0[3u32] r2.manifest_digest;
    assert.eq r0[4u32] r2.table_id;
    cast r0[13u32] into r5 as u16;
    cast r0[14u32] into r6 as u64;
    assert.eq r5 r3.winner_mask;
    assert.eq r6 r3.gross_pot;
    assert.eq r0[19u32] r3.ranks_root;
    assert.eq r0[20u32] r3.payouts_root;
    assert.eq r0[22u32] r2.pre_overlay_root;
    assert.eq r0[23u32] r2.post_overlay_root;
    assert.eq r0[24u32] r3.custody_commitment;
    assert.eq r0[25u32] r3.settlement_commitment;
    cast r0[26u32] into r7 as u32;
    assert.eq r7 r2.timeout_blocks;
    assert.eq r0[27u32] r2.transition_commitment;
    assert.eq r0[28u32] r2.nullifier;
    get initialized[0u8] into r8;
    assert.eq r8 true;
    get showdown_terminal_vk[0u8] into r9;
    snark.verify r9 29u8 r0 r1 into r10;
    assert.eq r10 true;
    await r4;

function apply_showdown_terminal_rit_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[5u32] into r2 as u32;
    cast r0[6u32] into r3 as u32;
    cast r0[7u32] into r4 as u32;
    cast r0[26u32] into r5 as u32;
    cast r0[13u32] into r6 as u16;
    cast r0[14u32] into r7 as u64;
    cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[22u32] r0[23u32] r0[27u32] r5 r0[28u32] into r8 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;
    cast r6 r7 r0[19u32] r0[20u32] r0[24u32] r0[25u32] into r9 as zgame_poker_state_v1.aleo/showdown_receipt_effect_v1;
    call zgame_poker_state_v1.aleo/commit_showdown_terminal_v1 r8 r9 into r10;
    async apply_showdown_terminal_rit_v1 r0 r1 r8 r9 r10 into r11;
    output r11 as zgame_poker_betting_v1.aleo/apply_showdown_terminal_rit_v1.future;

finalize apply_showdown_terminal_rit_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/terminal_head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/showdown_receipt_effect_v1.public;
    input r4 as zgame_poker_state_v1.aleo/commit_showdown_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2751625434323481196063622576293135158718434120731572714027493519507897316939field;
    assert.eq r0[3u32] r2.manifest_digest;
    assert.eq r0[4u32] r2.table_id;
    cast r0[13u32] into r5 as u16;
    cast r0[14u32] into r6 as u64;
    assert.eq r5 r3.winner_mask;
    assert.eq r6 r3.gross_pot;
    assert.eq r0[19u32] r3.ranks_root;
    assert.eq r0[20u32] r3.payouts_root;
    assert.eq r0[22u32] r2.pre_overlay_root;
    assert.eq r0[23u32] r2.post_overlay_root;
    assert.eq r0[24u32] r3.custody_commitment;
    assert.eq r0[25u32] r3.settlement_commitment;
    cast r0[26u32] into r7 as u32;
    assert.eq r7 r2.timeout_blocks;
    assert.eq r0[27u32] r2.transition_commitment;
    assert.eq r0[28u32] r2.nullifier;
    get initialized[0u8] into r8;
    assert.eq r8 true;
    get showdown_terminal_rit_vk[0u8] into r9;
    snark.verify r9 29u8 r0 r1 into r10;
    assert.eq r10 true;
    await r4;
