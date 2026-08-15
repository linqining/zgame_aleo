// Lower-bound-sized verifier for a check-driven round advance.
import zgame_poker_state_v1.aleo;

program zgame_poker_round_check_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;
mapping check_round_advance_vk:
    key as u8.public;
    value as [u8; 673u32].public;
mapping round_advance_overlay_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function initialize_round_check_v1:
    input r0 as [u8; 673u32].private;
    input r1 as [u8; 673u32].private;
    async initialize_round_check_v1 r0 r1 into r2;
    output r2 as zgame_poker_round_check_v1.aleo/initialize_round_check_v1.future;

finalize initialize_round_check_v1:
    input r0 as [u8; 673u32].public;
    input r1 as [u8; 673u32].public;
    get.or_use initialized[0u8] false into r2;
    assert.eq r2 false;
    set r0 into check_round_advance_vk[0u8];
    set r1 into round_advance_overlay_vk[0u8];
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
    output r14 as zgame_poker_round_check_v1.aleo/apply_check_round_advance_v1.future;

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
