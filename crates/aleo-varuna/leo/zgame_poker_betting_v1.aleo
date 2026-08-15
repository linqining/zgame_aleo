// Independently keyed Aleo-native incremental betting relations.

import zgame_poker_state_v1.aleo;

program zgame_poker_betting_v1.aleo;

constructor:
    assert.eq edition 0u16;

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

mapping reveal_complete_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function initialize_betting_v1:
    input r0 as [u8; 673u32].private;
    input r1 as [u8; 673u32].private;
    input r2 as [u8; 673u32].private;
    input r3 as [u8; 673u32].private;
    input r4 as [u8; 673u32].private;
    input r5 as [u8; 673u32].private;
    async initialize_betting_v1 r0 r1 r2 r3 r4 r5 self.caller into r6;
    output r6 as zgame_poker_betting_v1.aleo/initialize_betting_v1.future;

finalize initialize_betting_v1:
    input r0 as [u8; 673u32].public;
    input r1 as [u8; 673u32].public;
    input r2 as [u8; 673u32].public;
    input r3 as [u8; 673u32].public;
    input r4 as [u8; 673u32].public;
    input r5 as [u8; 673u32].public;
    input r6 as address.public;
    get.or_use initialized[0u8] false into r7;
    assert.eq r7 false;
    set true into initialized[0u8];
    set r6 into protocol_admin[0u8];
    set r0 into check_continue_vk[0u8];
    set r1 into call_continue_vk[0u8];
    set r2 into raise_continue_vk[0u8];
    set r3 into bet_continue_vk[0u8];
    set r4 into fold_continue_vk[0u8];
    set r5 into reveal_complete_vk[0u8];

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
    get reveal_complete_vk[0u8] into r6;
    snark.verify r6 26u8 r0 r1 into r7;
    assert.eq r7 true;
    await r3;
