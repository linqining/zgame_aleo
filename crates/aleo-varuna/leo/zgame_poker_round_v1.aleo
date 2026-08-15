// Independently keyed Aleo-native incremental betting relations.

import zgame_poker_state_v1.aleo;

program zgame_poker_round_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;

mapping protocol_admin:
    key as u8.public;
    value as address.public;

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

mapping fold_uncontested_terminal_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function initialize_round_v1:
    input r0 as [u8; 673u32].private;
    input r1 as [u8; 673u32].private;
    input r2 as [u8; 673u32].private;
    input r3 as [u8; 673u32].private;
    input r4 as [u8; 673u32].private;
    async initialize_round_v1 r0 r1 r2 r3 r4 self.caller into r5;
    output r5 as zgame_poker_round_v1.aleo/initialize_round_v1.future;

finalize initialize_round_v1:
    input r0 as [u8; 673u32].public;
    input r1 as [u8; 673u32].public;
    input r2 as [u8; 673u32].public;
    input r3 as [u8; 673u32].public;
    input r4 as [u8; 673u32].public;
    input r5 as address.public;
    get.or_use initialized[0u8] false into r6;
    assert.eq r6 false;
    set r0 into check_round_advance_vk[0u8];
    set r1 into round_advance_overlay_vk[0u8];
    set r2 into call_round_advance_vk[0u8];
    set r3 into call_round_advance_overlay_vk[0u8];
    set r4 into fold_uncontested_terminal_vk[0u8];
    set r5 into protocol_admin[0u8];
    set true into initialized[0u8];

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
    output r14 as zgame_poker_round_v1.aleo/apply_check_round_advance_v1.future;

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
    output r14 as zgame_poker_round_v1.aleo/apply_call_round_advance_v1.future;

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
    output r12 as zgame_poker_round_v1.aleo/apply_fold_terminal_v1.future;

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

