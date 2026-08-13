// Independently keyed Aleo-native incremental betting relations.

import zgame_poker_state_v1.aleo;

program zgame_poker_betting_v1.aleo;

mapping initialized:
    key as u8.public;
    value as boolean.public;

mapping protocol_admin:
    key as u8.public;
    value as address.public;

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

function apply_check_continue_v1:
    input r0 as [field; 22u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[17u32] r0[18u32] r0[20u32] r0[19u32] r0[21u32] into r4 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r4 into r5;
    async apply_check_continue_v1 r0 r1 r2 r3 r5 into r6;
    output r6 as zgame_poker_betting_v1.aleo/apply_check_continue_v1.future;

finalize apply_check_continue_v1:
    input r0 as [field; 22u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2196074316450661477560304497240431909957832112277340986806098728335793966066field;
    sign.verify r2 r3 r0 into r5;
    assert.eq r5 true;
    cast r3 into r6 as field;
    assert.eq r6 r0[15u32];
    assert.eq r0[3u32] r4.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r4.arguments[0u32].table_id;
    assert.eq r0[20u32] r4.arguments[0u32].transition_commitment;
    assert.eq r0[18u32] r4.arguments[0u32].post_overlay_root;
    assert.eq r0[19u32] r4.arguments[0u32].timeout_blocks;
    get initialized[0u8] into r7;
    assert.eq r7 true;
    get check_continue_vk[0u8] into r8;
    snark.verify r8 22u8 r0 r1 into r9;
    assert.eq r9 true;
    await r4;

function apply_fold_continue_v1:
    input r0 as [field; 22u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[17u32] r0[18u32] r0[20u32] r0[19u32] r0[21u32] into r4 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r4 into r5;
    async apply_fold_continue_v1 r0 r1 r2 r3 r5 into r6;
    output r6 as zgame_poker_betting_v1.aleo/apply_fold_continue_v1.future;

finalize apply_fold_continue_v1:
    input r0 as [field; 22u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 4494650651149765053137180229811962860306103056605329934752010674760384078303field;
    sign.verify r2 r3 r0 into r5;
    assert.eq r5 true;
    cast r3 into r6 as field;
    assert.eq r6 r0[15u32];
    assert.eq r0[3u32] r4.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r4.arguments[0u32].table_id;
    assert.eq r0[20u32] r4.arguments[0u32].transition_commitment;
    assert.eq r0[18u32] r4.arguments[0u32].post_overlay_root;
    assert.eq r0[19u32] r4.arguments[0u32].timeout_blocks;
    get initialized[0u8] into r7;
    assert.eq r7 true;
    get fold_continue_vk[0u8] into r8;
    snark.verify r8 22u8 r0 r1 into r9;
    assert.eq r9 true;
    await r4;

function apply_timeout_continue_v1:
    input r0 as [field; 22u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[17u32] r0[18u32] r0[20u32] r0[19u32] r0[21u32] into r2 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_timeout_continue_v1 r2 into r3;
    async apply_timeout_continue_v1 r0 r1 r3 into r4;
    output r4 as zgame_poker_betting_v1.aleo/apply_timeout_continue_v1.future;

finalize apply_timeout_continue_v1:
    input r0 as [field; 22u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/commit_timeout_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 4615022676156381687543585770692816880206621259211286650125038380327676990038field;
    assert.eq r0[3u32] r2.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r2.arguments[0u32].table_id;
    assert.eq r0[20u32] r2.arguments[0u32].transition_commitment;
    assert.eq r0[18u32] r2.arguments[0u32].post_overlay_root;
    assert.eq r0[19u32] r2.arguments[0u32].timeout_blocks;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get betting_timeout_continue_vk[0u8] into r4;
    snark.verify r4 22u8 r0 r1 into r5;
    assert.eq r5 true;
    await r2;

function apply_bet_continue_v1:
    input r0 as [field; 24u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[19u32] r0[20u32] r0[22u32] r0[21u32] r0[23u32] into r4 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r4 into r5;
    async apply_bet_continue_v1 r0 r1 r2 r3 r5 into r6;
    output r6 as zgame_poker_betting_v1.aleo/apply_bet_continue_v1.future;

finalize apply_bet_continue_v1:
    input r0 as [field; 24u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 5130415359571785581192747215076295596261330805187666254750577422426312492917field;
    sign.verify r2 r3 r0 into r5;
    assert.eq r5 true;
    cast r3 into r6 as field;
    assert.eq r6 r0[15u32];
    assert.eq r0[3u32] r4.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r4.arguments[0u32].table_id;
    assert.eq r0[22u32] r4.arguments[0u32].transition_commitment;
    assert.eq r0[20u32] r4.arguments[0u32].post_overlay_root;
    assert.eq r0[21u32] r4.arguments[0u32].timeout_blocks;
    get initialized[0u8] into r7;
    assert.eq r7 true;
    get bet_continue_vk[0u8] into r8;
    snark.verify r8 24u8 r0 r1 into r9;
    assert.eq r9 true;
    await r4;

function apply_raise_continue_v1:
    input r0 as [field; 24u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[19u32] r0[20u32] r0[22u32] r0[21u32] r0[23u32] into r4 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r4 into r5;
    async apply_raise_continue_v1 r0 r1 r2 r3 r5 into r6;
    output r6 as zgame_poker_betting_v1.aleo/apply_raise_continue_v1.future;

finalize apply_raise_continue_v1:
    input r0 as [field; 24u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2185583769112311089616017062770486119997526159349639281096823761637440474098field;
    sign.verify r2 r3 r0 into r5;
    assert.eq r5 true;
    cast r3 into r6 as field;
    assert.eq r6 r0[15u32];
    assert.eq r0[3u32] r4.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r4.arguments[0u32].table_id;
    assert.eq r0[22u32] r4.arguments[0u32].transition_commitment;
    assert.eq r0[20u32] r4.arguments[0u32].post_overlay_root;
    assert.eq r0[21u32] r4.arguments[0u32].timeout_blocks;
    get initialized[0u8] into r7;
    assert.eq r7 true;
    get raise_continue_vk[0u8] into r8;
    snark.verify r8 24u8 r0 r1 into r9;
    assert.eq r9 true;
    await r4;

function apply_call_continue_v1:
    input r0 as [field; 23u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[18u32] r0[19u32] r0[21u32] r0[20u32] r0[22u32] into r4 as zgame_poker_state_v1.aleo/head_effect_v1;
    call zgame_poker_state_v1.aleo/commit_head_continue_v1 r4 into r5;
    async apply_call_continue_v1 r0 r1 r2 r3 r5 into r6;
    output r6 as zgame_poker_betting_v1.aleo/apply_call_continue_v1.future;

finalize apply_call_continue_v1:
    input r0 as [field; 23u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 4494705863644933165869688189556392462051418600133838910337539232496309330399field;
    sign.verify r2 r3 r0 into r5;
    assert.eq r5 true;
    cast r3 into r6 as field;
    assert.eq r6 r0[15u32];
    assert.eq r0[3u32] r4.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r4.arguments[0u32].table_id;
    assert.eq r0[21u32] r4.arguments[0u32].transition_commitment;
    assert.eq r0[19u32] r4.arguments[0u32].post_overlay_root;
    assert.eq r0[20u32] r4.arguments[0u32].timeout_blocks;
    get initialized[0u8] into r7;
    assert.eq r7 true;
    get call_continue_vk[0u8] into r8;
    snark.verify r8 23u8 r0 r1 into r9;
    assert.eq r9 true;
    await r4;

function apply_check_round_advance_v1:
    input r0 as [field; 26u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as [field; 20u32].private;
    input r3 as [u8; 957u32].private;
    input r4 as signature.private;
    input r5 as address.private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[20u32] r0[21u32] r0[24u32] r0[23u32] r0[25u32] into r6 as zgame_poker_state_v1.aleo/head_effect_v1;
    cast r2[13u32] r2[14u32] r2[15u32] r2[16u32] r2[19u32] into r7 as zgame_poker_state_v1.aleo/round_overlay_effect_v1;
    call zgame_poker_state_v1.aleo/commit_round_advance_v1 r6 r7 into r8;
    async apply_check_round_advance_v1 r0 r1 r2 r3 r4 r5 r8 into r9;
    output r9 as zgame_poker_betting_v1.aleo/apply_check_round_advance_v1.future;

finalize apply_check_round_advance_v1:
    input r0 as [field; 26u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as [field; 20u32].public;
    input r3 as [u8; 957u32].public;
    input r4 as signature.public;
    input r5 as address.public;
    input r6 as zgame_poker_state_v1.aleo/commit_round_advance_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 750978769462983254108876453889213332529001917436738090866509297286523632823field;
    assert.eq r2[0u32] 1field;
    assert.eq r2[1u32] 1field;
    assert.eq r2[2u32] 5091620825226434344380157886598323865185770551916245948769277240705984973049field;
    sign.verify r4 r5 r0 into r7;
    assert.eq r7 true;
    cast r5 into r8 as field;
    assert.eq r8 r0[15u32];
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
    assert.eq r0[25u32] r6.arguments[0u32].nullifier;
    assert.eq r2[19u32] r6.arguments[1u32].nullifier;
    assert.eq r0[3u32] r6.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r6.arguments[0u32].table_id;
    assert.eq r0[18u32] r6.arguments[1u32].action_index;
    assert.eq r0[19u32] r6.arguments[1u32].opening_root;
    assert.eq r0[20u32] r6.arguments[1u32].pre_root;
    assert.eq r0[21u32] r6.arguments[1u32].post_root;
    assert.eq r0[24u32] r6.arguments[0u32].transition_commitment;
    assert.eq r0[23u32] r6.arguments[0u32].timeout_blocks;
    get initialized[0u8] into r9;
    assert.eq r9 true;
    get check_round_advance_vk[0u8] into r10;
    snark.verify r10 26u8 r0 r1 into r11;
    assert.eq r11 true;
    get round_advance_overlay_vk[0u8] into r12;
    snark.verify r12 20u8 r2 r3 into r13;
    assert.eq r13 true;
    await r6;

function apply_fold_terminal_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    input r2 as signature.private;
    input r3 as address.private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[15u32] r0[22u32] r0[23u32] r0[27u32] r0[26u32] r0[28u32] into r4 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;
    cast r0[16u32] r0[17u32] r0[24u32] r0[25u32] into r5 as zgame_poker_state_v1.aleo/terminal_receipt_effect_v1;
    call zgame_poker_state_v1.aleo/commit_terminal_v1 r4 r5 into r6;
    async apply_fold_terminal_v1 r0 r1 r2 r3 r6 into r7;
    output r7 as zgame_poker_betting_v1.aleo/apply_fold_terminal_v1.future;

finalize apply_fold_terminal_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as signature.public;
    input r3 as address.public;
    input r4 as zgame_poker_state_v1.aleo/commit_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2060646700077060885679855032604027318225230040624514247203880439380246826273field;
    sign.verify r2 r3 r0 into r5;
    assert.eq r5 true;
    cast r3 into r6 as field;
    assert.eq r6 r0[15u32];
    assert.eq r0[3u32] r4.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r4.arguments[0u32].table_id;
    assert.eq r0[16u32] r4.arguments[1u32].winner_seat;
    assert.eq r0[17u32] r4.arguments[1u32].winner;
    assert.eq r0[22u32] r4.arguments[0u32].pre_overlay_root;
    assert.eq r0[23u32] r4.arguments[0u32].post_overlay_root;
    assert.eq r0[24u32] r4.arguments[1u32].custody_commitment;
    assert.eq r0[25u32] r4.arguments[1u32].settlement_commitment;
    assert.eq r0[26u32] r4.arguments[0u32].timeout_blocks;
    assert.eq r0[27u32] r4.arguments[0u32].transition_commitment;
    assert.eq r0[28u32] r4.arguments[0u32].nullifier;
    get initialized[0u8] into r7;
    assert.eq r7 true;
    get fold_uncontested_terminal_vk[0u8] into r8;
    snark.verify r8 29u8 r0 r1 into r9;
    assert.eq r9 true;
    await r4;

function apply_timeout_terminal_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[22u32] r0[23u32] r0[27u32] r0[26u32] r0[28u32] into r2 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;
    cast r0[16u32] r0[17u32] r0[24u32] r0[25u32] into r3 as zgame_poker_state_v1.aleo/terminal_receipt_effect_v1;
    call zgame_poker_state_v1.aleo/commit_timeout_terminal_v1 r2 r3 into r4;
    async apply_timeout_terminal_v1 r0 r1 r4 into r5;
    output r5 as zgame_poker_betting_v1.aleo/apply_timeout_terminal_v1.future;

finalize apply_timeout_terminal_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/commit_timeout_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 3498490032423792931322273838847555480954387760042886507967607738055619686169field;
    assert.eq r0[3u32] r2.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r2.arguments[0u32].table_id;
    assert.eq r0[16u32] r2.arguments[1u32].winner_seat;
    assert.eq r0[17u32] r2.arguments[1u32].winner;
    assert.eq r0[24u32] r2.arguments[1u32].custody_commitment;
    assert.eq r0[25u32] r2.arguments[1u32].settlement_commitment;
    assert.eq r0[26u32] r2.arguments[0u32].timeout_blocks;
    assert.eq r0[27u32] r2.arguments[0u32].transition_commitment;
    assert.eq r0[28u32] r2.arguments[0u32].nullifier;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get betting_timeout_terminal_vk[0u8] into r4;
    snark.verify r4 29u8 r0 r1 into r5;
    assert.eq r5 true;
    await r2;

function apply_next_hand_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] r0[14u32] r0[22u32] r0[23u32] r0[24u32] r0[27u32] r0[26u32] r0[28u32] into r2 as zgame_poker_state_v1.aleo/next_hand_effect_v1;
    call zgame_poker_state_v1.aleo/commit_next_hand_v1 r2 into r3;
    async apply_next_hand_v1 r0 r1 r3 into r4;
    output r4 as zgame_poker_betting_v1.aleo/apply_next_hand_v1.future;

finalize apply_next_hand_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/commit_next_hand_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 4527295845760670668854292486541022158403906197089757369768595729275788189842field;
    assert.eq r0[3u32] r2.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r2.arguments[0u32].table_id;
    assert.eq r0[5u32] r2.arguments[0u32].pre_hand_id;
    assert.eq r0[6u32] r2.arguments[0u32].post_hand_id;
    assert.eq r0[7u32] r2.arguments[0u32].pre_seq;
    assert.eq r0[8u32] r2.arguments[0u32].post_seq;
    assert.eq r0[22u32] r2.arguments[0u32].pre_overlay_root;
    assert.eq r0[23u32] r2.arguments[0u32].post_overlay_root;
    assert.eq r0[24u32] r2.arguments[0u32].overlay_opening_root;
    assert.eq r0[26u32] r2.arguments[0u32].timeout_blocks;
    assert.eq r0[27u32] r2.arguments[0u32].transition_commitment;
    assert.eq r0[28u32] r2.arguments[0u32].nullifier;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get next_hand_vk[0u8] into r4;
    snark.verify r4 29u8 r0 r1 into r5;
    assert.eq r5 true;
    await r2;

function apply_showdown_ready_v1:
    input r0 as [field; 25u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] 0field r0[20u32] r0[21u32] r0[23u32] r0[22u32] r0[24u32] into r2 as zgame_poker_state_v1.aleo/head_effect_v1;
    cast r0[14u32] r0[15u32] r0[16u32] r0[20u32] r0[21u32] into r3 as zgame_poker_state_v1.aleo/ready_overlay_effect_v1;
    call zgame_poker_state_v1.aleo/commit_showdown_ready_v1 r2 r3 into r4;
    async apply_showdown_ready_v1 r0 r1 r4 into r5;
    output r5 as zgame_poker_betting_v1.aleo/apply_showdown_ready_v1.future;

finalize apply_showdown_ready_v1:
    input r0 as [field; 25u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/commit_showdown_ready_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 5092244714223111285689941580354500928786500548667024715579132484263926707282field;
    assert.eq r2.arguments[0u32].authority 0field;
    assert.eq r0[3u32] r2.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r2.arguments[0u32].table_id;
    assert.eq r0[8u32] r2.arguments[0u32].pre_state_root;
    assert.eq r0[8u32] r2.arguments[0u32].post_state_root;
    assert.eq r0[14u32] r2.arguments[1u32].pre_action_index;
    assert.eq r0[15u32] r2.arguments[1u32].post_action_index;
    assert.eq r0[16u32] r2.arguments[1u32].opening_root;
    assert.eq r0[20u32] r2.arguments[1u32].pre_root;
    assert.eq r0[21u32] r2.arguments[1u32].post_root;
    assert.eq r0[22u32] r2.arguments[0u32].timeout_blocks;
    assert.eq r0[23u32] r2.arguments[0u32].transition_commitment;
    assert.eq r0[24u32] r2.arguments[0u32].nullifier;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get showdown_ready_vk[0u8] into r4;
    snark.verify r4 25u8 r0 r1 into r5;
    assert.eq r5 true;
    await r2;

function apply_showdown_ready_rit_v1:
    input r0 as [field; 25u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] 0field r0[20u32] r0[21u32] r0[23u32] r0[22u32] r0[24u32] into r2 as zgame_poker_state_v1.aleo/head_effect_v1;
    cast r0[14u32] r0[15u32] r0[16u32] r0[20u32] r0[21u32] into r3 as zgame_poker_state_v1.aleo/ready_overlay_effect_v1;
    call zgame_poker_state_v1.aleo/commit_showdown_ready_v1 r2 r3 into r4;
    async apply_showdown_ready_rit_v1 r0 r1 r4 into r5;
    output r5 as zgame_poker_betting_v1.aleo/apply_showdown_ready_rit_v1.future;

finalize apply_showdown_ready_rit_v1:
    input r0 as [field; 25u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/commit_showdown_ready_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2563107729633599737917162762864339238636600083658522952125552115048995050082field;
    assert.eq r2.arguments[0u32].authority 0field;
    assert.eq r0[3u32] r2.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r2.arguments[0u32].table_id;
    assert.eq r0[8u32] r2.arguments[0u32].pre_state_root;
    assert.eq r0[8u32] r2.arguments[0u32].post_state_root;
    assert.eq r0[14u32] r2.arguments[1u32].pre_action_index;
    assert.eq r0[15u32] r2.arguments[1u32].post_action_index;
    assert.eq r0[16u32] r2.arguments[1u32].opening_root;
    assert.eq r0[20u32] r2.arguments[1u32].pre_root;
    assert.eq r0[21u32] r2.arguments[1u32].post_root;
    assert.eq r0[22u32] r2.arguments[0u32].timeout_blocks;
    assert.eq r0[23u32] r2.arguments[0u32].transition_commitment;
    assert.eq r0[24u32] r2.arguments[0u32].nullifier;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get showdown_ready_rit_vk[0u8] into r4;
    snark.verify r4 25u8 r0 r1 into r5;
    assert.eq r5 true;
    await r2;

function apply_showdown_terminal_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[22u32] r0[23u32] r0[27u32] r0[26u32] r0[28u32] into r2 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;
    cast r0[13u32] r0[14u32] r0[19u32] r0[20u32] r0[24u32] r0[25u32] into r3 as zgame_poker_state_v1.aleo/showdown_receipt_effect_v1;
    call zgame_poker_state_v1.aleo/commit_showdown_terminal_v1 r2 r3 into r4;
    async apply_showdown_terminal_v1 r0 r1 r4 into r5;
    output r5 as zgame_poker_betting_v1.aleo/apply_showdown_terminal_v1.future;

finalize apply_showdown_terminal_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/commit_showdown_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 13313932744336215547354108929284637242758480382972043500645935275090799858field;
    assert.eq r0[3u32] r2.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r2.arguments[0u32].table_id;
    assert.eq r0[13u32] r2.arguments[1u32].winner_mask;
    assert.eq r0[14u32] r2.arguments[1u32].gross_pot;
    assert.eq r0[19u32] r2.arguments[1u32].ranks_root;
    assert.eq r0[20u32] r2.arguments[1u32].payouts_root;
    assert.eq r0[22u32] r2.arguments[0u32].pre_overlay_root;
    assert.eq r0[23u32] r2.arguments[0u32].post_overlay_root;
    assert.eq r0[24u32] r2.arguments[1u32].custody_commitment;
    assert.eq r0[25u32] r2.arguments[1u32].settlement_commitment;
    assert.eq r0[26u32] r2.arguments[0u32].timeout_blocks;
    assert.eq r0[27u32] r2.arguments[0u32].transition_commitment;
    assert.eq r0[28u32] r2.arguments[0u32].nullifier;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get showdown_terminal_vk[0u8] into r4;
    snark.verify r4 29u8 r0 r1 into r5;
    assert.eq r5 true;
    await r2;

function apply_showdown_terminal_rit_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[2u32] r0[3u32] r0[4u32] r0[5u32] r0[6u32] r0[7u32] r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[22u32] r0[23u32] r0[27u32] r0[26u32] r0[28u32] into r2 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;
    cast r0[13u32] r0[14u32] r0[19u32] r0[20u32] r0[24u32] r0[25u32] into r3 as zgame_poker_state_v1.aleo/showdown_receipt_effect_v1;
    call zgame_poker_state_v1.aleo/commit_showdown_terminal_v1 r2 r3 into r4;
    async apply_showdown_terminal_rit_v1 r0 r1 r4 into r5;
    output r5 as zgame_poker_betting_v1.aleo/apply_showdown_terminal_rit_v1.future;

finalize apply_showdown_terminal_rit_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/commit_showdown_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 2751625434323481196063622576293135158718434120731572714027493519507897316939field;
    assert.eq r0[3u32] r2.arguments[0u32].manifest_digest;
    assert.eq r0[4u32] r2.arguments[0u32].table_id;
    assert.eq r0[13u32] r2.arguments[1u32].winner_mask;
    assert.eq r0[14u32] r2.arguments[1u32].gross_pot;
    assert.eq r0[19u32] r2.arguments[1u32].ranks_root;
    assert.eq r0[20u32] r2.arguments[1u32].payouts_root;
    assert.eq r0[22u32] r2.arguments[0u32].pre_overlay_root;
    assert.eq r0[23u32] r2.arguments[0u32].post_overlay_root;
    assert.eq r0[24u32] r2.arguments[1u32].custody_commitment;
    assert.eq r0[25u32] r2.arguments[1u32].settlement_commitment;
    assert.eq r0[26u32] r2.arguments[0u32].timeout_blocks;
    assert.eq r0[27u32] r2.arguments[0u32].transition_commitment;
    assert.eq r0[28u32] r2.arguments[0u32].nullifier;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get showdown_terminal_rit_vk[0u8] into r4;
    snark.verify r4 29u8 r0 r1 into r5;
    assert.eq r5 true;
    await r2;
