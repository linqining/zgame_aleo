use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::{Field as ConsoleField, U8 as ConsoleU8, U16 as ConsoleU16, U32 as ConsoleU32},
};

use crate::{
    deck::{
        DECK_SIZE, constrain_deck_opening_root, deck_opening_root_native, inject_and_constrain_deck,
    },
    incremental_state::{
        BettingGlobal, BettingLifecycle, BettingRules, CircuitBettingGlobal, CircuitField,
        CircuitLifecycle, E, MAX_SEATS, RevealLifecycle, SeatOpening, assert_eq, assert_equal_when,
        assert_true, compose_state_root, compose_state_root_native, compute_full_seat_root,
        compute_full_seat_root_native, constant, constrain_global, constrain_reveal_global,
        constrain_rules, domain, hash_bet_vector, hash_bet_vector_native, hash_global,
        hash_global_native, hash_lifecycle, hash_lifecycle_native, hash_reveal_global_native,
        hash_reveal_lifecycle, hash_reveal_lifecycle_native, hash_rules, hash_rules_native,
        inject_global, inject_reveal_lifecycle, inject_rules, inject_seats, select_mask_bit,
        u8_constant,
    },
    round_advance::{
        ROUND_DEAL_SCHEDULE_DOMAIN, ROUND_OVERLAY_STATE_DOMAIN, RoundOverlayState,
        round_deal_schedule_root_native,
    },
    showdown::NO_CARD,
    transition::{
        AsyncTransition, NativeField, hash_async_transition_circuit, inject_async_transition,
    },
};

pub const PROTOCOL_VERSION: u8 = 1;
pub const REVEAL_COMPLETE_PUBLIC_INPUT_COUNT: usize = 25;
pub const REVEAL_COMPLETE_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.reveal-complete.incremental.async.v1";
pub const REVEAL_COMPLETE_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.reveal-complete.incremental.async.v1";
pub const REVEALED_BOARD_DOMAIN: &str = "zgame.aleo.poker.revealed-board.v1";
pub const REVEAL_COMPLETE_TIME_BANK_DOMAIN: &str = "zgame.aleo.poker.reveal-complete.time-bank.v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealCompleteWitness {
    pub pre_global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub pre_lifecycle: RevealLifecycle,
    pub rules: BettingRules,
    pub pre_overlay: RoundOverlayState,
    pub deck: [u8; DECK_SIZE],
    pub async_transition: AsyncTransition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealCompleteTransition {
    pub post_global: BettingGlobal,
    pub post_lifecycle: BettingLifecycle,
    pub board: [u8; 5],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealCompletePublicInputs {
    pub protocol_version: u8,
    pub circuit_id: NativeField,
    pub manifest_digest: NativeField,
    pub table_id: NativeField,
    pub hand_id: u32,
    pub pre_call_seq: u32,
    pub post_call_seq: u32,
    pub pre_state_root: NativeField,
    pub post_state_root: NativeField,
    pub pre_lifecycle_root: NativeField,
    pub post_lifecycle_root: NativeField,
    pub rules_root: NativeField,
    pub fee_config_hash: NativeField,
    pub street: u8,
    pub next_turn: u8,
    pub participant_mask: u16,
    pub board_root: NativeField,
    pub overlay_action: u16,
    pub opening_root: NativeField,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
    pub reveal_timeout_blocks: u32,
}

impl RevealCompletePublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; REVEAL_COMPLETE_PUBLIC_INPUT_COUNT] {
        [
            NativeField::from_u8(self.protocol_version),
            self.circuit_id,
            self.manifest_digest,
            self.table_id,
            NativeField::from_u32(self.hand_id),
            NativeField::from_u32(self.pre_call_seq),
            NativeField::from_u32(self.post_call_seq),
            self.pre_state_root,
            self.post_state_root,
            self.pre_lifecycle_root,
            self.post_lifecycle_root,
            self.rules_root,
            self.fee_config_hash,
            NativeField::from_u8(self.street),
            NativeField::from_u8(self.next_turn),
            NativeField::from_u16(self.participant_mask),
            self.board_root,
            NativeField::from_u16(self.overlay_action),
            self.opening_root,
            self.pre_overlay_root,
            self.post_overlay_root,
            NativeField::from_u32(self.timeout_blocks),
            self.transition_commitment,
            self.nullifier,
            NativeField::from_u32(self.reveal_timeout_blocks),
        ]
    }
}

pub fn reveal_complete_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(REVEAL_COMPLETE_CIRCUIT_ID_DOMAIN)
}

fn next_set(mask: u16, capacity: u8, after: u8) -> Result<u8, String> {
    for offset in 1..=capacity {
        let index = (after + offset) % capacity;
        if mask & (1u16 << index) != 0 {
            return Ok(index);
        }
    }
    Err("reveal-complete active mask has no successor".into())
}

fn board_from_deck(deck: &[u8; DECK_SIZE], participant_mask: u16, count: u8) -> [u8; 5] {
    let start = participant_mask.count_ones() as usize * 2;
    std::array::from_fn(|index| {
        if index < usize::from(count) {
            deck[start + index]
        } else {
            NO_CARD
        }
    })
}

pub fn revealed_board_root_native(street: u8, board: &[u8; 5]) -> Result<NativeField, String> {
    let count = match street {
        3 => 3,
        4 => 4,
        _ => return Err("reveal-complete street is not flop or turn".into()),
    };
    if board[..count].iter().any(|card| *card >= 52)
        || board[count..].iter().any(|card| *card != NO_CARD)
    {
        return Err("revealed board is not canonically padded".into());
    }
    let mut fields = vec![
        ConsoleField::new_domain_separator(REVEALED_BOARD_DOMAIN),
        NativeField::from_u8(street),
    ];
    fields.extend(board.iter().copied().map(NativeField::from_u8));
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

fn time_bank_root_native(
    table_id: NativeField,
    hand_id: u32,
    post_call_seq: u32,
    pre_overlay_root: NativeField,
) -> Result<NativeField, String> {
    MainnetV0::hash_psd4(&[
        ConsoleField::new_domain_separator(REVEAL_COMPLETE_TIME_BANK_DOMAIN),
        table_id,
        NativeField::from_u32(hand_id),
        NativeField::from_u32(post_call_seq),
        pre_overlay_root,
    ])
    .map_err(|error| error.to_string())
}

fn derive_transition(witness: &RevealCompleteWitness) -> Result<RevealCompleteTransition, String> {
    let pre = witness.pre_global;
    hash_reveal_global_native(&pre)?;
    witness.rules.validate()?;
    witness.pre_lifecycle.validate()?;
    witness.pre_overlay.validate(pre.seat_capacity)?;
    if !matches!(pre.street, 3 | 4)
        || pre.reveal_phase != pre.street
        || pre.current_turn != u8::MAX
        || pre.runout_count != 1
        || pre.shared_prefix_len != 0
        || pre.second_board_cards_count != 0
        || pre.community_cards_count != if pre.street == 3 { 3 } else { 4 }
        || pre.dealt_mask != pre.deck_contributor_mask
        || pre.active_mask.count_ones() < 2
        || hash_rules_native(&witness.rules)? != pre.rules_root
        || witness.rules.table_id != pre.table_id
        || witness.rules.max_players != pre.seat_capacity
        || witness.pre_lifecycle.table_id != pre.table_id
        || witness.pre_lifecycle.hand_id != pre.hand_id
        || witness.pre_lifecycle.call_seq != pre.call_seq
        || witness.pre_lifecycle.phase != pre.street
        || witness.pre_lifecycle.action_index != witness.pre_overlay.action_index
        || witness.pre_lifecycle.timeout_blocks != witness.rules.reveal_timeout_blocks
        || witness.pre_overlay.table_id != pre.table_id
        || witness.pre_overlay.hand_id != pre.hand_id
        || witness.pre_overlay.phase != 2
        || witness.pre_overlay.participant_mask != pre.dealt_mask
        || witness.pre_overlay.shuffle_mask != pre.dealt_mask
    {
        return Err("reveal-complete pre-state is not a canonical flop or turn reveal".into());
    }
    let capacity = usize::from(pre.seat_capacity);
    let mut stacks = 0u64;
    let mut pot = 0u64;
    let mut addons = 0u64;
    for (index, seat) in witness.seats.iter().enumerate() {
        let bit = 1u16 << index;
        let occupied = index < capacity && pre.occupied_mask & bit != 0;
        if seat.occupied != occupied
            || (pre.live_mask & bit != 0) != (seat.occupied && !seat.folded)
            || (pre.active_mask & bit != 0)
                != (seat.occupied && !seat.folded && !seat.all_in && seat.status == 2)
            || seat.bet != 0
            || (!occupied
                && (seat.address_commitment != NativeField::from_u64(0)
                    || seat.key_commitment != NativeField::from_u64(0)
                    || seat.stack != 0
                    || seat.total_bet != 0
                    || seat.pending_addon != 0
                    || seat.status != 0
                    || seat.folded
                    || seat.all_in))
        {
            return Err("reveal-complete seats differ from authenticated masks".into());
        }
        stacks = stacks.checked_add(seat.stack).ok_or("stack sum overflow")?;
        pot = pot
            .checked_add(seat.total_bet)
            .ok_or("contribution sum overflow")?;
        addons = addons
            .checked_add(seat.pending_addon)
            .ok_or("addon sum overflow")?;
    }
    if pot != pre.pot
        || stacks
            .checked_add(pot)
            .and_then(|value| value.checked_add(addons))
            != Some(pre.chip_pool)
    {
        return Err("reveal-complete chip conservation is invalid".into());
    }
    let pre_state_root = compose_state_root_native(
        hash_reveal_global_native(&pre)?,
        compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?,
        hash_bet_vector_native(pre.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let pre_overlay_root = witness.pre_overlay.digest(pre.seat_capacity)?;
    if witness.pre_overlay.economic_state_root != pre_state_root
        || witness.pre_lifecycle.overlay_root != pre_overlay_root
        || witness.pre_overlay.reveal_schedule_root
            != round_deal_schedule_root_native(
                pre.table_id,
                pre.hand_id,
                pre.dealt_mask,
                witness.pre_overlay.opening_root,
                witness.pre_overlay.deck_lineage_root,
            )?
        || witness.pre_overlay.opening_root
            != deck_opening_root_native(
                pre.table_id,
                pre.hand_id,
                pre.dealt_mask,
                witness.pre_overlay.deck_lineage_root,
                &witness.deck,
            )?
    {
        return Err("reveal-complete overlay is spliced from the deck or economic state".into());
    }
    let next_turn = next_set(pre.active_mask, pre.seat_capacity, pre.button)?;
    let mut post = pre;
    post.call_seq = post
        .call_seq
        .checked_add(1)
        .ok_or("reveal-complete sequence overflow")?;
    post.current_turn = next_turn;
    post.acted_mask = 0;
    post.matched_mask = post.active_mask;
    post.current_bet = 0;
    post.min_raise = witness.rules.big_blind;
    post.reveal_phase = 0;
    post.validate()?;
    let post_lifecycle = BettingLifecycle {
        table_id: post.table_id,
        hand_id: post.hand_id,
        call_seq: post.call_seq,
        street: post.street,
        current_turn: next_turn,
        deadline_subject: next_turn,
        timeout_blocks: witness.rules.betting_timeout_blocks,
        time_bank_root: time_bank_root_native(
            post.table_id,
            post.hand_id,
            post.call_seq,
            pre_overlay_root,
        )?,
    };
    post_lifecycle.validate(post.seat_capacity)?;
    let board = board_from_deck(&witness.deck, pre.dealt_mask, pre.community_cards_count);
    revealed_board_root_native(pre.street, &board)?;
    Ok(RevealCompleteTransition {
        post_global: post,
        post_lifecycle,
        board,
    })
}

pub fn complete_reveal_complete_witness(
    witness: &mut RevealCompleteWitness,
    manifest_digest: NativeField,
) -> Result<RevealCompleteTransition, String> {
    if manifest_digest == NativeField::from_u64(0) {
        return Err("reveal-complete manifest digest is zero".into());
    }
    let transition = derive_transition(witness)?;
    let pre = witness.pre_global;
    let pre_state = compose_state_root_native(
        hash_reveal_global_native(&pre)?,
        compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?,
        hash_bet_vector_native(pre.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let post_state = compose_state_root_native(
        hash_global_native(&transition.post_global)?,
        compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?,
        hash_bet_vector_native(pre.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let overlay_root = witness.pre_overlay.digest(pre.seat_capacity)?;
    witness.async_transition = AsyncTransition {
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        pre_call_seq: pre.call_seq,
        post_call_seq: transition.post_global.call_seq,
        pre_state_root: pre_state,
        post_state_root: post_state,
        pre_lifecycle_root: hash_reveal_lifecycle_native(&witness.pre_lifecycle)?,
        post_lifecycle_root: hash_lifecycle_native(
            &transition.post_lifecycle,
            transition.post_global.seat_capacity,
        )?,
        pre_overlay_root: overlay_root,
        post_overlay_root: overlay_root,
        timeout_blocks: witness.rules.betting_timeout_blocks,
        circuit_id: reveal_complete_circuit_id(),
        manifest_digest,
    };
    Ok(transition)
}

pub fn derive_reveal_complete_public_inputs(
    witness: &RevealCompleteWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<RevealCompletePublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0)
        || fee_config_hash == NativeField::from_u64(0)
        || witness.async_transition.manifest_digest != manifest_digest
    {
        return Err("reveal-complete deployment identity is not canonical".into());
    }
    let derived = derive_transition(witness)?;
    let transition = &witness.async_transition;
    let pre_state = compose_state_root_native(
        hash_reveal_global_native(&witness.pre_global)?,
        compute_full_seat_root_native(&witness.seats, witness.pre_global.seat_capacity)?,
        hash_bet_vector_native(witness.pre_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let post_state = compose_state_root_native(
        hash_global_native(&derived.post_global)?,
        compute_full_seat_root_native(&witness.seats, witness.pre_global.seat_capacity)?,
        hash_bet_vector_native(witness.pre_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let pre_lifecycle = hash_reveal_lifecycle_native(&witness.pre_lifecycle)?;
    let post_lifecycle =
        hash_lifecycle_native(&derived.post_lifecycle, derived.post_global.seat_capacity)?;
    let overlay_root = witness
        .pre_overlay
        .digest(witness.pre_global.seat_capacity)?;
    transition.validate()?;
    if transition.circuit_id != reveal_complete_circuit_id()
        || transition.table_id != witness.pre_global.table_id
        || transition.hand_id != witness.pre_global.hand_id
        || transition.pre_call_seq != witness.pre_global.call_seq
        || transition.post_call_seq != derived.post_global.call_seq
        || transition.pre_state_root != pre_state
        || transition.post_state_root != post_state
        || transition.pre_lifecycle_root != pre_lifecycle
        || transition.post_lifecycle_root != post_lifecycle
        || transition.pre_overlay_root != overlay_root
        || transition.post_overlay_root != overlay_root
        || transition.timeout_blocks != witness.rules.betting_timeout_blocks
    {
        return Err("reveal-complete async transition differs from openings".into());
    }
    let mut public = RevealCompletePublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: transition.circuit_id,
        manifest_digest,
        table_id: transition.table_id,
        hand_id: transition.hand_id,
        pre_call_seq: transition.pre_call_seq,
        post_call_seq: transition.post_call_seq,
        pre_state_root: pre_state,
        post_state_root: post_state,
        pre_lifecycle_root: pre_lifecycle,
        post_lifecycle_root: post_lifecycle,
        rules_root: witness.pre_global.rules_root,
        fee_config_hash,
        street: witness.pre_global.street,
        next_turn: derived.post_global.current_turn,
        participant_mask: witness.pre_global.dealt_mask,
        board_root: revealed_board_root_native(witness.pre_global.street, &derived.board)?,
        overlay_action: witness.pre_overlay.action_index,
        opening_root: witness.pre_overlay.opening_root,
        pre_overlay_root: overlay_root,
        post_overlay_root: overlay_root,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
        reveal_timeout_blocks: witness.rules.reveal_timeout_blocks,
    };
    let mut fields = vec![ConsoleField::new_domain_separator(
        REVEAL_COMPLETE_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..23].iter().copied());
    fields.push(public.to_console_fields()[24]);
    public.nullifier = MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())?;
    Ok(public)
}

pub fn validate_reveal_complete_native(
    public: &RevealCompletePublicInputs,
    witness: &RevealCompleteWitness,
) -> Result<(), String> {
    let expected = derive_reveal_complete_public_inputs(
        witness,
        public.manifest_digest,
        public.fee_config_hash,
    )?;
    if &expected != public || public.nullifier == NativeField::from_u64(0) {
        return Err("reveal-complete public statement differs from openings".into());
    }
    Ok(())
}

fn mask_count(mask: &U16<E>) -> U8<E> {
    mask.to_bits_le()
        .iter()
        .take(MAX_SEATS)
        .fold(U8::zero(), |sum, bit| {
            sum.add_checked(&U8::ternary(bit, &U8::one(), &U8::zero()))
        })
}

fn successor(current: &U8<E>, capacity: &U8<E>) -> U8<E> {
    let plus_one = current + u8_constant(1);
    U8::ternary(&plus_one.is_equal(capacity), &U8::zero(), &plus_one)
}

fn successor_in_mask(mask: &U16<E>, capacity: &U8<E>, after: &U8<E>) -> U8<E> {
    let mut cursor = after.clone();
    let mut result = U8::<E>::zero();
    let mut found = Boolean::constant(false);
    for _ in 0..MAX_SEATS {
        cursor = successor(&cursor, capacity);
        let selected = select_mask_bit(mask, &cursor);
        let first = &found.clone().not() & &selected;
        result = U8::ternary(&first, &cursor, &result);
        found |= selected;
    }
    assert_true(&found);
    result
}

fn select_deck(deck: &[U8<E>; DECK_SIZE], index: &U8<E>) -> U8<E> {
    deck.iter()
        .enumerate()
        .fold(U8::zero(), |selected, (position, card)| {
            U8::ternary(
                &index.is_equal(&u8_constant(position as u8)),
                card,
                &selected,
            )
        })
}

fn emit_constraints(public: &[CircuitField], witness: &RevealCompleteWitness) {
    debug_assert_eq!(public.len(), REVEAL_COMPLETE_PUBLIC_INPUT_COUNT);
    assert_eq(public[0].clone(), constant(1));
    assert_eq(public[1].clone(), domain(REVEAL_COMPLETE_CIRCUIT_ID_DOMAIN));
    for index in [2, 3, 7, 8, 9, 10, 11, 12, 16, 18, 19, 20, 22, 23, 24] {
        assert_true(&public[index].is_not_equal(&CircuitField::zero()));
    }
    let pre = inject_global(&witness.pre_global);
    constrain_reveal_global(&pre);
    for (actual, expected) in [
        (pre.table_id.clone(), public[3].clone()),
        (pre.hand_id.to_field(), public[4].clone()),
        (pre.call_seq.to_field(), public[5].clone()),
        (pre.rules_root.clone(), public[11].clone()),
        (pre.street.to_field(), public[13].clone()),
        (pre.dealt_mask.to_field(), public[15].clone()),
        (pre.current_turn.to_field(), constant(u64::from(u8::MAX))),
        (pre.reveal_phase.to_field(), pre.street.to_field()),
        (pre.runout_count.to_field(), constant(1)),
        (pre.shared_prefix_len.to_field(), CircuitField::zero()),
        (
            pre.second_board_cards_count.to_field(),
            CircuitField::zero(),
        ),
        (
            pre.dealt_mask.to_field(),
            pre.deck_contributor_mask.to_field(),
        ),
    ] {
        assert_eq(actual, expected);
    }
    let flop = pre.street.is_equal(&u8_constant(3));
    let turn = pre.street.is_equal(&u8_constant(4));
    assert_true(&(&flop | &turn));
    assert_eq(
        pre.community_cards_count.to_field(),
        U8::ternary(&flop, &u8_constant(3), &u8_constant(4)).to_field(),
    );
    assert_true(&mask_count(&pre.active_mask).is_greater_than_or_equal(&u8_constant(2)));

    let rules = inject_rules(&witness.rules);
    constrain_rules(&rules);
    assert_eq(hash_rules(&rules), public[11].clone());
    assert_eq(rules.table_id.clone(), pre.table_id.clone());
    assert_eq(rules.max_players.to_field(), pre.seat_capacity.to_field());
    assert_eq(rules.betting_timeout_blocks.to_field(), public[21].clone());
    assert_eq(rules.reveal_timeout_blocks.to_field(), public[24].clone());

    let seats = inject_seats(&witness.seats);
    let occupied = pre.occupied_mask.to_bits_le();
    let live = pre.live_mask.to_bits_le();
    let active = pre.active_mask.to_bits_le();
    let mut stacks = U64::<E>::zero();
    let mut pot = U64::<E>::zero();
    let mut addons = U64::<E>::zero();
    for (index, seat) in seats.iter().enumerate() {
        assert_eq(
            CircuitField::from_boolean(&seat.occupied),
            CircuitField::from_boolean(&occupied[index]),
        );
        let expected_live = &seat.occupied & &seat.folded.clone().not();
        assert_eq(
            CircuitField::from_boolean(&expected_live),
            CircuitField::from_boolean(&live[index]),
        );
        let expected_active =
            &expected_live & &seat.all_in.clone().not() & &seat.status.is_equal(&u8_constant(2));
        assert_eq(
            CircuitField::from_boolean(&expected_active),
            CircuitField::from_boolean(&active[index]),
        );
        assert_eq(seat.bet.to_field(), CircuitField::zero());
        let empty = seat.occupied.clone().not();
        for value in [
            seat.address_commitment.clone(),
            seat.key_commitment.clone(),
            seat.stack.to_field(),
            seat.total_bet.to_field(),
            seat.pending_addon.to_field(),
            seat.status.to_field(),
            CircuitField::from_boolean(&seat.folded),
            CircuitField::from_boolean(&seat.all_in),
        ] {
            assert_equal_when(&empty, value, CircuitField::zero());
        }
        stacks = stacks.add_checked(&seat.stack);
        pot = pot.add_checked(&seat.total_bet);
        addons = addons.add_checked(&seat.pending_addon);
    }
    assert_eq(pot.to_field(), pre.pot.to_field());
    assert_eq(
        stacks.add_checked(&pot).add_checked(&addons).to_field(),
        pre.chip_pool.to_field(),
    );
    let zero_bets = (0..MAX_SEATS).map(|_| U64::<E>::zero()).collect::<Vec<_>>();
    let pre_state = compose_state_root(
        hash_global(&pre),
        compute_full_seat_root(&seats, &pre.seat_capacity),
        hash_bet_vector(&pre.seat_capacity, &zero_bets),
    );
    assert_eq(pre_state.clone(), public[7].clone());

    let pre_lifecycle = inject_reveal_lifecycle(&witness.pre_lifecycle);
    for (actual, expected) in [
        (pre_lifecycle.table_id.clone(), pre.table_id.clone()),
        (pre_lifecycle.hand_id.to_field(), pre.hand_id.to_field()),
        (pre_lifecycle.call_seq.to_field(), pre.call_seq.to_field()),
        (pre_lifecycle.phase.to_field(), pre.street.to_field()),
        (pre_lifecycle.timeout_blocks.to_field(), public[24].clone()),
    ] {
        assert_eq(actual, expected);
    }
    assert_eq(hash_reveal_lifecycle(&pre_lifecycle), public[9].clone());

    let opening = CircuitField::new(Mode::Private, witness.pre_overlay.opening_root);
    let economic = CircuitField::new(Mode::Private, witness.pre_overlay.economic_state_root);
    let overlay_table = CircuitField::new(Mode::Private, witness.pre_overlay.table_id);
    let overlay_hand = U32::<E>::new(Mode::Private, ConsoleU32::new(witness.pre_overlay.hand_id));
    let action = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.action_index),
    );
    let phase = U8::<E>::new(Mode::Private, ConsoleU8::new(witness.pre_overlay.phase));
    let participants = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.participant_mask),
    );
    let shuffle = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.shuffle_mask),
    );
    let lineage = CircuitField::new(Mode::Private, witness.pre_overlay.deck_lineage_root);
    let schedule = CircuitField::new(Mode::Private, witness.pre_overlay.reveal_schedule_root);
    for (actual, expected) in [
        (opening.clone(), public[18].clone()),
        (economic.clone(), pre_state.clone()),
        (overlay_table.clone(), pre.table_id.clone()),
        (overlay_hand.to_field(), pre.hand_id.to_field()),
        (action.to_field(), public[17].clone()),
        (phase.to_field(), constant(2)),
        (participants.to_field(), pre.dealt_mask.to_field()),
        (shuffle.to_field(), pre.dealt_mask.to_field()),
    ] {
        assert_eq(actual, expected);
    }
    assert_eq(
        schedule.clone(),
        E::hash_psd8(&[
            domain(ROUND_DEAL_SCHEDULE_DOMAIN),
            pre.table_id.clone(),
            pre.hand_id.to_field(),
            pre.dealt_mask.to_field(),
            opening.clone(),
            lineage.clone(),
        ]),
    );
    let overlay = E::hash_psd8(&[
        domain(ROUND_OVERLAY_STATE_DOMAIN),
        opening.clone(),
        economic,
        overlay_table,
        overlay_hand.to_field(),
        action.to_field(),
        phase.to_field(),
        participants.to_field(),
        shuffle.to_field(),
        lineage.clone(),
        schedule,
    ]);
    assert_eq(overlay.clone(), public[19].clone());
    assert_eq(overlay.clone(), public[20].clone());
    assert_eq(pre_lifecycle.action_index.to_field(), action.to_field());
    assert_eq(pre_lifecycle.overlay_root.clone(), overlay.clone());

    let deck = inject_and_constrain_deck(&witness.deck);
    constrain_deck_opening_root(
        opening,
        pre.table_id.clone(),
        pre.hand_id.to_field(),
        pre.dealt_mask.to_field(),
        lineage,
        &deck,
    );
    let board_start = mask_count(&pre.dealt_mask).mul_checked(&u8_constant(2));
    let board: [U8<E>; 5] = std::array::from_fn(|index| {
        let visible = u8_constant(index as u8).is_less_than(&pre.community_cards_count);
        U8::ternary(
            &visible,
            &select_deck(&deck, &board_start.add_checked(&u8_constant(index as u8))),
            &u8_constant(NO_CARD),
        )
    });
    let mut board_fields = vec![domain(REVEALED_BOARD_DOMAIN), pre.street.to_field()];
    board_fields.extend(board.iter().map(U8::to_field));
    assert_eq(E::hash_psd8(&board_fields), public[16].clone());

    let next_turn = successor_in_mask(&pre.active_mask, &pre.seat_capacity, &pre.button);
    assert_eq(next_turn.to_field(), public[14].clone());
    let post = CircuitBettingGlobal {
        table_id: pre.table_id.clone(),
        rules_root: pre.rules_root.clone(),
        hand_id: pre.hand_id.clone(),
        call_seq: pre.call_seq.add_checked(&U32::one()),
        street: pre.street.clone(),
        current_turn: next_turn.clone(),
        seat_capacity: pre.seat_capacity.clone(),
        button: pre.button.clone(),
        acted_mask: U16::zero(),
        occupied_mask: pre.occupied_mask.clone(),
        live_mask: pre.live_mask.clone(),
        active_mask: pre.active_mask.clone(),
        matched_mask: pre.active_mask.clone(),
        dealt_mask: pre.dealt_mask.clone(),
        deck_contributor_mask: pre.deck_contributor_mask.clone(),
        current_bet: U64::zero(),
        min_raise: rules.big_blind.clone(),
        pot: pre.pot.clone(),
        chip_pool: pre.chip_pool.clone(),
        reveal_phase: U8::zero(),
        community_cards_count: pre.community_cards_count.clone(),
        cards_dealt: pre.cards_dealt.clone(),
        runout_count: pre.runout_count.clone(),
        shared_prefix_len: pre.shared_prefix_len.clone(),
        second_board_cards_count: pre.second_board_cards_count.clone(),
        other_global_root: pre.other_global_root.clone(),
    };
    constrain_global(&post);
    assert_eq(post.call_seq.to_field(), public[6].clone());
    let post_state = compose_state_root(
        hash_global(&post),
        compute_full_seat_root(&seats, &post.seat_capacity),
        hash_bet_vector(&post.seat_capacity, &zero_bets),
    );
    assert_eq(post_state.clone(), public[8].clone());
    let time_bank_root = E::hash_psd4(&[
        domain(REVEAL_COMPLETE_TIME_BANK_DOMAIN),
        post.table_id.clone(),
        post.hand_id.to_field(),
        post.call_seq.to_field(),
        overlay.clone(),
    ]);
    let post_lifecycle = CircuitLifecycle {
        table_id: post.table_id.clone(),
        hand_id: post.hand_id.clone(),
        call_seq: post.call_seq.clone(),
        street: post.street.clone(),
        current_turn: next_turn.clone(),
        deadline_subject: next_turn,
        timeout_blocks: rules.betting_timeout_blocks.clone(),
        time_bank_root,
    };
    assert_eq(hash_lifecycle(&post_lifecycle), public[10].clone());

    let transition = inject_async_transition(&witness.async_transition);
    for (actual, expected) in [
        (transition.table_id.clone(), public[3].clone()),
        (transition.hand_id.to_field(), public[4].clone()),
        (transition.pre_call_seq.to_field(), public[5].clone()),
        (transition.post_call_seq.to_field(), public[6].clone()),
        (transition.pre_state_root.clone(), pre_state),
        (transition.post_state_root.clone(), post_state),
        (transition.pre_lifecycle_root.clone(), public[9].clone()),
        (transition.post_lifecycle_root.clone(), public[10].clone()),
        (transition.pre_overlay_root.clone(), overlay.clone()),
        (transition.post_overlay_root.clone(), overlay),
        (transition.timeout_blocks.to_field(), public[21].clone()),
        (transition.circuit_id.clone(), public[1].clone()),
        (transition.manifest_digest.clone(), public[2].clone()),
    ] {
        assert_eq(actual, expected);
    }
    assert_eq(
        hash_async_transition_circuit(&transition),
        public[22].clone(),
    );
    let mut nullifier = vec![domain(REVEAL_COMPLETE_NULLIFIER_DOMAIN)];
    nullifier.extend(public[1..23].iter().cloned());
    nullifier.push(public[24].clone());
    assert_eq(E::hash_psd8(&nullifier), public[23].clone());
}

pub fn evaluate_reveal_complete_assignment(
    inputs: &RevealCompletePublicInputs,
    witness: &RevealCompleteWitness,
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

    fn fixture() -> (RevealCompletePublicInputs, RevealCompleteWitness) {
        let table = NativeField::from_u64(7_000);
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(7_001),
        };
        let mut seats = [empty_seat(); MAX_SEATS];
        for (index, (stack, total)) in [(200, 100), (250, 50), (200, 100)].into_iter().enumerate() {
            seats[index] = SeatOpening {
                address_commitment: NativeField::from_u64(7_100 + index as u64),
                key_commitment: NativeField::from_u64(7_200 + index as u64),
                stack,
                bet: 0,
                total_bet: total,
                pending_addon: 0,
                status: 2,
                folded: false,
                all_in: false,
                occupied: true,
            };
        }
        let global = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 11,
            call_seq: 6,
            street: 3,
            current_turn: u8::MAX,
            seat_capacity: 3,
            button: 1,
            acted_mask: 0b111,
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask: 0b111,
            matched_mask: 0b111,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 0,
            min_raise: 0,
            pot: 250,
            chip_pool: 900,
            reveal_phase: 3,
            community_cards_count: 3,
            cards_dealt: 9,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(7_002),
        };
        let state = compose_state_root_native(
            hash_reveal_global_native(&global).unwrap(),
            compute_full_seat_root_native(&seats, 3).unwrap(),
            hash_bet_vector_native(3, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        let deck = std::array::from_fn(|index| index as u8);
        let lineage = NativeField::from_u64(7_003);
        let opening = deck_opening_root_native(table, 11, 0b111, lineage, &deck).unwrap();
        let schedule = round_deal_schedule_root_native(table, 11, 0b111, opening, lineage).unwrap();
        let overlay = RoundOverlayState {
            opening_root: opening,
            economic_state_root: state,
            table_id: table,
            hand_id: 11,
            action_index: 4,
            phase: 2,
            participant_mask: 0b111,
            shuffle_mask: 0b111,
            deck_lineage_root: lineage,
            reveal_schedule_root: schedule,
        };
        let mut witness = RevealCompleteWitness {
            pre_global: global,
            seats,
            pre_lifecycle: RevealLifecycle {
                table_id: table,
                hand_id: 11,
                call_seq: 6,
                phase: 3,
                action_index: 4,
                timeout_blocks: 20,
                overlay_root: overlay.digest(3).unwrap(),
            },
            rules,
            pre_overlay: overlay,
            deck,
            async_transition: AsyncTransition {
                table_id: table,
                hand_id: 11,
                pre_call_seq: 6,
                post_call_seq: 7,
                pre_state_root: state,
                post_state_root: state,
                pre_lifecycle_root: NativeField::from_u64(1),
                post_lifecycle_root: NativeField::from_u64(1),
                pre_overlay_root: NativeField::from_u64(1),
                post_overlay_root: NativeField::from_u64(1),
                timeout_blocks: 10,
                circuit_id: reveal_complete_circuit_id(),
                manifest_digest: NativeField::from_u64(7_004),
            },
        };
        let transition =
            complete_reveal_complete_witness(&mut witness, NativeField::from_u64(7_004)).unwrap();
        assert_eq!(transition.post_global.current_turn, 2);
        let public = derive_reveal_complete_public_inputs(
            &witness,
            NativeField::from_u64(7_004),
            NativeField::from_u64(7_005),
        )
        .unwrap();
        (public, witness)
    }

    #[test]
    fn reveal_complete_opens_the_committed_deck_and_resumes_betting() {
        let (public, witness) = fixture();
        validate_reveal_complete_native(&public, &witness).unwrap();
        assert_eq!(public.street, 3);
        assert_eq!(public.next_turn, 2);
        assert_eq!(public.pre_overlay_root, public.post_overlay_root);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_reveal_complete_assignment(&public, &witness).0);
    }

    #[test]
    fn reveal_complete_rejects_deck_and_turn_splices() {
        let (public, witness) = fixture();
        let mut changed = witness.clone();
        changed.deck.swap(6, 7);
        assert!(validate_reveal_complete_native(&public, &changed).is_err());
        #[cfg(feature = "r1cs-tests")]
        assert!(!evaluate_reveal_complete_assignment(&public, &changed).0);
    }
}
