// Lower-bound-sized verifier for a terminal timeout settlement.
import zgame_poker_state_v1.aleo;

program zgame_stl_tot_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;
mapping timeout_terminal_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function init_tot_v1:
    input r0 as [u8; 673u32].private;
    async init_tot_v1 r0 into r1;
    output r1 as zgame_stl_tot_v1.aleo/init_tot_v1.future;

finalize init_tot_v1:
    input r0 as [u8; 673u32].public;
    get.or_use initialized[0u8] false into r1;
    assert.eq r1 false;
    set r0 into timeout_terminal_vk[0u8];
    set true into initialized[0u8];

function apply_timeout_terminal_v1:
    input r0 as [field; 29u32].private;
    input r1 as [u8; 957u32].private;
    cast r0[5u32] into r2 as u32;
    cast r0[6u32] into r3 as u32;
    cast r0[7u32] into r4 as u32;
    cast r0[26u32] into r5 as u32;
    cast r0[16u32] into r6 as u8;
    cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[22u32] r0[23u32] r0[27u32] r5 r0[28u32] into r7 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;
    cast r6 r0[17u32] r0[24u32] r0[25u32] into r8 as zgame_poker_state_v1.aleo/terminal_receipt_effect_v1;
    call zgame_poker_state_v1.aleo/commit_timeout_terminal_v1 r7 r8 into r9;
    async apply_timeout_terminal_v1 r0 r1 r7 r8 r9 into r10;
    output r10 as zgame_stl_tot_v1.aleo/apply_timeout_terminal_v1.future;

finalize apply_timeout_terminal_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/terminal_head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/terminal_receipt_effect_v1.public;
    input r4 as zgame_poker_state_v1.aleo/commit_timeout_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 3498490032423792931322273838847555480954387760042886507967607738055619686169field;
    assert.eq r0[3u32] r2.manifest_digest;
    assert.eq r0[4u32] r2.table_id;
    cast r0[16u32] into r5 as u8;
    assert.eq r5 r3.winner_seat;
    assert.eq r0[17u32] r3.winner;
    assert.eq r0[24u32] r3.custody_commitment;
    assert.eq r0[25u32] r3.settlement_commitment;
    cast r0[26u32] into r6 as u32;
    assert.eq r6 r2.timeout_blocks;
    assert.eq r0[27u32] r2.transition_commitment;
    assert.eq r0[28u32] r2.nullifier;
    get initialized[0u8] into r7;
    assert.eq r7 true;
    get timeout_terminal_vk[0u8] into r8;
    snark.verify r8 29u8 r0 r1 into r9;
    assert.eq r9 true;
    await r4;
