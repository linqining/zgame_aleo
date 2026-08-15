// Lower-bound-sized verifier for a run-it-twice showdown terminal settlement.
import zgame_poker_state_v1.aleo;

program zgame_stl_str_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;
mapping showdown_terminal_rit_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function init_str_v1:
    input r0 as [u8; 673u32].private;
    async init_str_v1 r0 into r1;
    output r1 as zgame_stl_str_v1.aleo/init_str_v1.future;

finalize init_str_v1:
    input r0 as [u8; 673u32].public;
    get.or_use initialized[0u8] false into r1;
    assert.eq r1 false;
    set r0 into showdown_terminal_rit_vk[0u8];
    set true into initialized[0u8];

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
    output r11 as zgame_stl_str_v1.aleo/apply_showdown_terminal_rit_v1.future;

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
