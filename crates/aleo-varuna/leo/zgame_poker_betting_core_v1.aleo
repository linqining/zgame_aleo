// V18-sized verifier for no-amount betting transitions.
import zgame_poker_state_v1.aleo;

program zgame_poker_betting_core_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;
mapping check_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;
mapping call_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;
mapping fold_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function initialize_betting_core_v1:
    input r0 as [u8; 673u32].private;
    input r1 as [u8; 673u32].private;
    input r2 as [u8; 673u32].private;
    async initialize_betting_core_v1 r0 r1 r2 into r3;
    output r3 as zgame_poker_betting_core_v1.aleo/initialize_betting_core_v1.future;

finalize initialize_betting_core_v1:
    input r0 as [u8; 673u32].public;
    input r1 as [u8; 673u32].public;
    input r2 as [u8; 673u32].public;
    get.or_use initialized[0u8] false into r3;
    assert.eq r3 false;
    set true into initialized[0u8];
    set r0 into check_continue_vk[0u8];
    set r1 into call_continue_vk[0u8];
    set r2 into fold_continue_vk[0u8];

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
    output r10 as zgame_poker_betting_core_v1.aleo/apply_check_continue_v1.future;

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
    output r10 as zgame_poker_betting_core_v1.aleo/apply_fold_continue_v1.future;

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
    output r10 as zgame_poker_betting_core_v1.aleo/apply_call_continue_v1.future;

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
