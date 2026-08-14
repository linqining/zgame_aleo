use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::{Field as ConsoleField, U32 as ConsoleU32},
};

use crate::{
    deck::{
        DECK_SIZE, constrain_deck_opening_root, deck_opening_root_native, inject_and_constrain_deck,
    },
    fold_uncontested_terminal::TERMINAL_CLOSED_OVERLAY_DOMAIN,
    incremental_state::{
        BettingGlobal, BettingLifecycle, BettingRules, CircuitBettingGlobal, CircuitField,
        CircuitLifecycle, CircuitSeat, E, MAX_SEATS, SeatOpening, TerminalLifecycle, assert_eq,
        assert_equal_when, assert_true, compose_state_root, compose_state_root_native,
        compute_full_seat_root, compute_full_seat_root_native, constant, constrain_global,
        constrain_rules, constrain_terminal_global, domain, hash_bet_vector,
        hash_bet_vector_native, hash_global, hash_global_native, hash_lifecycle,
        hash_lifecycle_native, hash_rules, hash_rules_native, hash_terminal_global_native,
        hash_terminal_lifecycle, hash_terminal_lifecycle_native, inject_global, inject_rules,
        inject_seats, inject_terminal_lifecycle, select_mask_bit, u8_constant,
    },
    round_advance::{
        ROUND_DEAL_SCHEDULE_DOMAIN, ROUND_OVERLAY_STATE_DOMAIN, RoundOverlayState,
        round_deal_schedule_root_native,
    },
    transition::NativeField,
};

pub const PROTOCOL_VERSION: u8 = 1;
pub const NEXT_HAND_PUBLIC_INPUT_COUNT: usize = 28;
pub const NEXT_HAND_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.next-hand.incremental.confirmed.v3";
pub const NEXT_HAND_TRANSITION_DOMAIN: &str =
    "zgame.aleo.poker.transition.next-hand.incremental.confirmed.v1";
pub const NEXT_HAND_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.next-hand.incremental.confirmed.v1";
pub const NEXT_HAND_AUX_DOMAIN: &str = "zgame.aleo.poker.next-hand.aux.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NextHandTransition {
    pub table_id: NativeField,
    pub pre_hand_id: u32,
    pub post_hand_id: u32,
    pub pre_call_seq: u32,
    pub post_call_seq: u32,
    pub pre_state_root: NativeField,
    pub post_state_root: NativeField,
    pub pre_lifecycle_root: NativeField,
    pub post_lifecycle_root: NativeField,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub timeout_blocks: u32,
    pub circuit_id: NativeField,
    pub manifest_digest: NativeField,
}

impl NextHandTransition {
    pub fn validate(&self) -> Result<(), String> {
        let zero = NativeField::from_u64(0);
        if self.table_id == zero
            || self.pre_hand_id.checked_add(1) != Some(self.post_hand_id)
            || self.post_call_seq != 0
            || self.pre_state_root == zero
            || self.post_state_root == zero
            || self.pre_lifecycle_root == zero
            || self.post_lifecycle_root == zero
            || self.pre_overlay_root == zero
            || self.post_overlay_root == zero
            || self.timeout_blocks == 0
            || self.circuit_id == zero
            || self.manifest_digest == zero
        {
            return Err("next-hand transition is not canonical".into());
        }
        Ok(())
    }

    pub fn digest(&self) -> Result<NativeField, String> {
        self.validate()?;
        MainnetV0::hash_psd8(&[
            ConsoleField::new_domain_separator(NEXT_HAND_TRANSITION_DOMAIN),
            self.table_id,
            NativeField::from_u32(self.pre_hand_id),
            NativeField::from_u32(self.post_hand_id),
            NativeField::from_u32(self.pre_call_seq),
            NativeField::from_u32(self.post_call_seq),
            self.pre_state_root,
            self.post_state_root,
            self.pre_lifecycle_root,
            self.post_lifecycle_root,
            self.pre_overlay_root,
            self.post_overlay_root,
            NativeField::from_u32(self.timeout_blocks),
            self.circuit_id,
            self.manifest_digest,
        ])
        .map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextHandWitness {
    pub pre_global: BettingGlobal,
    pub pre_seats: [SeatOpening; MAX_SEATS],
    pub pre_lifecycle: TerminalLifecycle,
    pub rules: BettingRules,
    pub overlay_opening_root: NativeField,
    pub deck_lineage_root: NativeField,
    pub deck: [u8; DECK_SIZE],
    pub transition: NextHandTransition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextHandStateTransition {
    pub post_global: BettingGlobal,
    pub post_seats: [SeatOpening; MAX_SEATS],
    pub post_lifecycle: BettingLifecycle,
    pub post_overlay: RoundOverlayState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextHandPublicInputs {
    pub protocol_version: u8,
    pub circuit_id: NativeField,
    pub manifest_digest: NativeField,
    pub table_id: NativeField,
    pub pre_hand_id: u32,
    pub post_hand_id: u32,
    pub pre_call_seq: u32,
    pub post_call_seq: u32,
    pub pre_state_root: NativeField,
    pub post_state_root: NativeField,
    pub pre_lifecycle_root: NativeField,
    pub post_lifecycle_root: NativeField,
    pub rules_root: NativeField,
    pub fee_config_hash: NativeField,
    pub pre_button: u8,
    pub post_button: u8,
    pub small_blind_seat: u8,
    pub big_blind_seat: u8,
    pub first_turn: u8,
    pub participant_mask: u16,
    pub chip_pool: u64,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub overlay_opening_root: NativeField,
    pub deck_lineage_root: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl NextHandPublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; NEXT_HAND_PUBLIC_INPUT_COUNT] {
        [
            NativeField::from_u8(self.protocol_version),
            self.circuit_id,
            self.manifest_digest,
            self.table_id,
            NativeField::from_u32(self.pre_hand_id),
            NativeField::from_u32(self.post_hand_id),
            NativeField::from_u32(self.pre_call_seq),
            NativeField::from_u32(self.post_call_seq),
            self.pre_state_root,
            self.post_state_root,
            self.pre_lifecycle_root,
            self.post_lifecycle_root,
            self.rules_root,
            self.fee_config_hash,
            NativeField::from_u8(self.pre_button),
            NativeField::from_u8(self.post_button),
            NativeField::from_u8(self.small_blind_seat),
            NativeField::from_u8(self.big_blind_seat),
            NativeField::from_u8(self.first_turn),
            NativeField::from_u16(self.participant_mask),
            NativeField::from_u64(self.chip_pool),
            self.pre_overlay_root,
            self.post_overlay_root,
            self.overlay_opening_root,
            self.deck_lineage_root,
            NativeField::from_u32(self.timeout_blocks),
            self.transition_commitment,
            self.nullifier,
        ]
    }
}

#[derive(Debug, Clone)]
struct DerivedNextHand {
    post_global: BettingGlobal,
    post_seats: [SeatOpening; MAX_SEATS],
    post_lifecycle: BettingLifecycle,
    small_blind_seat: u8,
    big_blind_seat: u8,
    first_turn: u8,
}

pub fn next_hand_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(NEXT_HAND_CIRCUIT_ID_DOMAIN)
}

fn empty_seat() -> SeatOpening {
    SeatOpening {
        address_commitment: NativeField::from_u64(0),
        key_commitment: NativeField::from_u64(0),
        stack: 0,
        bet: 0,
        total_bet: 0,
        pending_addon: 0,
        status: 0,
        folded: false,
        all_in: false,
        occupied: false,
    }
}

fn next_set(mask: u16, capacity: u8, after: u8) -> Result<u8, String> {
    for offset in 1..=capacity {
        let index = (after + offset) % capacity;
        if mask & (1u16 << index) != 0 {
            return Ok(index);
        }
    }
    Err("next-hand mask has no successor".into())
}

fn closed_overlay_native(lifecycle: &TerminalLifecycle) -> Result<NativeField, String> {
    MainnetV0::hash_psd4(&[
        ConsoleField::new_domain_separator(TERMINAL_CLOSED_OVERLAY_DOMAIN),
        lifecycle.table_id,
        NativeField::from_u32(lifecycle.hand_id),
        NativeField::from_u32(lifecycle.call_seq),
        lifecycle.settlement_commitment,
    ])
    .map_err(|error| error.to_string())
}

fn overlay_root_native(
    opening: NativeField,
    economic: NativeField,
    table: NativeField,
    hand: u32,
    participants: u16,
    lineage: NativeField,
) -> Result<NativeField, String> {
    let schedule = round_deal_schedule_root_native(table, hand, participants, opening, lineage)?;
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(ROUND_OVERLAY_STATE_DOMAIN),
        opening,
        economic,
        table,
        NativeField::from_u32(hand),
        NativeField::from_u16(0),
        NativeField::from_u8(1),
        NativeField::from_u16(participants),
        NativeField::from_u16(participants),
        lineage,
        schedule,
    ])
    .map_err(|error| error.to_string())
}

fn derive_post(witness: &NextHandWitness) -> Result<DerivedNextHand, String> {
    let pre = witness.pre_global;
    hash_terminal_global_native(&pre)?;
    witness.pre_lifecycle.validate()?;
    witness.rules.validate()?;
    if witness.pre_lifecycle.table_id != pre.table_id
        || witness.pre_lifecycle.hand_id != pre.hand_id
        || witness.pre_lifecycle.call_seq != pre.call_seq
        || hash_rules_native(&witness.rules)? != pre.rules_root
        || witness.rules.table_id != pre.table_id
        || witness.rules.max_players != pre.seat_capacity
        || witness.overlay_opening_root == NativeField::from_u64(0)
        || witness.deck_lineage_root == NativeField::from_u64(0)
    {
        return Err("next-hand terminal boundary is spliced".into());
    }

    let capacity = usize::from(pre.seat_capacity);
    let mut participants = 0u16;
    let mut stack_sum = 0u64;
    for (index, seat) in witness.pre_seats.iter().enumerate() {
        let occupied = index < capacity && pre.occupied_mask & (1u16 << index) != 0;
        if occupied {
            if !seat.occupied
                || seat.address_commitment == NativeField::from_u64(0)
                || seat.key_commitment == NativeField::from_u64(0)
                || seat.stack == 0
                || seat.bet != 0
                || seat.total_bet != 0
                || seat.pending_addon != 0
                || seat.status != 2
                || seat.folded
                || seat.all_in
            {
                return Err("next-hand occupied seat is not terminal-reset canonical".into());
            }
            participants |= 1u16 << index;
            stack_sum = stack_sum
                .checked_add(seat.stack)
                .ok_or("stack sum overflow")?;
        } else if *seat != empty_seat() {
            return Err("next-hand empty or padded seat is not canonical".into());
        }
    }
    if participants.count_ones() < 2 || stack_sum != pre.chip_pool {
        return Err("next-hand participants or chip pool are invalid".into());
    }
    let post_hand_id = pre.hand_id.checked_add(1).ok_or("hand ID overflow")?;
    if witness.overlay_opening_root
        != deck_opening_root_native(
            pre.table_id,
            post_hand_id,
            participants,
            witness.deck_lineage_root,
            &witness.deck,
        )?
    {
        return Err("next-hand opening root does not commit the complete deck".into());
    }

    let button = next_set(participants, pre.seat_capacity, pre.button)?;
    let small_blind_seat = if participants.count_ones() == 2 {
        button
    } else {
        next_set(participants, pre.seat_capacity, button)?
    };
    let big_blind_seat = next_set(participants, pre.seat_capacity, small_blind_seat)?;

    let mut post_seats = witness.pre_seats;
    for (index, seat) in post_seats.iter_mut().enumerate().take(capacity) {
        let target = if index == usize::from(small_blind_seat) {
            witness.rules.small_blind
        } else if index == usize::from(big_blind_seat) {
            witness.rules.big_blind
        } else {
            0
        };
        let posted = seat.stack.min(target);
        seat.stack -= posted;
        seat.bet = posted;
        seat.total_bet = posted;
        seat.all_in = seat.stack == 0;
        seat.status = if seat.all_in { 4 } else { 2 };
    }

    let current_bet = post_seats[usize::from(small_blind_seat)]
        .bet
        .max(post_seats[usize::from(big_blind_seat)].bet);
    let mut active_mask = 0u16;
    let mut matched_mask = 0u16;
    for (index, seat) in post_seats.iter().enumerate().take(capacity) {
        if seat.occupied && !seat.all_in {
            active_mask |= 1u16 << index;
            if seat.bet == current_bet {
                matched_mask |= 1u16 << index;
            }
        }
    }
    if active_mask.count_ones() < 2 {
        return Err("next-hand all-in start requires a separate relation".into());
    }
    let first_turn = next_set(active_mask, pre.seat_capacity, big_blind_seat)?;
    let aux = MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(NEXT_HAND_AUX_DOMAIN),
        pre.table_id,
        NativeField::from_u32(post_hand_id),
        NativeField::from_u16(participants),
        witness.overlay_opening_root,
        witness.deck_lineage_root,
        witness.pre_lifecycle.settlement_commitment,
    ])
    .map_err(|error| error.to_string())?;
    let post_global = BettingGlobal {
        table_id: pre.table_id,
        rules_root: pre.rules_root,
        hand_id: post_hand_id,
        call_seq: 0,
        street: 2,
        current_turn: first_turn,
        seat_capacity: pre.seat_capacity,
        button,
        acted_mask: 0,
        occupied_mask: participants,
        live_mask: participants,
        active_mask,
        matched_mask,
        dealt_mask: participants,
        deck_contributor_mask: participants,
        current_bet,
        min_raise: witness.rules.big_blind,
        pot: 0,
        chip_pool: pre.chip_pool,
        reveal_phase: 0,
        community_cards_count: 0,
        cards_dealt: u8::try_from(participants.count_ones() * 2)
            .map_err(|_| "cards dealt overflow")?,
        runout_count: 1,
        shared_prefix_len: 0,
        second_board_cards_count: 0,
        other_global_root: aux,
    };
    post_global.validate()?;
    let post_lifecycle = BettingLifecycle {
        table_id: post_global.table_id,
        hand_id: post_global.hand_id,
        call_seq: 0,
        street: 2,
        current_turn: first_turn,
        deadline_subject: first_turn,
        timeout_blocks: witness.rules.betting_timeout_blocks,
        time_bank_root: witness.pre_lifecycle.custody_commitment,
    };
    post_lifecycle.validate(post_global.seat_capacity)?;
    Ok(DerivedNextHand {
        post_global,
        post_seats,
        post_lifecycle,
        small_blind_seat,
        big_blind_seat,
        first_turn,
    })
}

pub fn complete_next_hand_witness(
    witness: &mut NextHandWitness,
    manifest_digest: NativeField,
) -> Result<NextHandStateTransition, String> {
    if manifest_digest == NativeField::from_u64(0) {
        return Err("next-hand manifest digest is zero".into());
    }
    let derived = derive_post(witness)?;
    let pre_state = compose_state_root_native(
        hash_terminal_global_native(&witness.pre_global)?,
        compute_full_seat_root_native(&witness.pre_seats, witness.pre_global.seat_capacity)?,
        hash_bet_vector_native(witness.pre_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let post_bets = derived.post_seats.map(|seat| seat.bet);
    let post_state = compose_state_root_native(
        hash_global_native(&derived.post_global)?,
        compute_full_seat_root_native(&derived.post_seats, derived.post_global.seat_capacity)?,
        hash_bet_vector_native(derived.post_global.seat_capacity, &post_bets)?,
    )?;
    let pre_lifecycle = hash_terminal_lifecycle_native(&witness.pre_lifecycle)?;
    let post_lifecycle =
        hash_lifecycle_native(&derived.post_lifecycle, derived.post_global.seat_capacity)?;
    let pre_overlay = closed_overlay_native(&witness.pre_lifecycle)?;
    let reveal_schedule_root = round_deal_schedule_root_native(
        derived.post_global.table_id,
        derived.post_global.hand_id,
        derived.post_global.occupied_mask,
        witness.overlay_opening_root,
        witness.deck_lineage_root,
    )?;
    let post_overlay = RoundOverlayState {
        opening_root: witness.overlay_opening_root,
        economic_state_root: post_state,
        table_id: derived.post_global.table_id,
        hand_id: derived.post_global.hand_id,
        action_index: 0,
        phase: 1,
        participant_mask: derived.post_global.occupied_mask,
        shuffle_mask: derived.post_global.occupied_mask,
        deck_lineage_root: witness.deck_lineage_root,
        reveal_schedule_root,
    };
    let post_overlay_root = post_overlay.digest(derived.post_global.seat_capacity)?;
    witness.transition = NextHandTransition {
        table_id: derived.post_global.table_id,
        pre_hand_id: witness.pre_global.hand_id,
        post_hand_id: derived.post_global.hand_id,
        pre_call_seq: witness.pre_global.call_seq,
        post_call_seq: 0,
        pre_state_root: pre_state,
        post_state_root: post_state,
        pre_lifecycle_root: pre_lifecycle,
        post_lifecycle_root: post_lifecycle,
        pre_overlay_root: pre_overlay,
        post_overlay_root,
        timeout_blocks: witness.rules.betting_timeout_blocks,
        circuit_id: next_hand_circuit_id(),
        manifest_digest,
    };
    Ok(NextHandStateTransition {
        post_global: derived.post_global,
        post_seats: derived.post_seats,
        post_lifecycle: derived.post_lifecycle,
        post_overlay,
    })
}

pub fn derive_next_hand_public_inputs(
    witness: &NextHandWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<NextHandPublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0) || fee_config_hash == NativeField::from_u64(0) {
        return Err("next-hand deployment identity is zero".into());
    }
    let derived = derive_post(witness)?;
    let pre_state = compose_state_root_native(
        hash_terminal_global_native(&witness.pre_global)?,
        compute_full_seat_root_native(&witness.pre_seats, witness.pre_global.seat_capacity)?,
        hash_bet_vector_native(witness.pre_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let post_bets = derived.post_seats.map(|seat| seat.bet);
    let post_state = compose_state_root_native(
        hash_global_native(&derived.post_global)?,
        compute_full_seat_root_native(&derived.post_seats, derived.post_global.seat_capacity)?,
        hash_bet_vector_native(derived.post_global.seat_capacity, &post_bets)?,
    )?;
    let pre_lifecycle = hash_terminal_lifecycle_native(&witness.pre_lifecycle)?;
    let post_lifecycle =
        hash_lifecycle_native(&derived.post_lifecycle, derived.post_global.seat_capacity)?;
    let pre_overlay = closed_overlay_native(&witness.pre_lifecycle)?;
    let post_overlay = overlay_root_native(
        witness.overlay_opening_root,
        post_state,
        derived.post_global.table_id,
        derived.post_global.hand_id,
        derived.post_global.occupied_mask,
        witness.deck_lineage_root,
    )?;
    let transition = &witness.transition;
    transition.validate()?;
    if transition.circuit_id != next_hand_circuit_id()
        || transition.manifest_digest != manifest_digest
        || transition.table_id != derived.post_global.table_id
        || transition.pre_hand_id != witness.pre_global.hand_id
        || transition.post_hand_id != derived.post_global.hand_id
        || transition.pre_call_seq != witness.pre_global.call_seq
        || transition.post_call_seq != 0
        || transition.pre_state_root != pre_state
        || transition.post_state_root != post_state
        || transition.pre_lifecycle_root != pre_lifecycle
        || transition.post_lifecycle_root != post_lifecycle
        || transition.pre_overlay_root != pre_overlay
        || transition.post_overlay_root != post_overlay
        || transition.timeout_blocks != witness.rules.betting_timeout_blocks
    {
        return Err("next-hand transition differs from derived boundary".into());
    }
    let mut public = NextHandPublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: transition.circuit_id,
        manifest_digest,
        table_id: derived.post_global.table_id,
        pre_hand_id: transition.pre_hand_id,
        post_hand_id: transition.post_hand_id,
        pre_call_seq: transition.pre_call_seq,
        post_call_seq: transition.post_call_seq,
        pre_state_root: pre_state,
        post_state_root: post_state,
        pre_lifecycle_root: pre_lifecycle,
        post_lifecycle_root: post_lifecycle,
        rules_root: derived.post_global.rules_root,
        fee_config_hash,
        pre_button: witness.pre_global.button,
        post_button: derived.post_global.button,
        small_blind_seat: derived.small_blind_seat,
        big_blind_seat: derived.big_blind_seat,
        first_turn: derived.first_turn,
        participant_mask: derived.post_global.occupied_mask,
        chip_pool: derived.post_global.chip_pool,
        pre_overlay_root: pre_overlay,
        post_overlay_root: post_overlay,
        overlay_opening_root: witness.overlay_opening_root,
        deck_lineage_root: witness.deck_lineage_root,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    let mut fields = vec![ConsoleField::new_domain_separator(
        NEXT_HAND_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..27].iter().copied());
    public.nullifier = MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())?;
    Ok(public)
}

pub fn validate_next_hand_native(
    public: &NextHandPublicInputs,
    witness: &NextHandWitness,
) -> Result<(), String> {
    let expected =
        derive_next_hand_public_inputs(witness, public.manifest_digest, public.fee_config_hash)?;
    if public != &expected || public.nullifier == NativeField::from_u64(0) {
        return Err("next-hand public statement differs from openings".into());
    }
    Ok(())
}

const PI_PROTOCOL: usize = 0;
const PI_CIRCUIT: usize = 1;
const PI_MANIFEST: usize = 2;
const PI_TABLE: usize = 3;
const PI_PRE_HAND: usize = 4;
const PI_POST_HAND: usize = 5;
const PI_PRE_SEQ: usize = 6;
const PI_POST_SEQ: usize = 7;
const PI_PRE_STATE: usize = 8;
const PI_POST_STATE: usize = 9;
const PI_PRE_LIFECYCLE: usize = 10;
const PI_POST_LIFECYCLE: usize = 11;
const PI_RULES: usize = 12;
const PI_FEE: usize = 13;
const PI_PRE_BUTTON: usize = 14;
const PI_POST_BUTTON: usize = 15;
const PI_SMALL_BLIND: usize = 16;
const PI_BIG_BLIND: usize = 17;
const PI_FIRST_TURN: usize = 18;
const PI_PARTICIPANTS: usize = 19;
const PI_CHIP_POOL: usize = 20;
const PI_PRE_OVERLAY: usize = 21;
const PI_POST_OVERLAY: usize = 22;
const PI_OPENING: usize = 23;
const PI_LINEAGE: usize = 24;
const PI_TIMEOUT: usize = 25;
const PI_TRANSITION: usize = 26;
const PI_NULLIFIER: usize = 27;

fn successor(current: &U8<E>, capacity: &U8<E>) -> U8<E> {
    let plus_one = current + u8_constant(1);
    U8::ternary(&plus_one.is_equal(capacity), &U8::zero(), &plus_one)
}

/// Return the first set bit after `after`, wrapping at the authenticated table
/// capacity. The selected value is derived entirely inside the circuit; no
/// private witness branch chooses the successor.
fn successor_in_mask(mask: &U16<E>, capacity: &U8<E>, after: &U8<E>) -> U8<E> {
    let mut cursor = after.clone();
    let mut found = Boolean::constant(false);
    let mut selected = CircuitField::zero();
    for _ in 0..MAX_SEATS {
        cursor = successor(&cursor, capacity);
        let eligible = select_mask_bit(mask, &cursor);
        let first = &found.clone().not() & &eligible;
        selected += CircuitField::from_boolean(&first) * cursor.to_field();
        found |= eligible;
    }
    assert_true(&found);
    let result = U8::from_field(selected);
    assert_true(&result.is_less_than(capacity));
    assert_true(&select_mask_bit(mask, &result));
    result
}

fn count_mask(mask: &U16<E>) -> U8<E> {
    mask.to_bits_le()
        .iter()
        .take(MAX_SEATS)
        .fold(U8::zero(), |sum, bit| {
            sum.add_checked(&U8::ternary(bit, &U8::one(), &U8::zero()))
        })
}

fn closed_overlay_circuit(
    lifecycle: &crate::incremental_state::CircuitTerminalLifecycle,
) -> CircuitField {
    E::hash_psd4(&[
        domain(TERMINAL_CLOSED_OVERLAY_DOMAIN),
        lifecycle.table_id.clone(),
        lifecycle.hand_id.to_field(),
        lifecycle.call_seq.to_field(),
        lifecycle.settlement_commitment.clone(),
    ])
}

fn schedule_root_circuit(
    table: CircuitField,
    hand: CircuitField,
    participants: CircuitField,
    opening: CircuitField,
    lineage: CircuitField,
) -> CircuitField {
    E::hash_psd8(&[
        domain(ROUND_DEAL_SCHEDULE_DOMAIN),
        table,
        hand,
        participants,
        opening,
        lineage,
    ])
}

fn emit_constraints(public: &[CircuitField], witness: &NextHandWitness) {
    debug_assert_eq!(public.len(), NEXT_HAND_PUBLIC_INPUT_COUNT);
    assert_eq(
        public[PI_PROTOCOL].clone(),
        constant(u64::from(PROTOCOL_VERSION)),
    );
    assert_eq(
        public[PI_CIRCUIT].clone(),
        domain(NEXT_HAND_CIRCUIT_ID_DOMAIN),
    );
    for index in [
        PI_MANIFEST,
        PI_TABLE,
        PI_PRE_STATE,
        PI_POST_STATE,
        PI_PRE_LIFECYCLE,
        PI_POST_LIFECYCLE,
        PI_RULES,
        PI_FEE,
        PI_PRE_OVERLAY,
        PI_POST_OVERLAY,
        PI_OPENING,
        PI_LINEAGE,
        PI_TRANSITION,
        PI_NULLIFIER,
    ] {
        assert_true(&public[index].is_not_equal(&CircuitField::zero()));
    }

    let pre = inject_global(&witness.pre_global);
    constrain_terminal_global(&pre);
    for (actual, expected) in [
        (pre.table_id.clone(), public[PI_TABLE].clone()),
        (pre.hand_id.to_field(), public[PI_PRE_HAND].clone()),
        (pre.call_seq.to_field(), public[PI_PRE_SEQ].clone()),
        (pre.rules_root.clone(), public[PI_RULES].clone()),
        (pre.button.to_field(), public[PI_PRE_BUTTON].clone()),
        (pre.chip_pool.to_field(), public[PI_CHIP_POOL].clone()),
    ] {
        assert_eq(actual, expected);
    }

    let rules = inject_rules(&witness.rules);
    constrain_rules(&rules);
    assert_eq(hash_rules(&rules), public[PI_RULES].clone());
    assert_eq(rules.table_id.clone(), pre.table_id.clone());
    assert_eq(rules.max_players.to_field(), pre.seat_capacity.to_field());
    assert_eq(
        rules.betting_timeout_blocks.to_field(),
        public[PI_TIMEOUT].clone(),
    );

    let terminal_lifecycle = inject_terminal_lifecycle(&witness.pre_lifecycle);
    assert_eq(terminal_lifecycle.table_id.clone(), pre.table_id.clone());
    assert_eq(
        terminal_lifecycle.hand_id.to_field(),
        pre.hand_id.to_field(),
    );
    assert_eq(
        terminal_lifecycle.call_seq.to_field(),
        pre.call_seq.to_field(),
    );
    assert_eq(terminal_lifecycle.phase.to_field(), constant(6));
    assert_true(
        &terminal_lifecycle
            .settlement_commitment
            .is_not_equal(&CircuitField::zero()),
    );
    assert_true(
        &terminal_lifecycle
            .custody_commitment
            .is_not_equal(&CircuitField::zero()),
    );
    assert_eq(
        hash_terminal_lifecycle(&terminal_lifecycle),
        public[PI_PRE_LIFECYCLE].clone(),
    );
    assert_eq(
        closed_overlay_circuit(&terminal_lifecycle),
        public[PI_PRE_OVERLAY].clone(),
    );

    let seats = inject_seats(&witness.pre_seats);
    let occupied_bits = pre.occupied_mask.to_bits_le();
    let mut stack_sum = U64::<E>::zero();
    for (index, seat) in seats.iter().enumerate() {
        let seat_index = u8_constant(index as u8);
        let in_capacity = seat_index.is_less_than(&pre.seat_capacity);
        let occupied = &in_capacity & &occupied_bits[index];
        assert_eq(
            CircuitField::from_boolean(&seat.occupied),
            CircuitField::from_boolean(&occupied),
        );
        assert_equal_when(&occupied, seat.status.to_field(), u8_constant(2).to_field());
        for value in [
            seat.bet.to_field(),
            seat.total_bet.to_field(),
            seat.pending_addon.to_field(),
            CircuitField::from_boolean(&seat.folded),
            CircuitField::from_boolean(&seat.all_in),
        ] {
            assert_equal_when(&occupied, value, CircuitField::zero());
        }
        assert_true(
            &(&occupied.clone().not()
                | &seat.address_commitment.is_not_equal(&CircuitField::zero())),
        );
        assert_true(
            &(&occupied.clone().not() | &seat.key_commitment.is_not_equal(&CircuitField::zero())),
        );
        assert_true(&(&occupied.clone().not() | &seat.stack.is_not_equal(&U64::zero())));
        let empty = occupied.not();
        for value in [
            seat.address_commitment.clone(),
            seat.key_commitment.clone(),
            seat.stack.to_field(),
            seat.bet.to_field(),
            seat.total_bet.to_field(),
            seat.pending_addon.to_field(),
            seat.status.to_field(),
            CircuitField::from_boolean(&seat.folded),
            CircuitField::from_boolean(&seat.all_in),
            CircuitField::from_boolean(&seat.occupied),
        ] {
            assert_equal_when(&empty, value, CircuitField::zero());
        }
        stack_sum = stack_sum.add_checked(&seat.stack);
    }
    assert_eq(stack_sum.to_field(), pre.chip_pool.to_field());
    assert_eq(
        pre.occupied_mask.to_field(),
        public[PI_PARTICIPANTS].clone(),
    );
    let participant_count = count_mask(&pre.occupied_mask);
    assert_true(&participant_count.is_greater_than_or_equal(&u8_constant(2)));

    let post_button = successor_in_mask(&pre.occupied_mask, &pre.seat_capacity, &pre.button);
    assert_eq(post_button.to_field(), public[PI_POST_BUTTON].clone());
    let successor_after_button =
        successor_in_mask(&pre.occupied_mask, &pre.seat_capacity, &post_button);
    let heads_up = participant_count.is_equal(&u8_constant(2));
    let small_blind = U8::ternary(&heads_up, &post_button, &successor_after_button);
    assert_eq(small_blind.to_field(), public[PI_SMALL_BLIND].clone());
    let big_blind = successor_in_mask(&pre.occupied_mask, &pre.seat_capacity, &small_blind);
    assert_eq(big_blind.to_field(), public[PI_BIG_BLIND].clone());

    let mut post_seats = Vec::with_capacity(MAX_SEATS);
    let mut post_bets = Vec::with_capacity(MAX_SEATS);
    let mut active_bits = Vec::with_capacity(16);
    let mut matched_bits = Vec::with_capacity(16);
    let mut small_posted = U64::<E>::zero();
    let mut big_posted = U64::<E>::zero();
    for (index, seat) in seats.iter().enumerate() {
        let seat_index = u8_constant(index as u8);
        let is_small = seat_index.is_equal(&small_blind);
        let is_big = seat_index.is_equal(&big_blind);
        let target = U64::ternary(
            &is_small,
            &rules.small_blind,
            &U64::ternary(&is_big, &rules.big_blind, &U64::zero()),
        );
        let posted = U64::ternary(&seat.stack.is_less_than(&target), &seat.stack, &target);
        let post_stack = seat.stack.sub_checked(&posted);
        let all_in = &seat.occupied & &post_stack.is_equal(&U64::zero());
        let active = &seat.occupied & &all_in.clone().not();
        let post_seat = CircuitSeat {
            address_commitment: seat.address_commitment.clone(),
            key_commitment: seat.key_commitment.clone(),
            stack: post_stack,
            bet: posted.clone(),
            total_bet: posted.clone(),
            pending_addon: U64::zero(),
            status: U8::ternary(&all_in, &u8_constant(4), &seat.status),
            folded: Boolean::constant(false),
            all_in,
            occupied: seat.occupied.clone(),
        };
        small_posted = small_posted.add_checked(&U64::ternary(&is_small, &posted, &U64::zero()));
        big_posted = big_posted.add_checked(&U64::ternary(&is_big, &posted, &U64::zero()));
        active_bits.push(active);
        post_bets.push(posted);
        post_seats.push(post_seat);
    }
    let current_bet = U64::ternary(
        &small_posted.is_less_than(&big_posted),
        &big_posted,
        &small_posted,
    );
    for (active, seat) in active_bits.iter().zip(&post_seats) {
        matched_bits.push(active & &seat.bet.is_equal(&current_bet));
    }
    active_bits.extend(std::iter::repeat_n(
        Boolean::constant(false),
        16 - MAX_SEATS,
    ));
    matched_bits.extend(std::iter::repeat_n(
        Boolean::constant(false),
        16 - MAX_SEATS,
    ));
    let active_mask = U16::from_bits_le(&active_bits);
    let matched_mask = U16::from_bits_le(&matched_bits);
    assert_true(&count_mask(&active_mask).is_greater_than_or_equal(&u8_constant(2)));
    let first_turn = successor_in_mask(&active_mask, &pre.seat_capacity, &big_blind);
    assert_eq(first_turn.to_field(), public[PI_FIRST_TURN].clone());

    let post_hand = pre.hand_id.add_checked(&U32::one());
    assert_eq(post_hand.to_field(), public[PI_POST_HAND].clone());
    assert_eq(public[PI_POST_SEQ].clone(), CircuitField::zero());
    let opening = public[PI_OPENING].clone();
    let lineage = public[PI_LINEAGE].clone();
    let deck = inject_and_constrain_deck(&witness.deck);
    constrain_deck_opening_root(
        opening.clone(),
        pre.table_id.clone(),
        post_hand.to_field(),
        pre.occupied_mask.to_field(),
        lineage.clone(),
        &deck,
    );
    let aux = E::hash_psd8(&[
        domain(NEXT_HAND_AUX_DOMAIN),
        pre.table_id.clone(),
        post_hand.to_field(),
        pre.occupied_mask.to_field(),
        opening.clone(),
        lineage.clone(),
        terminal_lifecycle.settlement_commitment.clone(),
    ]);
    let post = CircuitBettingGlobal {
        table_id: pre.table_id.clone(),
        rules_root: pre.rules_root.clone(),
        hand_id: post_hand.clone(),
        call_seq: U32::zero(),
        street: u8_constant(2),
        current_turn: first_turn.clone(),
        seat_capacity: pre.seat_capacity.clone(),
        button: post_button,
        acted_mask: U16::zero(),
        occupied_mask: pre.occupied_mask.clone(),
        live_mask: pre.occupied_mask.clone(),
        active_mask,
        matched_mask,
        dealt_mask: pre.occupied_mask.clone(),
        deck_contributor_mask: pre.occupied_mask.clone(),
        current_bet,
        min_raise: rules.big_blind.clone(),
        pot: U64::zero(),
        chip_pool: pre.chip_pool.clone(),
        reveal_phase: U8::zero(),
        community_cards_count: U8::zero(),
        cards_dealt: participant_count.mul_checked(&u8_constant(2)),
        runout_count: u8_constant(1),
        shared_prefix_len: U8::zero(),
        second_board_cards_count: U8::zero(),
        other_global_root: aux,
    };
    constrain_global(&post);

    let zero_bets = (0..MAX_SEATS).map(|_| U64::<E>::zero()).collect::<Vec<_>>();
    let pre_state = compose_state_root(
        hash_global(&pre),
        compute_full_seat_root(&seats, &pre.seat_capacity),
        hash_bet_vector(&pre.seat_capacity, &zero_bets),
    );
    let post_state = compose_state_root(
        hash_global(&post),
        compute_full_seat_root(&post_seats, &post.seat_capacity),
        hash_bet_vector(&post.seat_capacity, &post_bets),
    );
    assert_eq(pre_state.clone(), public[PI_PRE_STATE].clone());
    assert_eq(post_state.clone(), public[PI_POST_STATE].clone());

    let post_lifecycle = CircuitLifecycle {
        table_id: post.table_id.clone(),
        hand_id: post.hand_id.clone(),
        call_seq: U32::zero(),
        street: u8_constant(2),
        current_turn: first_turn.clone(),
        deadline_subject: first_turn,
        timeout_blocks: rules.betting_timeout_blocks.clone(),
        time_bank_root: terminal_lifecycle.custody_commitment.clone(),
    };
    assert_eq(
        hash_lifecycle(&post_lifecycle),
        public[PI_POST_LIFECYCLE].clone(),
    );
    let schedule = schedule_root_circuit(
        post.table_id.clone(),
        post.hand_id.to_field(),
        post.occupied_mask.to_field(),
        opening.clone(),
        lineage.clone(),
    );
    let post_overlay = E::hash_psd8(&[
        domain(ROUND_OVERLAY_STATE_DOMAIN),
        opening,
        post_state.clone(),
        post.table_id.clone(),
        post.hand_id.to_field(),
        CircuitField::zero(),
        constant(1),
        post.occupied_mask.to_field(),
        post.occupied_mask.to_field(),
        lineage,
        schedule,
    ]);
    assert_eq(post_overlay.clone(), public[PI_POST_OVERLAY].clone());

    let transition = &witness.transition;
    let transition_fields = [
        CircuitField::new(Mode::Private, transition.table_id),
        U32::new(Mode::Private, ConsoleU32::new(transition.pre_hand_id)).to_field(),
        U32::new(Mode::Private, ConsoleU32::new(transition.post_hand_id)).to_field(),
        U32::new(Mode::Private, ConsoleU32::new(transition.pre_call_seq)).to_field(),
        U32::new(Mode::Private, ConsoleU32::new(transition.post_call_seq)).to_field(),
        CircuitField::new(Mode::Private, transition.pre_state_root),
        CircuitField::new(Mode::Private, transition.post_state_root),
        CircuitField::new(Mode::Private, transition.pre_lifecycle_root),
        CircuitField::new(Mode::Private, transition.post_lifecycle_root),
        CircuitField::new(Mode::Private, transition.pre_overlay_root),
        CircuitField::new(Mode::Private, transition.post_overlay_root),
        U32::new(Mode::Private, ConsoleU32::new(transition.timeout_blocks)).to_field(),
        CircuitField::new(Mode::Private, transition.circuit_id),
        CircuitField::new(Mode::Private, transition.manifest_digest),
    ];
    for (actual, expected) in transition_fields.iter().cloned().zip([
        public[PI_TABLE].clone(),
        public[PI_PRE_HAND].clone(),
        public[PI_POST_HAND].clone(),
        public[PI_PRE_SEQ].clone(),
        public[PI_POST_SEQ].clone(),
        public[PI_PRE_STATE].clone(),
        public[PI_POST_STATE].clone(),
        public[PI_PRE_LIFECYCLE].clone(),
        public[PI_POST_LIFECYCLE].clone(),
        public[PI_PRE_OVERLAY].clone(),
        public[PI_POST_OVERLAY].clone(),
        public[PI_TIMEOUT].clone(),
        public[PI_CIRCUIT].clone(),
        public[PI_MANIFEST].clone(),
    ]) {
        assert_eq(actual, expected);
    }
    let mut transition_hash_fields = vec![domain(NEXT_HAND_TRANSITION_DOMAIN)];
    transition_hash_fields.extend(transition_fields);
    assert_eq(
        E::hash_psd8(&transition_hash_fields),
        public[PI_TRANSITION].clone(),
    );
    let mut nullifier_fields = vec![domain(NEXT_HAND_NULLIFIER_DOMAIN)];
    nullifier_fields.extend(public[PI_CIRCUIT..PI_NULLIFIER].iter().cloned());
    assert_eq(
        E::hash_psd8(&nullifier_fields),
        public[PI_NULLIFIER].clone(),
    );
}

pub fn evaluate_next_hand_assignment(
    inputs: &NextHandPublicInputs,
    witness: &NextHandWitness,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    E::initialize_global_constants();
    let public = inputs
        .to_console_fields()
        .into_iter()
        .map(|value| CircuitField::new(Mode::Public, value))
        .collect::<Vec<_>>();
    emit_constraints(&public, witness);
    let satisfied = E::is_satisfied();
    let assignment = E::eject_assignment_and_reset();
    (satisfied, assignment)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (NextHandPublicInputs, NextHandWitness) {
        let table = NativeField::from_u64(2_000);
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(2_001),
        };
        let mut seats = [empty_seat(); MAX_SEATS];
        for (index, stack) in [100, 80, 60].into_iter().enumerate() {
            seats[index] = SeatOpening {
                address_commitment: NativeField::from_u64(2_100 + index as u64),
                key_commitment: NativeField::from_u64(2_200 + index as u64),
                stack,
                bet: 0,
                total_bet: 0,
                pending_addon: 0,
                status: 2,
                folded: false,
                all_in: false,
                occupied: true,
            };
        }
        let pre = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 7,
            call_seq: 18,
            street: 6,
            current_turn: u8::MAX,
            seat_capacity: 3,
            button: 0,
            acted_mask: 0,
            occupied_mask: 0b111,
            live_mask: 0,
            active_mask: 0,
            matched_mask: 0,
            dealt_mask: 0,
            deck_contributor_mask: 0,
            current_bet: 0,
            min_raise: 0,
            pot: 0,
            chip_pool: 240,
            reveal_phase: 6,
            community_cards_count: 0,
            cards_dealt: 0,
            runout_count: 0,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(2_002),
        };
        let lifecycle = TerminalLifecycle {
            table_id: table,
            hand_id: 7,
            call_seq: 18,
            phase: 6,
            settlement_commitment: NativeField::from_u64(2_003),
            custody_commitment: NativeField::from_u64(2_004),
        };
        let manifest = NativeField::from_u64(2_007);
        let mut witness = NextHandWitness {
            pre_global: pre,
            pre_seats: seats,
            pre_lifecycle: lifecycle,
            rules,
            deck_lineage_root: NativeField::from_u64(2_006),
            deck: std::array::from_fn(|index| index as u8),
            overlay_opening_root: NativeField::from_u64(1),
            transition: NextHandTransition {
                table_id: table,
                pre_hand_id: 7,
                post_hand_id: 8,
                pre_call_seq: 18,
                post_call_seq: 0,
                pre_state_root: NativeField::from_u64(1),
                post_state_root: NativeField::from_u64(2),
                pre_lifecycle_root: NativeField::from_u64(3),
                post_lifecycle_root: NativeField::from_u64(4),
                pre_overlay_root: NativeField::from_u64(5),
                post_overlay_root: NativeField::from_u64(6),
                timeout_blocks: 10,
                circuit_id: next_hand_circuit_id(),
                manifest_digest: manifest,
            },
        };
        witness.overlay_opening_root =
            deck_opening_root_native(table, 8, 0b111, witness.deck_lineage_root, &witness.deck)
                .unwrap();
        let derived = derive_post(&witness).unwrap();
        let pre_state = compose_state_root_native(
            hash_terminal_global_native(&pre).unwrap(),
            compute_full_seat_root_native(&seats, 3).unwrap(),
            hash_bet_vector_native(3, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        let post_state = compose_state_root_native(
            hash_global_native(&derived.post_global).unwrap(),
            compute_full_seat_root_native(&derived.post_seats, 3).unwrap(),
            hash_bet_vector_native(3, &derived.post_seats.map(|seat| seat.bet)).unwrap(),
        )
        .unwrap();
        witness.transition.pre_state_root = pre_state;
        witness.transition.post_state_root = post_state;
        witness.transition.pre_lifecycle_root = hash_terminal_lifecycle_native(&lifecycle).unwrap();
        witness.transition.post_lifecycle_root =
            hash_lifecycle_native(&derived.post_lifecycle, 3).unwrap();
        witness.transition.pre_overlay_root = closed_overlay_native(&lifecycle).unwrap();
        witness.transition.post_overlay_root = overlay_root_native(
            witness.overlay_opening_root,
            post_state,
            table,
            8,
            0b111,
            witness.deck_lineage_root,
        )
        .unwrap();
        let public =
            derive_next_hand_public_inputs(&witness, manifest, NativeField::from_u64(2_008))
                .unwrap();
        (public, witness)
    }

    #[test]
    fn next_hand_derives_button_blinds_turn_and_overlay() {
        let (public, witness) = fixture();
        assert_eq!(public.post_hand_id, 8);
        assert_eq!(public.post_call_seq, 0);
        assert_eq!(public.post_button, 1);
        assert_eq!(public.small_blind_seat, 2);
        assert_eq!(public.big_blind_seat, 0);
        assert_eq!(public.first_turn, 1);
        assert_eq!(
            public.pre_overlay_root,
            crate::fold_uncontested_terminal::closed_overlay_native(
                witness.pre_lifecycle.table_id,
                witness.pre_lifecycle.hand_id,
                witness.pre_lifecycle.call_seq,
                witness.pre_lifecycle.settlement_commitment,
            )
            .unwrap(),
        );
        validate_next_hand_native(&public, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_next_hand_assignment(&public, &witness).0);
    }

    #[test]
    fn blind_lineage_and_terminal_splices_are_rejected() {
        let (public, witness) = fixture();
        let mut bad_rules = witness.clone();
        bad_rules.rules.big_blind += 1;
        assert!(validate_next_hand_native(&public, &bad_rules).is_err());
        let mut bad_lineage = witness.clone();
        bad_lineage.deck_lineage_root += NativeField::from_u64(1);
        assert!(validate_next_hand_native(&public, &bad_lineage).is_err());
        let mut bad_deck = witness.clone();
        bad_deck.deck.swap(0, 1);
        assert!(validate_next_hand_native(&public, &bad_deck).is_err());
        let mut bad_terminal = witness;
        bad_terminal.pre_seats[1].stack += 1;
        assert!(validate_next_hand_native(&public, &bad_terminal).is_err());
        #[cfg(feature = "r1cs-tests")]
        assert!(!evaluate_next_hand_assignment(&public, &bad_terminal).0);
    }
}
