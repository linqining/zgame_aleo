// Aleo-native state kernel for ordered bounded-asynchronous Varuna finality.
// It owns the confirmed table head. No host-chain height, hash, checkpoint,
// authority, receipt, or external consensus identity is accepted.

program zgame_poker_state_v1.aleo;

constructor:
    assert.eq edition 0u16;

struct table_head_state_v1:
    state_root as field;
    lifecycle_root as field;
    rules_commitment as field;
    fee_config_hash as field;
    hand_id as u32;
    last_seq as u32;
    overlay_status as u8;
    overlay_action as u16;
    overlay_opening_root as field;
    overlay_root as field;
    deadline_height as u32;
    last_transition_commitment as field;
    last_circuit_id as field;
    last_manifest_digest as field;

struct relation_binding_v1:
    verifier_program as address;
    effect_kind as u8;
    authority_kind as u8;
    manifest_digest as field;

struct genesis_effect_v1:
    circuit_id as field;
    manifest_digest as field;
    table_id as field;
    operator as address;
    hand_id as u32;
    pre_seq as u32;
    post_seq as u32;
    state_root as field;
    lifecycle_root as field;
    rules_commitment as field;
    fee_config_hash as field;
    post_overlay_root as field;
    timeout_blocks as u32;
    transition_commitment as field;
    nullifier as field;

struct head_effect_v1:
    circuit_id as field;
    manifest_digest as field;
    table_id as field;
    hand_id as u32;
    pre_seq as u32;
    post_seq as u32;
    pre_state_root as field;
    post_state_root as field;
    pre_lifecycle_root as field;
    post_lifecycle_root as field;
    rules_commitment as field;
    fee_config_hash as field;
    authority as field;
    pre_overlay_root as field;
    post_overlay_root as field;
    transition_commitment as field;
    timeout_blocks as u32;
    nullifier as field;

struct round_overlay_effect_v1:
    action_index as u16;
    opening_root as field;
    pre_root as field;
    post_root as field;
    nullifier as field;

struct ready_overlay_effect_v1:
    pre_action_index as u16;
    post_action_index as u16;
    opening_root as field;
    pre_root as field;
    post_root as field;

struct terminal_head_effect_v1:
    circuit_id as field;
    manifest_digest as field;
    table_id as field;
    hand_id as u32;
    pre_seq as u32;
    post_seq as u32;
    pre_state_root as field;
    post_state_root as field;
    pre_lifecycle_root as field;
    post_lifecycle_root as field;
    rules_commitment as field;
    fee_config_hash as field;
    authority as field;
    pre_overlay_root as field;
    post_overlay_root as field;
    transition_commitment as field;
    timeout_blocks as u32;
    nullifier as field;

struct terminal_receipt_effect_v1:
    winner_seat as u8;
    winner as field;
    custody_commitment as field;
    settlement_commitment as field;

struct showdown_receipt_effect_v1:
    winner_mask as u16;
    gross_pot as u64;
    ranks_root as field;
    payouts_root as field;
    custody_commitment as field;
    settlement_commitment as field;

struct next_hand_effect_v1:
    circuit_id as field;
    manifest_digest as field;
    table_id as field;
    pre_hand_id as u32;
    post_hand_id as u32;
    pre_seq as u32;
    post_seq as u32;
    pre_state_root as field;
    post_state_root as field;
    pre_lifecycle_root as field;
    post_lifecycle_root as field;
    rules_commitment as field;
    fee_config_hash as field;
    pre_overlay_root as field;
    post_overlay_root as field;
    overlay_opening_root as field;
    transition_commitment as field;
    timeout_blocks as u32;
    nullifier as field;

struct terminal_key_v1:
    table_id as field;
    hand_id as u32;

mapping initialized:
    key as u8.public;
    value as boolean.public;

mapping protocol_admin:
    key as u8.public;
    value as address.public;

mapping table_exists:
    key as field.public;
    value as boolean.public;

mapping table_operator:
    key as field.public;
    value as address.public;

mapping table_head:
    key as field.public;
    value as table_head_state_v1.public;

mapping spent_nullifier:
    key as field.public;
    value as boolean.public;

mapping relation_binding:
    key as field.public;
    value as relation_binding_v1.public;

mapping relation_binding_set:
    key as field.public;
    value as boolean.public;

mapping terminal_settlement:
    key as field.public;
    value as field.public;

mapping terminal_custody:
    key as field.public;
    value as field.public;

mapping showdown_terminal_receipt:
    key as field.public;
    value as showdown_receipt_effect_v1.public;

function initialize_state_v1:
    async initialize_state_v1 self.caller into r0;
    output r0 as zgame_poker_state_v1.aleo/initialize_state_v1.future;

finalize initialize_state_v1:
    input r0 as address.public;
    get.or_use initialized[0u8] false into r1;
    assert.eq r1 false;
    set true into initialized[0u8];
    set r0 into protocol_admin[0u8];

function register_relation_binding_v1:
    input r0 as field.private;
    input r1 as address.private;
    input r2 as u8.private;
    input r3 as u8.private;
    input r4 as field.private;
    async register_relation_binding_v1 r0 r1 r2 r3 r4 self.caller into r5;
    output r5 as zgame_poker_state_v1.aleo/register_relation_binding_v1.future;

finalize register_relation_binding_v1:
    input r0 as field.public;
    input r1 as address.public;
    input r2 as u8.public;
    input r3 as u8.public;
    input r4 as field.public;
    input r5 as address.public;
    get initialized[0u8] into r6;
    assert.eq r6 true;
    get protocol_admin[0u8] into r7;
    assert.eq r7 r5;
    assert.neq r0 0field;
    assert.neq r4 0field;
    is.eq r2 0u8 into r8;
    is.eq r2 1u8 into r9;
    or r8 r9 into r10;
    is.eq r2 2u8 into r11;
    or r10 r11 into r12;
    is.eq r2 3u8 into r13;
    or r12 r13 into r14;
    is.eq r2 4u8 into r15;
    or r14 r15 into r16;
    is.eq r2 5u8 into r17;
    or r16 r17 into r18;
    assert.eq r18 true;
    is.eq r3 1u8 into r19;
    is.eq r3 2u8 into r20;
    or r19 r20 into r21;
    is.eq r3 3u8 into r22;
    or r21 r22 into r23;
    assert.eq r23 true;
    get.or_use relation_binding_set[r0] false into r24;
    assert.eq r24 false;
    cast r1 r2 r3 r4 into r25 as relation_binding_v1;
    set r25 into relation_binding[r0];
    set true into relation_binding_set[r0];

// Permissionless table creation establishes only the initial committed head.
// The submitted effect selects the long-lived table operator (normally the
// backend executor); every later mutation still requires a manifest-bound
// Varuna relation through one of the verifier programs registered above.
function create_table_v1:
    input r0 as genesis_effect_v1.private;
    async create_table_v1 r0 self.signer self.caller into r1;
    output r1 as zgame_poker_state_v1.aleo/create_table_v1.future;

finalize create_table_v1:
    input r0 as genesis_effect_v1.public;
    input r1 as address.public;
    input r2 as address.public;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    assert.eq r2 r1;
    assert.neq r0.circuit_id 0field;
    assert.neq r0.manifest_digest 0field;
    assert.neq r0.table_id 0field;
    assert.eq r0.pre_seq 0u32;
    assert.eq r0.post_seq 0u32;
    assert.neq r0.state_root 0field;
    assert.neq r0.lifecycle_root 0field;
    assert.neq r0.rules_commitment 0field;
    assert.neq r0.fee_config_hash 0field;
    assert.neq r0.post_overlay_root 0field;
    assert.neq r0.timeout_blocks 0u32;
    assert.neq r0.transition_commitment 0field;
    assert.neq r0.nullifier 0field;
    get.or_use table_exists[r0.table_id] false into r4;
    assert.eq r4 false;
    get.or_use spent_nullifier[r0.nullifier] false into r5;
    assert.eq r5 false;
    add block.height r0.timeout_blocks into r6;
    cast r0.state_root r0.lifecycle_root r0.rules_commitment r0.fee_config_hash r0.hand_id r0.post_seq 0u8 0u16 0field r0.post_overlay_root r6 r0.transition_commitment r0.circuit_id r0.manifest_digest into r7 as table_head_state_v1;
    set true into table_exists[r0.table_id];
    set r0.operator into table_operator[r0.table_id];
    set r7 into table_head[r0.table_id];
    set true into spent_nullifier[r0.nullifier];

function commit_table_genesis_v1:
    input r0 as genesis_effect_v1.private;
    async commit_table_genesis_v1 r0 self.signer self.caller into r1;
    output r1 as zgame_poker_state_v1.aleo/commit_table_genesis_v1.future;

finalize commit_table_genesis_v1:
    input r0 as genesis_effect_v1.public;
    input r1 as address.public;
    input r2 as address.public;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get relation_binding_set[r0.circuit_id] into r4;
    assert.eq r4 true;
    get relation_binding[r0.circuit_id] into r5;
    assert.eq r5.verifier_program r2;
    assert.eq r5.effect_kind 0u8;
    assert.eq r5.authority_kind 1u8;
    assert.eq r5.manifest_digest r0.manifest_digest;
    assert.eq r1 r0.operator;
    assert.neq r0.table_id 0field;
    add r0.pre_seq 1u32 into r6;
    assert.eq r6 r0.post_seq;
    assert.neq r0.state_root 0field;
    assert.neq r0.lifecycle_root 0field;
    assert.neq r0.rules_commitment 0field;
    assert.neq r0.fee_config_hash 0field;
    assert.neq r0.post_overlay_root 0field;
    assert.neq r0.timeout_blocks 0u32;
    assert.neq r0.transition_commitment 0field;
    assert.neq r0.nullifier 0field;
    get.or_use table_exists[r0.table_id] false into r7;
    assert.eq r7 false;
    get.or_use spent_nullifier[r0.nullifier] false into r8;
    assert.eq r8 false;
    add block.height r0.timeout_blocks into r9;
    cast r0.state_root r0.lifecycle_root r0.rules_commitment r0.fee_config_hash r0.hand_id r0.post_seq 0u8 0u16 0field r0.post_overlay_root r9 r0.transition_commitment r0.circuit_id r0.manifest_digest into r10 as table_head_state_v1;
    set true into table_exists[r0.table_id];
    set r0.operator into table_operator[r0.table_id];
    set r10 into table_head[r0.table_id];
    set true into spent_nullifier[r0.nullifier];

function commit_head_continue_v1:
    input r0 as head_effect_v1.private;
    async commit_head_continue_v1 r0 self.caller into r1;
    output r1 as zgame_poker_state_v1.aleo/commit_head_continue_v1.future;

finalize commit_head_continue_v1:
    input r0 as head_effect_v1.public;
    input r1 as address.public;
    get initialized[0u8] into r2;
    assert.eq r2 true;
    get relation_binding_set[r0.circuit_id] into r3;
    assert.eq r3 true;
    get relation_binding[r0.circuit_id] into r4;
    assert.eq r4.verifier_program r1;
    assert.eq r4.effect_kind 1u8;
    assert.eq r4.authority_kind 1u8;
    assert.eq r4.manifest_digest r0.manifest_digest;
    assert.neq r0.authority 0field;
    get table_exists[r0.table_id] into r5;
    assert.eq r5 true;
    get table_head[r0.table_id] into r6;
    assert.eq r6.hand_id r0.hand_id;
    assert.eq r6.last_seq r0.pre_seq;
    add r0.pre_seq 1u32 into r7;
    assert.eq r7 r0.post_seq;
    assert.eq r6.state_root r0.pre_state_root;
    assert.eq r6.lifecycle_root r0.pre_lifecycle_root;
    assert.eq r6.rules_commitment r0.rules_commitment;
    assert.eq r6.fee_config_hash r0.fee_config_hash;
    assert.eq r6.overlay_root r0.pre_overlay_root;
    assert.eq r0.pre_overlay_root r0.post_overlay_root;
    assert.neq r0.timeout_blocks 0u32;
    assert.neq r0.transition_commitment 0field;
    lte block.height r6.deadline_height into r8;
    assert.eq r8 true;
    get.or_use spent_nullifier[r0.nullifier] false into r9;
    assert.eq r9 false;
    add block.height r0.timeout_blocks into r10;
    cast r0.post_state_root r0.post_lifecycle_root r6.rules_commitment r6.fee_config_hash r6.hand_id r0.post_seq r6.overlay_status r6.overlay_action r6.overlay_opening_root r0.post_overlay_root r10 r0.transition_commitment r0.circuit_id r0.manifest_digest into r11 as table_head_state_v1;
    set r11 into table_head[r0.table_id];
    set true into spent_nullifier[r0.nullifier];

function commit_timeout_continue_v1:
    input r0 as head_effect_v1.private;
    async commit_timeout_continue_v1 r0 self.caller into r1;
    output r1 as zgame_poker_state_v1.aleo/commit_timeout_continue_v1.future;

finalize commit_timeout_continue_v1:
    input r0 as head_effect_v1.public;
    input r1 as address.public;
    get initialized[0u8] into r2;
    assert.eq r2 true;
    get relation_binding_set[r0.circuit_id] into r3;
    assert.eq r3 true;
    get relation_binding[r0.circuit_id] into r4;
    assert.eq r4.verifier_program r1;
    assert.eq r4.effect_kind 1u8;
    assert.eq r4.authority_kind 3u8;
    assert.eq r4.manifest_digest r0.manifest_digest;
    assert.eq r0.authority 0field;
    get table_exists[r0.table_id] into r5;
    assert.eq r5 true;
    get table_head[r0.table_id] into r6;
    assert.eq r6.hand_id r0.hand_id;
    assert.eq r6.last_seq r0.pre_seq;
    add r0.pre_seq 1u32 into r7;
    assert.eq r7 r0.post_seq;
    assert.eq r6.state_root r0.pre_state_root;
    assert.eq r6.lifecycle_root r0.pre_lifecycle_root;
    assert.eq r6.rules_commitment r0.rules_commitment;
    assert.eq r6.fee_config_hash r0.fee_config_hash;
    assert.eq r6.overlay_root r0.pre_overlay_root;
    assert.eq r0.pre_overlay_root r0.post_overlay_root;
    gt block.height r6.deadline_height into r8;
    assert.eq r8 true;
    assert.neq r0.timeout_blocks 0u32;
    assert.neq r0.transition_commitment 0field;
    get.or_use spent_nullifier[r0.nullifier] false into r9;
    assert.eq r9 false;
    add block.height r0.timeout_blocks into r10;
    cast r0.post_state_root r0.post_lifecycle_root r6.rules_commitment r6.fee_config_hash r6.hand_id r0.post_seq r6.overlay_status r6.overlay_action r6.overlay_opening_root r0.post_overlay_root r10 r0.transition_commitment r0.circuit_id r0.manifest_digest into r11 as table_head_state_v1;
    set r11 into table_head[r0.table_id];
    set true into spent_nullifier[r0.nullifier];

function commit_reveal_complete_v1:
    input r0 as head_effect_v1.private;
    async commit_reveal_complete_v1 r0 self.caller into r1;
    output r1 as zgame_poker_state_v1.aleo/commit_reveal_complete_v1.future;

finalize commit_reveal_complete_v1:
    input r0 as head_effect_v1.public;
    input r1 as address.public;
    get initialized[0u8] into r2;
    assert.eq r2 true;
    get relation_binding_set[r0.circuit_id] into r3;
    assert.eq r3 true;
    get relation_binding[r0.circuit_id] into r4;
    assert.eq r4.verifier_program r1;
    assert.eq r4.effect_kind 1u8;
    assert.eq r4.authority_kind 3u8;
    assert.eq r4.manifest_digest r0.manifest_digest;
    assert.eq r0.authority 0field;
    get table_exists[r0.table_id] into r5;
    assert.eq r5 true;
    get table_head[r0.table_id] into r6;
    assert.eq r6.hand_id r0.hand_id;
    assert.eq r6.last_seq r0.pre_seq;
    add r0.pre_seq 1u32 into r7;
    assert.eq r7 r0.post_seq;
    assert.eq r6.state_root r0.pre_state_root;
    assert.eq r6.lifecycle_root r0.pre_lifecycle_root;
    assert.eq r6.rules_commitment r0.rules_commitment;
    assert.eq r6.fee_config_hash r0.fee_config_hash;
    assert.eq r6.overlay_status 2u8;
    assert.eq r6.overlay_root r0.pre_overlay_root;
    assert.eq r0.pre_overlay_root r0.post_overlay_root;
    assert.neq r0.post_state_root 0field;
    assert.neq r0.post_lifecycle_root 0field;
    assert.neq r0.timeout_blocks 0u32;
    assert.neq r0.transition_commitment 0field;
    lte block.height r6.deadline_height into r8;
    assert.eq r8 true;
    get.or_use spent_nullifier[r0.nullifier] false into r9;
    assert.eq r9 false;
    add block.height r0.timeout_blocks into r10;
    cast r0.post_state_root r0.post_lifecycle_root r6.rules_commitment r6.fee_config_hash r6.hand_id r0.post_seq r6.overlay_status r6.overlay_action r6.overlay_opening_root r0.post_overlay_root r10 r0.transition_commitment r0.circuit_id r0.manifest_digest into r11 as table_head_state_v1;
    set r11 into table_head[r0.table_id];
    set true into spent_nullifier[r0.nullifier];

function commit_round_advance_v1:
    input r0 as head_effect_v1.private;
    input r1 as round_overlay_effect_v1.private;
    async commit_round_advance_v1 r0 r1 self.caller into r2;
    output r2 as zgame_poker_state_v1.aleo/commit_round_advance_v1.future;

finalize commit_round_advance_v1:
    input r0 as head_effect_v1.public;
    input r1 as round_overlay_effect_v1.public;
    input r2 as address.public;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get relation_binding_set[r0.circuit_id] into r4;
    assert.eq r4 true;
    get relation_binding[r0.circuit_id] into r5;
    assert.eq r5.verifier_program r2;
    assert.eq r5.effect_kind 2u8;
    assert.eq r5.authority_kind 1u8;
    assert.eq r5.manifest_digest r0.manifest_digest;
    assert.neq r0.authority 0field;
    get table_exists[r0.table_id] into r6;
    assert.eq r6 true;
    get table_head[r0.table_id] into r7;
    assert.eq r7.hand_id r0.hand_id;
    assert.eq r7.last_seq r0.pre_seq;
    add r0.pre_seq 1u32 into r8;
    assert.eq r8 r0.post_seq;
    assert.eq r7.state_root r0.pre_state_root;
    assert.eq r7.lifecycle_root r0.pre_lifecycle_root;
    assert.eq r7.rules_commitment r0.rules_commitment;
    assert.eq r7.fee_config_hash r0.fee_config_hash;
    assert.eq r7.overlay_action r1.action_index;
    assert.eq r7.overlay_opening_root r1.opening_root;
    assert.eq r7.overlay_root r0.pre_overlay_root;
    assert.eq r0.pre_overlay_root r1.pre_root;
    assert.eq r0.post_overlay_root r1.post_root;
    assert.neq r0.timeout_blocks 0u32;
    assert.neq r0.transition_commitment 0field;
    lte block.height r7.deadline_height into r9;
    assert.eq r9 true;
    get.or_use spent_nullifier[r0.nullifier] false into r10;
    assert.eq r10 false;
    get.or_use spent_nullifier[r1.nullifier] false into r11;
    assert.eq r11 false;
    add r7.overlay_action 1u16 into r12;
    add block.height r0.timeout_blocks into r13;
    cast r0.post_state_root r0.post_lifecycle_root r7.rules_commitment r7.fee_config_hash r7.hand_id r0.post_seq 2u8 r12 r7.overlay_opening_root r1.post_root r13 r0.transition_commitment r0.circuit_id r0.manifest_digest into r14 as table_head_state_v1;
    set r14 into table_head[r0.table_id];
    set true into spent_nullifier[r0.nullifier];
    set true into spent_nullifier[r1.nullifier];

function commit_showdown_ready_v1:
    input r0 as head_effect_v1.private;
    input r1 as ready_overlay_effect_v1.private;
    async commit_showdown_ready_v1 r0 r1 self.caller into r2;
    output r2 as zgame_poker_state_v1.aleo/commit_showdown_ready_v1.future;

finalize commit_showdown_ready_v1:
    input r0 as head_effect_v1.public;
    input r1 as ready_overlay_effect_v1.public;
    input r2 as address.public;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get relation_binding_set[r0.circuit_id] into r4;
    assert.eq r4 true;
    get relation_binding[r0.circuit_id] into r5;
    assert.eq r5.verifier_program r2;
    assert.eq r5.effect_kind 5u8;
    assert.eq r5.authority_kind 3u8;
    assert.eq r5.manifest_digest r0.manifest_digest;
    assert.eq r0.authority 0field;
    get table_exists[r0.table_id] into r6;
    assert.eq r6 true;
    get table_head[r0.table_id] into r7;
    assert.eq r7.hand_id r0.hand_id;
    assert.eq r7.last_seq r0.pre_seq;
    add r0.pre_seq 1u32 into r8;
    assert.eq r8 r0.post_seq;
    assert.eq r7.state_root r0.pre_state_root;
    assert.neq r0.post_state_root 0field;
    assert.eq r7.lifecycle_root r0.pre_lifecycle_root;
    assert.eq r7.rules_commitment r0.rules_commitment;
    assert.eq r7.fee_config_hash r0.fee_config_hash;
    assert.eq r7.overlay_status 2u8;
    assert.eq r7.overlay_action r1.pre_action_index;
    add r1.pre_action_index 1u16 into r9;
    assert.eq r9 r1.post_action_index;
    assert.eq r7.overlay_opening_root r1.opening_root;
    assert.eq r7.overlay_root r0.pre_overlay_root;
    assert.eq r0.pre_overlay_root r1.pre_root;
    assert.eq r0.post_overlay_root r1.post_root;
    assert.neq r0.timeout_blocks 0u32;
    assert.neq r0.transition_commitment 0field;
    lte block.height r7.deadline_height into r10;
    assert.eq r10 true;
    get.or_use spent_nullifier[r0.nullifier] false into r11;
    assert.eq r11 false;
    add block.height r0.timeout_blocks into r12;
    cast r0.post_state_root r0.post_lifecycle_root r7.rules_commitment r7.fee_config_hash r7.hand_id r0.post_seq 2u8 r1.post_action_index r7.overlay_opening_root r1.post_root r12 r0.transition_commitment r0.circuit_id r0.manifest_digest into r13 as table_head_state_v1;
    set r13 into table_head[r0.table_id];
    set true into spent_nullifier[r0.nullifier];

function commit_terminal_v1:
    input r0 as terminal_head_effect_v1.private;
    input r1 as terminal_receipt_effect_v1.private;
    async commit_terminal_v1 r0 r1 self.caller into r2;
    output r2 as zgame_poker_state_v1.aleo/commit_terminal_v1.future;

finalize commit_terminal_v1:
    input r0 as terminal_head_effect_v1.public;
    input r1 as terminal_receipt_effect_v1.public;
    input r2 as address.public;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get relation_binding_set[r0.circuit_id] into r4;
    assert.eq r4 true;
    get relation_binding[r0.circuit_id] into r5;
    assert.eq r5.verifier_program r2;
    assert.eq r5.effect_kind 3u8;
    assert.eq r5.authority_kind 1u8;
    assert.eq r5.manifest_digest r0.manifest_digest;
    assert.neq r0.authority 0field;
    get table_exists[r0.table_id] into r6;
    assert.eq r6 true;
    get table_head[r0.table_id] into r7;
    assert.eq r7.hand_id r0.hand_id;
    assert.eq r7.last_seq r0.pre_seq;
    add r0.pre_seq 1u32 into r8;
    assert.eq r8 r0.post_seq;
    assert.eq r7.state_root r0.pre_state_root;
    assert.eq r7.lifecycle_root r0.pre_lifecycle_root;
    assert.eq r7.rules_commitment r0.rules_commitment;
    assert.eq r7.fee_config_hash r0.fee_config_hash;
    assert.eq r7.overlay_root r0.pre_overlay_root;
    assert.neq r0.post_state_root 0field;
    assert.neq r0.post_lifecycle_root 0field;
    assert.neq r0.post_overlay_root 0field;
    assert.neq r1.winner 0field;
    assert.neq r1.custody_commitment 0field;
    assert.neq r1.settlement_commitment 0field;
    assert.neq r0.transition_commitment 0field;
    assert.neq r0.timeout_blocks 0u32;
    lte block.height r7.deadline_height into r9;
    assert.eq r9 true;
    get.or_use spent_nullifier[r0.nullifier] false into r10;
    assert.eq r10 false;
    cast r0.table_id r0.hand_id into r11 as terminal_key_v1;
    hash.psd2 r11 into r12 as field;
    get.or_use terminal_settlement[r12] 0field into r13;
    assert.eq r13 0field;
    add block.height r0.timeout_blocks into r14;
    cast r0.post_state_root r0.post_lifecycle_root r7.rules_commitment r7.fee_config_hash r7.hand_id r0.post_seq 0u8 0u16 0field r0.post_overlay_root r14 r0.transition_commitment r0.circuit_id r0.manifest_digest into r15 as table_head_state_v1;
    set r15 into table_head[r0.table_id];
    set r1.settlement_commitment into terminal_settlement[r12];
    set r1.custody_commitment into terminal_custody[r12];
    set true into spent_nullifier[r0.nullifier];

function commit_showdown_terminal_v1:
    input r0 as terminal_head_effect_v1.private;
    input r1 as showdown_receipt_effect_v1.private;
    async commit_showdown_terminal_v1 r0 r1 self.caller into r2;
    output r2 as zgame_poker_state_v1.aleo/commit_showdown_terminal_v1.future;

finalize commit_showdown_terminal_v1:
    input r0 as terminal_head_effect_v1.public;
    input r1 as showdown_receipt_effect_v1.public;
    input r2 as address.public;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get relation_binding_set[r0.circuit_id] into r4;
    assert.eq r4 true;
    get relation_binding[r0.circuit_id] into r5;
    assert.eq r5.verifier_program r2;
    assert.eq r5.effect_kind 3u8;
    assert.eq r5.authority_kind 3u8;
    assert.eq r5.manifest_digest r0.manifest_digest;
    assert.eq r0.authority 0field;
    get table_exists[r0.table_id] into r6;
    assert.eq r6 true;
    get table_head[r0.table_id] into r7;
    assert.eq r7.hand_id r0.hand_id;
    assert.eq r7.last_seq r0.pre_seq;
    add r0.pre_seq 1u32 into r8;
    assert.eq r8 r0.post_seq;
    assert.eq r7.state_root r0.pre_state_root;
    assert.eq r7.lifecycle_root r0.pre_lifecycle_root;
    assert.eq r7.rules_commitment r0.rules_commitment;
    assert.eq r7.fee_config_hash r0.fee_config_hash;
    assert.eq r7.overlay_root r0.pre_overlay_root;
    assert.neq r0.post_state_root 0field;
    assert.neq r0.post_lifecycle_root 0field;
    assert.neq r0.post_overlay_root 0field;
    assert.neq r1.winner_mask 0u16;
    assert.neq r1.gross_pot 0u64;
    assert.neq r1.ranks_root 0field;
    assert.neq r1.payouts_root 0field;
    assert.neq r1.custody_commitment 0field;
    assert.neq r1.settlement_commitment 0field;
    assert.neq r0.transition_commitment 0field;
    assert.neq r0.timeout_blocks 0u32;
    lte block.height r7.deadline_height into r9;
    assert.eq r9 true;
    get.or_use spent_nullifier[r0.nullifier] false into r10;
    assert.eq r10 false;
    cast r0.table_id r0.hand_id into r11 as terminal_key_v1;
    hash.psd2 r11 into r12 as field;
    get.or_use terminal_settlement[r12] 0field into r13;
    assert.eq r13 0field;
    contains showdown_terminal_receipt[r12] into r14;
    assert.eq r14 false;
    add block.height r0.timeout_blocks into r15;
    cast r0.post_state_root r0.post_lifecycle_root r7.rules_commitment r7.fee_config_hash r7.hand_id r0.post_seq 0u8 0u16 0field r0.post_overlay_root r15 r0.transition_commitment r0.circuit_id r0.manifest_digest into r16 as table_head_state_v1;
    set r16 into table_head[r0.table_id];
    set r1.settlement_commitment into terminal_settlement[r12];
    set r1.custody_commitment into terminal_custody[r12];
    set r1 into showdown_terminal_receipt[r12];
    set true into spent_nullifier[r0.nullifier];

function commit_timeout_terminal_v1:
    input r0 as terminal_head_effect_v1.private;
    input r1 as terminal_receipt_effect_v1.private;
    async commit_timeout_terminal_v1 r0 r1 self.caller into r2;
    output r2 as zgame_poker_state_v1.aleo/commit_timeout_terminal_v1.future;

finalize commit_timeout_terminal_v1:
    input r0 as terminal_head_effect_v1.public;
    input r1 as terminal_receipt_effect_v1.public;
    input r2 as address.public;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get relation_binding_set[r0.circuit_id] into r4;
    assert.eq r4 true;
    get relation_binding[r0.circuit_id] into r5;
    assert.eq r5.verifier_program r2;
    assert.eq r5.effect_kind 3u8;
    assert.eq r5.authority_kind 3u8;
    assert.eq r5.manifest_digest r0.manifest_digest;
    assert.eq r0.authority 0field;
    get table_exists[r0.table_id] into r6;
    assert.eq r6 true;
    get table_head[r0.table_id] into r7;
    assert.eq r7.hand_id r0.hand_id;
    assert.eq r7.last_seq r0.pre_seq;
    add r0.pre_seq 1u32 into r8;
    assert.eq r8 r0.post_seq;
    assert.eq r7.state_root r0.pre_state_root;
    assert.eq r7.lifecycle_root r0.pre_lifecycle_root;
    assert.eq r7.rules_commitment r0.rules_commitment;
    assert.eq r7.fee_config_hash r0.fee_config_hash;
    assert.eq r7.overlay_root r0.pre_overlay_root;
    gt block.height r7.deadline_height into r9;
    assert.eq r9 true;
    assert.neq r0.post_state_root 0field;
    assert.neq r0.post_lifecycle_root 0field;
    assert.neq r0.post_overlay_root 0field;
    assert.neq r1.winner 0field;
    assert.neq r1.custody_commitment 0field;
    assert.neq r1.settlement_commitment 0field;
    assert.neq r0.transition_commitment 0field;
    assert.neq r0.timeout_blocks 0u32;
    get.or_use spent_nullifier[r0.nullifier] false into r10;
    assert.eq r10 false;
    cast r0.table_id r0.hand_id into r11 as terminal_key_v1;
    hash.psd2 r11 into r12 as field;
    get.or_use terminal_settlement[r12] 0field into r13;
    assert.eq r13 0field;
    add block.height r0.timeout_blocks into r14;
    cast r0.post_state_root r0.post_lifecycle_root r7.rules_commitment r7.fee_config_hash r7.hand_id r0.post_seq 0u8 0u16 0field r0.post_overlay_root r14 r0.transition_commitment r0.circuit_id r0.manifest_digest into r15 as table_head_state_v1;
    set r15 into table_head[r0.table_id];
    set r1.settlement_commitment into terminal_settlement[r12];
    set r1.custody_commitment into terminal_custody[r12];
    set true into spent_nullifier[r0.nullifier];

function commit_next_hand_v1:
    input r0 as next_hand_effect_v1.private;
    async commit_next_hand_v1 r0 self.signer self.caller into r1;
    output r1 as zgame_poker_state_v1.aleo/commit_next_hand_v1.future;

finalize commit_next_hand_v1:
    input r0 as next_hand_effect_v1.public;
    input r1 as address.public;
    input r2 as address.public;
    get initialized[0u8] into r3;
    assert.eq r3 true;
    get relation_binding_set[r0.circuit_id] into r4;
    assert.eq r4 true;
    get relation_binding[r0.circuit_id] into r5;
    assert.eq r5.verifier_program r2;
    assert.eq r5.effect_kind 4u8;
    assert.eq r5.authority_kind 2u8;
    assert.eq r5.manifest_digest r0.manifest_digest;
    get table_exists[r0.table_id] into r6;
    assert.eq r6 true;
    get table_operator[r0.table_id] into r7;
    assert.eq r1 r7;
    get table_head[r0.table_id] into r8;
    assert.eq r8.hand_id r0.pre_hand_id;
    assert.eq r8.last_seq r0.pre_seq;
    add r0.pre_hand_id 1u32 into r9;
    assert.eq r9 r0.post_hand_id;
    assert.eq r0.post_seq 0u32;
    assert.eq r8.state_root r0.pre_state_root;
    assert.eq r8.lifecycle_root r0.pre_lifecycle_root;
    assert.eq r8.rules_commitment r0.rules_commitment;
    assert.eq r8.fee_config_hash r0.fee_config_hash;
    assert.eq r8.overlay_status 0u8;
    assert.eq r8.overlay_action 0u16;
    assert.eq r8.overlay_opening_root 0field;
    assert.eq r8.overlay_root r0.pre_overlay_root;
    assert.neq r0.post_state_root 0field;
    assert.neq r0.post_lifecycle_root 0field;
    assert.neq r0.post_overlay_root 0field;
    assert.neq r0.overlay_opening_root 0field;
    assert.neq r0.transition_commitment 0field;
    assert.neq r0.timeout_blocks 0u32;
    get.or_use spent_nullifier[r0.nullifier] false into r10;
    assert.eq r10 false;
    cast r0.table_id r0.pre_hand_id into r11 as terminal_key_v1;
    hash.psd2 r11 into r12 as field;
    get.or_use terminal_settlement[r12] 0field into r13;
    assert.neq r13 0field;
    get.or_use terminal_custody[r12] 0field into r14;
    assert.neq r14 0field;
    add block.height r0.timeout_blocks into r15;
    cast r0.post_state_root r0.post_lifecycle_root r8.rules_commitment r8.fee_config_hash r0.post_hand_id r0.post_seq 1u8 0u16 r0.overlay_opening_root r0.post_overlay_root r15 r0.transition_commitment r0.circuit_id r0.manifest_digest into r16 as table_head_state_v1;
    set r16 into table_head[r0.table_id];
    set true into spent_nullifier[r0.nullifier];
