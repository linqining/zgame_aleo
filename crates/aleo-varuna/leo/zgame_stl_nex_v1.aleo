// Lower-bound-sized verifier for the next-hand transition.
import zgame_poker_state_v1.aleo;

program zgame_stl_nex_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;
mapping next_hand_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function init_nex_v1:
    input r0 as [u8; 673u32].private;
    async init_nex_v1 r0 into r1;
    output r1 as zgame_stl_nex_v1.aleo/init_nex_v1.future;

finalize init_nex_v1:
    input r0 as [u8; 673u32].public;
    get.or_use initialized[0u8] false into r1;
    assert.eq r1 false;
    set r0 into next_hand_vk[0u8];
    set true into initialized[0u8];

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
    output r9 as zgame_stl_nex_v1.aleo/apply_next_hand_v1.future;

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
