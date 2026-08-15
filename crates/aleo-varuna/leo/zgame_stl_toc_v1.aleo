// Lower-bound-sized verifier for a timeout continuation transition.
import zgame_poker_state_v1.aleo;

program zgame_stl_toc_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;
mapping timeout_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function init_toc_v1:
    input r0 as [u8; 673u32].private;
    async init_toc_v1 r0 into r1;
    output r1 as zgame_stl_toc_v1.aleo/init_toc_v1.future;

finalize init_toc_v1:
    input r0 as [u8; 673u32].public;
    get.or_use initialized[0u8] false into r1;
    assert.eq r1 false;
    set r0 into timeout_continue_vk[0u8];
    set true into initialized[0u8];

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
    output r8 as zgame_stl_toc_v1.aleo/apply_timeout_continue_v1.future;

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
    get timeout_continue_vk[0u8] into r6;
    snark.verify r6 22u8 r0 r1 into r7;
    assert.eq r7 true;
    await r3;
