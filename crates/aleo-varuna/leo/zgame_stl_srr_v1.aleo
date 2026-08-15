// Lower-bound-sized verifier for a permissionless run-it-twice ready transition.
import zgame_poker_state_v1.aleo;

program zgame_stl_srr_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;
mapping showdown_ready_rit_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function init_srr_v1:
    input r0 as [u8; 673u32].private;
    async init_srr_v1 r0 into r1;
    output r1 as zgame_stl_srr_v1.aleo/init_srr_v1.future;

finalize init_srr_v1:
    input r0 as [u8; 673u32].public;
    get.or_use initialized[0u8] false into r1;
    assert.eq r1 false;
    set r0 into showdown_ready_rit_vk[0u8];
    set true into initialized[0u8];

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
    output r11 as zgame_stl_srr_v1.aleo/apply_showdown_ready_rit_v1.future;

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
