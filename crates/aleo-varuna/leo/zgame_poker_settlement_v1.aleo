// Independently keyed Aleo-native incremental betting relations.

import zgame_poker_state_v1.aleo;

program zgame_poker_settlement_v1.aleo;

constructor:
    assert.eq edition 0u16;

mapping initialized:
    key as u8.public;
    value as boolean.public;

mapping protocol_admin:
    key as u8.public;
    value as address.public;

mapping betting_timeout_continue_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping betting_timeout_terminal_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping next_hand_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping showdown_terminal_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping showdown_ready_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping showdown_ready_rit_vk:
    key as u8.public;
    value as [u8; 673u32].public;

mapping showdown_terminal_rit_vk:
    key as u8.public;
    value as [u8; 673u32].public;

function initialize_settlement_v1:
    input r0 as [u8; 673u32].private;
    input r1 as [u8; 673u32].private;
    input r2 as [u8; 673u32].private;
    input r3 as [u8; 673u32].private;
    input r4 as [u8; 673u32].private;
    input r5 as [u8; 673u32].private;
    input r6 as [u8; 673u32].private;
    async initialize_settlement_v1 r0 r1 r2 r3 r4 r5 r6 self.caller into r7;
    output r7 as zgame_poker_settlement_v1.aleo/initialize_settlement_v1.future;

finalize initialize_settlement_v1:
    input r0 as [u8; 673u32].public;
    input r1 as [u8; 673u32].public;
    input r2 as [u8; 673u32].public;
    input r3 as [u8; 673u32].public;
    input r4 as [u8; 673u32].public;
    input r5 as [u8; 673u32].public;
    input r6 as [u8; 673u32].public;
    input r7 as address.public;
    get.or_use initialized[0u8] false into r8;
    assert.eq r8 false;
    set r0 into betting_timeout_continue_vk[0u8];
    set r1 into betting_timeout_terminal_vk[0u8];
    set r2 into next_hand_vk[0u8];
    set r3 into showdown_terminal_vk[0u8];
    set r4 into showdown_ready_vk[0u8];
    set r5 into showdown_ready_rit_vk[0u8];
    set r6 into showdown_terminal_rit_vk[0u8];
    set r7 into protocol_admin[0u8];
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
    output r8 as zgame_poker_settlement_v1.aleo/apply_timeout_continue_v1.future;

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
    get betting_timeout_continue_vk[0u8] into r6;
    snark.verify r6 22u8 r0 r1 into r7;
    assert.eq r7 true;
    await r3;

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
    output r10 as zgame_poker_settlement_v1.aleo/apply_timeout_terminal_v1.future;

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
    get betting_timeout_terminal_vk[0u8] into r8;
    snark.verify r8 29u8 r0 r1 into r9;
    assert.eq r9 true;
    await r4;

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
    output r9 as zgame_poker_settlement_v1.aleo/apply_next_hand_v1.future;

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

function apply_showdown_ready_v1:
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
    async apply_showdown_ready_v1 r0 r1 r8 r9 r10 into r11;
    output r11 as zgame_poker_settlement_v1.aleo/apply_showdown_ready_v1.future;

finalize apply_showdown_ready_v1:
    input r0 as [field; 26u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/ready_overlay_effect_v1.public;
    input r4 as zgame_poker_state_v1.aleo/commit_showdown_ready_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 1372660991312484414881988564313880939162175633345690096408763966542000169927field;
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
    get showdown_ready_vk[0u8] into r9;
    snark.verify r9 26u8 r0 r1 into r10;
    assert.eq r10 true;
    await r4;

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
    output r11 as zgame_poker_settlement_v1.aleo/apply_showdown_ready_rit_v1.future;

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

function apply_showdown_terminal_v1:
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
    async apply_showdown_terminal_v1 r0 r1 r8 r9 r10 into r11;
    output r11 as zgame_poker_settlement_v1.aleo/apply_showdown_terminal_v1.future;

finalize apply_showdown_terminal_v1:
    input r0 as [field; 29u32].public;
    input r1 as [u8; 957u32].public;
    input r2 as zgame_poker_state_v1.aleo/terminal_head_effect_v1.public;
    input r3 as zgame_poker_state_v1.aleo/showdown_receipt_effect_v1.public;
    input r4 as zgame_poker_state_v1.aleo/commit_showdown_terminal_v1.future;
    assert.eq r0[0u32] 1field;
    assert.eq r0[1u32] 1field;
    assert.eq r0[2u32] 13313932744336215547354108929284637242758480382972043500645935275090799858field;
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
    get showdown_terminal_vk[0u8] into r9;
    snark.verify r9 29u8 r0 r1 into r10;
    assert.eq r10 true;
    await r4;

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
    output r11 as zgame_poker_settlement_v1.aleo/apply_showdown_terminal_rit_v1.future;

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
