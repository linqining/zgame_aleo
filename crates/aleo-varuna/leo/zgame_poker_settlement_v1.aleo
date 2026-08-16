// Permissioned settlement receipt for server gameplay.
// Betting and street transitions stay off-chain; only this final receipt is
// committed to Aleo by the configured settlement operator.
program zgame_poker_settlement_v1.aleo;

constructor:
    assert.eq edition 0u16;

struct settlement_receipt_v1:
    table_id as field;
    hand_id as u32;
    winner_mask as u16;
    gross_pot as u64;
    payout_0 as u64;
    payout_1 as u64;
    payout_2 as u64;
    settlement_commitment as field;
    nullifier as field;

mapping initialized:
    key as u8.public;
    value as boolean.public;

mapping protocol_admin:
    key as u8.public;
    value as address.public;

mapping settled:
    key as field.public;
    value as boolean.public;

mapping settlement:
    key as field.public;
    value as settlement_receipt_v1.public;

function initialize_v1:
    input r0 as address.private;
    async initialize_v1 r0 self.caller into r1;
    output r1 as zgame_poker_settlement_v1.aleo/initialize_v1.future;

finalize initialize_v1:
    input r0 as address.public;
    input r1 as address.public;
    get.or_use initialized[0u8] false into r2;
    assert.eq r2 false;
    assert.eq r0 r1;
    set true into initialized[0u8];
    set r0 into protocol_admin[0u8];

function settle_v1:
    input r0 as field.public;
    input r1 as u32.public;
    input r2 as u16.public;
    input r3 as u64.public;
    input r4 as u64.public;
    input r5 as u64.public;
    input r6 as u64.public;
    input r7 as field.public;
    input r8 as field.public;
    input r9 as field.public;
    async settle_v1 r0 r1 r2 r3 r4 r5 r6 r7 r8 r9 self.caller into r10;
    output r10 as zgame_poker_settlement_v1.aleo/settle_v1.future;

finalize settle_v1:
    input r0 as field.public;
    input r1 as u32.public;
    input r2 as u16.public;
    input r3 as u64.public;
    input r4 as u64.public;
    input r5 as u64.public;
    input r6 as u64.public;
    input r7 as field.public;
    input r8 as field.public;
    input r9 as field.public;
    input r10 as address.public;
    get initialized[0u8] into r11;
    assert.eq r11 true;
    get protocol_admin[0u8] into r12;
    assert.eq r12 r10;
    assert.neq r0 0field;
    assert.neq r7 0field;
    assert.neq r8 0field;
    assert.neq r9 0field;
    get.or_use settled[r9] false into r13;
    assert.eq r13 false;
    cast r0 r1 r2 r3 r4 r5 r6 r7 r8 into r14 as settlement_receipt_v1;
    set true into settled[r9];
    set r14 into settlement[r9];
