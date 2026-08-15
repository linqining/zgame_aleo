// V18 lower-bound-sized verifier for permissionless reveal completion.
import zgame_poker_state_v1.aleo;

program zgame_poker_betting_reveal_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;
mapping reveal_complete_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function initialize_betting_reveal_v1:
    input r0 as [u8; 673u32].private;
    async initialize_betting_reveal_v1 r0 into r1;
    output r1 as zgame_poker_betting_reveal_v1.aleo/initialize_betting_reveal_v1.future;

finalize initialize_betting_reveal_v1:
    input r0 as [u8; 673u32].public;
    get.or_use initialized[0u8] false into r1;
    assert.eq r1 false;
    set true into initialized[0u8];
    set r0 into reveal_complete_vk[0u8];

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
    output r8 as zgame_poker_betting_reveal_v1.aleo/apply_reveal_complete_v1.future;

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
