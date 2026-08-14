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
        BettingGlobal, BettingRules, CircuitField, E, MAX_SEATS, RevealLifecycle, SeatOpening,
        assert_eq, assert_equal_when, assert_true, compose_state_root, compose_state_root_native,
        compute_full_seat_root, compute_full_seat_root_native, constant, constrain_reveal_global,
        constrain_rules, domain, hash_bet_vector, hash_bet_vector_native, hash_global,
        hash_reveal_global_native, hash_reveal_lifecycle, hash_reveal_lifecycle_native, hash_rules,
        hash_rules_native, inject_global, inject_reveal_lifecycle, inject_rules, inject_seats,
        u8_constant,
    },
    round_advance::{
        ROUND_DEAL_SCHEDULE_DOMAIN, ROUND_OVERLAY_STATE_DOMAIN, RoundOverlayState,
        round_deal_schedule_root_native,
    },
    showdown::{
        NO_CARD, SHOWDOWN_READY_CARDS_DOMAIN, SHOWDOWN_READY_OVERLAY_DOMAIN, ShowdownReadyOpening,
    },
    transition::{
        AsyncTransition, NativeField, hash_async_transition_circuit, inject_async_transition,
    },
};

pub const PROTOCOL_VERSION: u8 = 1;
pub const SHOWDOWN_READY_PUBLIC_INPUT_COUNT: usize = 25;
pub const SHOWDOWN_READY_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.showdown-ready.incremental.async.v3";
pub const SHOWDOWN_READY_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.showdown-ready.incremental.async.v3";
pub const SHOWDOWN_READY_RIT_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.showdown-ready.run-it-twice.incremental.async.v3";
pub const SHOWDOWN_READY_RIT_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.showdown-ready.run-it-twice.incremental.async.v3";

pub type ShowdownReadyRitWitness = ShowdownReadyWitness;
pub type ShowdownReadyRitPublicInputs = ShowdownReadyPublicInputs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowdownReadyTransition {
    pub post_global: BettingGlobal,
    pub post_lifecycle: RevealLifecycle,
    pub ready: ShowdownReadyOpening,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowdownReadyWitness {
    pub pre_global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub pre_lifecycle: RevealLifecycle,
    pub post_lifecycle: RevealLifecycle,
    pub rules: BettingRules,
    pub pre_overlay: RoundOverlayState,
    pub deck: [u8; DECK_SIZE],
    pub async_transition: AsyncTransition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowdownReadyPublicInputs {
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
    pub participant_mask: u16,
    pub pre_overlay_action: u16,
    pub post_overlay_action: u16,
    pub opening_root: NativeField,
    pub deck_lineage_root: NativeField,
    pub reveal_schedule_root: NativeField,
    pub cards_root: NativeField,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl ShowdownReadyPublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; SHOWDOWN_READY_PUBLIC_INPUT_COUNT] {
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
            NativeField::from_u16(self.participant_mask),
            NativeField::from_u16(self.pre_overlay_action),
            NativeField::from_u16(self.post_overlay_action),
            self.opening_root,
            self.deck_lineage_root,
            self.reveal_schedule_root,
            self.cards_root,
            self.pre_overlay_root,
            self.post_overlay_root,
            NativeField::from_u32(self.timeout_blocks),
            self.transition_commitment,
            self.nullifier,
        ]
    }
}

struct DerivedReady {
    ready: ShowdownReadyOpening,
    pre_state_root: NativeField,
    post_state_root: NativeField,
    pre_lifecycle_root: NativeField,
    post_lifecycle_root: NativeField,
    pre_overlay_root: NativeField,
    post_overlay_root: NativeField,
}

pub fn showdown_ready_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(SHOWDOWN_READY_CIRCUIT_ID_DOMAIN)
}

pub fn showdown_ready_rit_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(SHOWDOWN_READY_RIT_CIRCUIT_ID_DOMAIN)
}

fn derive_cards(
    deck: &[u8; DECK_SIZE],
    participant_mask: u16,
    shared_prefix_len: Option<u8>,
) -> ([[u8; 2]; MAX_SEATS], [u8; 5], [u8; 5]) {
    let count = participant_mask.count_ones() as usize;
    let mut holes = [[NO_CARD; 2]; MAX_SEATS];
    let mut ordinal = 0usize;
    for (seat, pair) in holes.iter_mut().enumerate() {
        if participant_mask & (1u16 << seat) != 0 {
            *pair = [deck[ordinal], deck[count + ordinal]];
            ordinal += 1;
        }
    }
    let cursor = count * 2;
    let board = std::array::from_fn(|index| deck[cursor + index]);
    let mut second_board = [NO_CARD; 5];
    if let Some(shared) = shared_prefix_len {
        let shared = usize::from(shared);
        second_board[..shared].copy_from_slice(&board[..shared]);
        second_board[shared..].copy_from_slice(&deck[cursor + 5..cursor + 10 - shared]);
    }
    (holes, board, second_board)
}

fn derive_ready(witness: &ShowdownReadyWitness, rit: bool) -> Result<DerivedReady, String> {
    let pre = witness.pre_global;
    hash_reveal_global_native(&pre)?;
    witness.rules.validate()?;
    witness.pre_lifecycle.validate()?;
    witness.pre_overlay.validate(pre.seat_capacity)?;
    let canonical_runout = if rit {
        pre.runout_count == 2
            && pre.shared_prefix_len < 5
            && pre.second_board_cards_count == 5
            && pre.cards_dealt == pre.dealt_mask.count_ones() as u8 * 2 + 10 - pre.shared_prefix_len
            && witness.rules.rit_mode == 1
    } else {
        pre.runout_count == 1
            && pre.shared_prefix_len == 0
            && pre.second_board_cards_count == 0
            && pre.cards_dealt == pre.dealt_mask.count_ones() as u8 * 2 + 5
    };
    if pre.street != 5
        || pre.reveal_phase != 5
        || pre.current_turn != u8::MAX
        || pre.community_cards_count != 5
        || !canonical_runout
        || pre.live_mask.count_ones() < 2
        || pre.dealt_mask != pre.deck_contributor_mask
        || hash_rules_native(&witness.rules)? != pre.rules_root
        || witness.rules.table_id != pre.table_id
        || witness.rules.max_players != pre.seat_capacity
        || witness.pre_lifecycle.table_id != pre.table_id
        || witness.pre_lifecycle.hand_id != pre.hand_id
        || witness.pre_lifecycle.call_seq != pre.call_seq
        || witness.pre_lifecycle.phase != 5
        || witness.pre_lifecycle.timeout_blocks != witness.rules.reveal_timeout_blocks
        || witness.pre_overlay.table_id != pre.table_id
        || witness.pre_overlay.hand_id != pre.hand_id
        || witness.pre_overlay.phase != 2
        || witness.pre_overlay.participant_mask != pre.dealt_mask
        || witness.pre_overlay.shuffle_mask != pre.dealt_mask
    {
        return Err("showdown-ready pre-state is not a canonical river reveal".into());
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
            return Err("showdown-ready seats differ from authenticated masks".into());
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
        || stacks.checked_add(pot).and_then(|x| x.checked_add(addons)) != Some(pre.chip_pool)
    {
        return Err("showdown-ready chip conservation is invalid".into());
    }
    let pre_state_root = compose_state_root_native(
        hash_reveal_global_native(&pre)?,
        compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?,
        hash_bet_vector_native(pre.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let post_global = BettingGlobal {
        call_seq: pre.call_seq.checked_add(1).ok_or("sequence overflow")?,
        ..pre
    };
    let post_state_root = compose_state_root_native(
        hash_reveal_global_native(&post_global)?,
        compute_full_seat_root_native(&witness.seats, post_global.seat_capacity)?,
        hash_bet_vector_native(post_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    if witness.pre_overlay.reveal_schedule_root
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
        return Err("showdown-ready overlay is spliced from the deck schedule".into());
    }
    let pre_overlay_root = witness.pre_overlay.digest(pre.seat_capacity)?;
    if witness.pre_lifecycle.action_index != witness.pre_overlay.action_index
        || witness.pre_lifecycle.overlay_root != pre_overlay_root
    {
        return Err("showdown-ready lifecycle is spliced from overlay".into());
    }
    let action_index = witness
        .pre_overlay
        .action_index
        .checked_add(1)
        .ok_or("showdown-ready action overflow")?;
    let (hole_cards, board, second_board) = derive_cards(
        &witness.deck,
        pre.dealt_mask,
        rit.then_some(pre.shared_prefix_len),
    );
    let ready = ShowdownReadyOpening {
        opening_root: witness.pre_overlay.opening_root,
        economic_state_root: post_state_root,
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        action_index,
        participant_mask: pre.dealt_mask,
        deck_lineage_root: witness.pre_overlay.deck_lineage_root,
        reveal_schedule_root: witness.pre_overlay.reveal_schedule_root,
        board,
        second_board,
        shared_prefix_len: if rit { pre.shared_prefix_len } else { 0 },
        hole_cards,
    };
    let post_overlay_root = if rit {
        ready.rit_digest(pre.seat_capacity)?
    } else {
        ready.digest(pre.seat_capacity)?
    };
    let expected_post_lifecycle = RevealLifecycle {
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        call_seq: post_global.call_seq,
        phase: 5,
        action_index,
        timeout_blocks: witness.rules.reveal_timeout_blocks,
        overlay_root: post_overlay_root,
    };
    if witness.post_lifecycle != expected_post_lifecycle {
        return Err("showdown-ready post lifecycle differs from READY opening".into());
    }
    let pre_lifecycle_root = hash_reveal_lifecycle_native(&witness.pre_lifecycle)?;
    let post_lifecycle_root = hash_reveal_lifecycle_native(&witness.post_lifecycle)?;
    let transition = &witness.async_transition;
    transition.validate()?;
    let circuit_id = if rit {
        showdown_ready_rit_circuit_id()
    } else {
        showdown_ready_circuit_id()
    };
    if transition.circuit_id != circuit_id
        || transition.table_id != pre.table_id
        || transition.hand_id != pre.hand_id
        || transition.pre_call_seq != pre.call_seq
        || transition.post_call_seq != expected_post_lifecycle.call_seq
        || transition.pre_state_root != pre_state_root
        || transition.post_state_root != post_state_root
        || transition.pre_lifecycle_root != pre_lifecycle_root
        || transition.post_lifecycle_root != post_lifecycle_root
        || transition.pre_overlay_root != pre_overlay_root
        || transition.post_overlay_root != post_overlay_root
        || transition.timeout_blocks != witness.rules.reveal_timeout_blocks
    {
        return Err("showdown-ready async transition differs from derived boundary".into());
    }
    Ok(DerivedReady {
        ready,
        pre_state_root,
        post_state_root,
        pre_lifecycle_root,
        post_lifecycle_root,
        pre_overlay_root,
        post_overlay_root,
    })
}

pub fn derive_showdown_ready_public_inputs(
    witness: &ShowdownReadyWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<ShowdownReadyPublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0)
        || fee_config_hash == NativeField::from_u64(0)
        || witness.async_transition.manifest_digest != manifest_digest
    {
        return Err("showdown-ready deployment identity is not canonical".into());
    }
    let derived = derive_ready(witness, false)?;
    let transition = &witness.async_transition;
    let mut public = ShowdownReadyPublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: showdown_ready_circuit_id(),
        manifest_digest,
        table_id: transition.table_id,
        hand_id: transition.hand_id,
        pre_call_seq: transition.pre_call_seq,
        post_call_seq: transition.post_call_seq,
        pre_state_root: derived.pre_state_root,
        post_state_root: derived.post_state_root,
        pre_lifecycle_root: derived.pre_lifecycle_root,
        post_lifecycle_root: derived.post_lifecycle_root,
        rules_root: witness.pre_global.rules_root,
        fee_config_hash,
        participant_mask: witness.pre_global.dealt_mask,
        pre_overlay_action: witness.pre_overlay.action_index,
        post_overlay_action: derived.ready.action_index,
        opening_root: derived.ready.opening_root,
        deck_lineage_root: derived.ready.deck_lineage_root,
        reveal_schedule_root: derived.ready.reveal_schedule_root,
        cards_root: derived.ready.cards_root(witness.pre_global.seat_capacity)?,
        pre_overlay_root: derived.pre_overlay_root,
        post_overlay_root: derived.post_overlay_root,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    let mut fields = vec![ConsoleField::new_domain_separator(
        SHOWDOWN_READY_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..24].iter().copied());
    public.nullifier = MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())?;
    Ok(public)
}

pub fn complete_showdown_ready_witness(
    witness: &mut ShowdownReadyWitness,
    manifest_digest: NativeField,
) -> Result<ShowdownReadyTransition, String> {
    let pre = witness.pre_global;
    let action = witness
        .pre_overlay
        .action_index
        .checked_add(1)
        .ok_or("showdown-ready action overflow")?;
    let (holes, board, second_board) = derive_cards(&witness.deck, pre.dealt_mask, None);
    let pre_state_root = compose_state_root_native(
        hash_reveal_global_native(&pre)?,
        compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?,
        hash_bet_vector_native(pre.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let post_global = BettingGlobal {
        call_seq: pre.call_seq.checked_add(1).ok_or("sequence overflow")?,
        ..pre
    };
    let post_state_root = compose_state_root_native(
        hash_reveal_global_native(&post_global)?,
        compute_full_seat_root_native(&witness.seats, post_global.seat_capacity)?,
        hash_bet_vector_native(post_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let ready = ShowdownReadyOpening {
        opening_root: witness.pre_overlay.opening_root,
        economic_state_root: post_state_root,
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        action_index: action,
        participant_mask: pre.dealt_mask,
        deck_lineage_root: witness.pre_overlay.deck_lineage_root,
        reveal_schedule_root: witness.pre_overlay.reveal_schedule_root,
        board,
        second_board,
        shared_prefix_len: 0,
        hole_cards: holes,
    };
    witness.post_lifecycle = RevealLifecycle {
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        call_seq: post_global.call_seq,
        phase: 5,
        action_index: action,
        timeout_blocks: witness.rules.reveal_timeout_blocks,
        overlay_root: ready.digest(pre.seat_capacity)?,
    };
    witness.async_transition = AsyncTransition {
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        pre_call_seq: pre.call_seq,
        post_call_seq: witness.post_lifecycle.call_seq,
        pre_state_root,
        post_state_root,
        pre_lifecycle_root: hash_reveal_lifecycle_native(&witness.pre_lifecycle)?,
        post_lifecycle_root: hash_reveal_lifecycle_native(&witness.post_lifecycle)?,
        pre_overlay_root: witness.pre_overlay.digest(pre.seat_capacity)?,
        post_overlay_root: witness.post_lifecycle.overlay_root,
        timeout_blocks: witness.rules.reveal_timeout_blocks,
        circuit_id: showdown_ready_circuit_id(),
        manifest_digest,
    };
    Ok(ShowdownReadyTransition {
        post_global,
        post_lifecycle: witness.post_lifecycle,
        ready,
    })
}

pub fn derive_showdown_ready_rit_public_inputs(
    witness: &ShowdownReadyRitWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<ShowdownReadyRitPublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0)
        || fee_config_hash == NativeField::from_u64(0)
        || witness.async_transition.manifest_digest != manifest_digest
    {
        return Err("RIT showdown-ready deployment identity is not canonical".into());
    }
    let derived = derive_ready(witness, true)?;
    let transition = &witness.async_transition;
    let mut public = ShowdownReadyPublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: showdown_ready_rit_circuit_id(),
        manifest_digest,
        table_id: transition.table_id,
        hand_id: transition.hand_id,
        pre_call_seq: transition.pre_call_seq,
        post_call_seq: transition.post_call_seq,
        pre_state_root: derived.pre_state_root,
        post_state_root: derived.post_state_root,
        pre_lifecycle_root: derived.pre_lifecycle_root,
        post_lifecycle_root: derived.post_lifecycle_root,
        rules_root: witness.pre_global.rules_root,
        fee_config_hash,
        participant_mask: witness.pre_global.dealt_mask,
        pre_overlay_action: witness.pre_overlay.action_index,
        post_overlay_action: derived.ready.action_index,
        opening_root: derived.ready.opening_root,
        deck_lineage_root: derived.ready.deck_lineage_root,
        reveal_schedule_root: derived.ready.reveal_schedule_root,
        cards_root: derived
            .ready
            .rit_cards_root(witness.pre_global.seat_capacity)?,
        pre_overlay_root: derived.pre_overlay_root,
        post_overlay_root: derived.post_overlay_root,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    let mut fields = vec![ConsoleField::new_domain_separator(
        SHOWDOWN_READY_RIT_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..24].iter().copied());
    public.nullifier = MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())?;
    Ok(public)
}

pub fn complete_showdown_ready_rit_witness(
    witness: &mut ShowdownReadyRitWitness,
    manifest_digest: NativeField,
) -> Result<ShowdownReadyTransition, String> {
    let pre = witness.pre_global;
    if pre.runout_count != 2 || pre.second_board_cards_count != 5 {
        return Err("RIT READY completion requires two complete boards".into());
    }
    let action = witness
        .pre_overlay
        .action_index
        .checked_add(1)
        .ok_or("showdown-ready action overflow")?;
    let (holes, board, second_board) =
        derive_cards(&witness.deck, pre.dealt_mask, Some(pre.shared_prefix_len));
    let pre_state_root = compose_state_root_native(
        hash_reveal_global_native(&pre)?,
        compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?,
        hash_bet_vector_native(pre.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let post_global = BettingGlobal {
        call_seq: pre.call_seq.checked_add(1).ok_or("sequence overflow")?,
        ..pre
    };
    let post_state_root = compose_state_root_native(
        hash_reveal_global_native(&post_global)?,
        compute_full_seat_root_native(&witness.seats, post_global.seat_capacity)?,
        hash_bet_vector_native(post_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let ready = ShowdownReadyOpening {
        opening_root: witness.pre_overlay.opening_root,
        economic_state_root: post_state_root,
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        action_index: action,
        participant_mask: pre.dealt_mask,
        deck_lineage_root: witness.pre_overlay.deck_lineage_root,
        reveal_schedule_root: witness.pre_overlay.reveal_schedule_root,
        board,
        second_board,
        shared_prefix_len: pre.shared_prefix_len,
        hole_cards: holes,
    };
    witness.post_lifecycle = RevealLifecycle {
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        call_seq: post_global.call_seq,
        phase: 5,
        action_index: action,
        timeout_blocks: witness.rules.reveal_timeout_blocks,
        overlay_root: ready.rit_digest(pre.seat_capacity)?,
    };
    witness.async_transition = AsyncTransition {
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        pre_call_seq: pre.call_seq,
        post_call_seq: witness.post_lifecycle.call_seq,
        pre_state_root,
        post_state_root,
        pre_lifecycle_root: hash_reveal_lifecycle_native(&witness.pre_lifecycle)?,
        post_lifecycle_root: hash_reveal_lifecycle_native(&witness.post_lifecycle)?,
        pre_overlay_root: witness.pre_overlay.digest(pre.seat_capacity)?,
        post_overlay_root: witness.post_lifecycle.overlay_root,
        timeout_blocks: witness.rules.reveal_timeout_blocks,
        circuit_id: showdown_ready_rit_circuit_id(),
        manifest_digest,
    };
    Ok(ShowdownReadyTransition {
        post_global,
        post_lifecycle: witness.post_lifecycle,
        ready,
    })
}

pub fn validate_showdown_ready_rit_native(
    public: &ShowdownReadyRitPublicInputs,
    witness: &ShowdownReadyRitWitness,
) -> Result<(), String> {
    let expected = derive_showdown_ready_rit_public_inputs(
        witness,
        public.manifest_digest,
        public.fee_config_hash,
    )?;
    if &expected != public || public.nullifier == NativeField::from_u64(0) {
        return Err("RIT showdown-ready public statement differs from openings".into());
    }
    Ok(())
}

pub fn validate_showdown_ready_native(
    public: &ShowdownReadyPublicInputs,
    witness: &ShowdownReadyWitness,
) -> Result<(), String> {
    let expected = derive_showdown_ready_public_inputs(
        witness,
        public.manifest_digest,
        public.fee_config_hash,
    )?;
    if &expected != public || public.nullifier == NativeField::from_u64(0) {
        return Err("showdown-ready public statement differs from openings".into());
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

fn schedule_root_circuit(
    table_id: CircuitField,
    hand_id: CircuitField,
    participant_mask: CircuitField,
    opening_root: CircuitField,
    lineage: CircuitField,
) -> CircuitField {
    E::hash_psd8(&[
        domain(ROUND_DEAL_SCHEDULE_DOMAIN),
        table_id,
        hand_id,
        participant_mask,
        opening_root,
        lineage,
    ])
}

fn emit_constraints(public: &[CircuitField], witness: &ShowdownReadyWitness, rit: bool) {
    assert_eq(public[0].clone(), constant(1));
    assert_eq(
        public[1].clone(),
        domain(if rit {
            SHOWDOWN_READY_RIT_CIRCUIT_ID_DOMAIN
        } else {
            SHOWDOWN_READY_CIRCUIT_ID_DOMAIN
        }),
    );
    for index in [2, 3, 7, 8, 9, 10, 11, 12, 16, 17, 18, 19, 20, 21, 23, 24] {
        assert_true(&public[index].is_not_equal(&CircuitField::zero()));
    }
    let pre = inject_global(&witness.pre_global);
    constrain_reveal_global(&pre);
    for (actual, expected) in [
        (pre.table_id.clone(), public[3].clone()),
        (pre.hand_id.to_field(), public[4].clone()),
        (pre.call_seq.to_field(), public[5].clone()),
        (pre.rules_root.clone(), public[11].clone()),
        (pre.dealt_mask.to_field(), public[13].clone()),
    ] {
        assert_eq(actual, expected);
    }
    for (actual, expected) in [
        (pre.street.to_field(), constant(5)),
        (pre.reveal_phase.to_field(), constant(5)),
        (pre.current_turn.to_field(), constant(u64::from(u8::MAX))),
        (pre.community_cards_count.to_field(), constant(5)),
        (
            pre.runout_count.to_field(),
            constant(if rit { 2 } else { 1 }),
        ),
        (
            pre.second_board_cards_count.to_field(),
            constant(if rit { 5 } else { 0 }),
        ),
        (
            pre.dealt_mask.to_field(),
            pre.deck_contributor_mask.to_field(),
        ),
    ] {
        assert_eq(actual, expected);
    }
    if rit {
        assert_true(&pre.shared_prefix_len.is_less_than(&u8_constant(5)));
    } else {
        assert_eq(pre.shared_prefix_len.to_field(), CircuitField::zero());
    }
    let participants = mask_count(&pre.dealt_mask);
    assert_true(&participants.is_greater_than_or_equal(&u8_constant(2)));
    assert_eq(
        pre.cards_dealt.to_field(),
        participants.mul_checked(&u8_constant(2)).to_field() + constant(if rit { 10 } else { 5 })
            - if rit {
                pre.shared_prefix_len.to_field()
            } else {
                CircuitField::zero()
            },
    );
    let rules = inject_rules(&witness.rules);
    constrain_rules(&rules);
    assert_eq(hash_rules(&rules), public[11].clone());
    assert_eq(rules.table_id.clone(), pre.table_id.clone());
    assert_eq(rules.max_players.to_field(), pre.seat_capacity.to_field());
    assert_eq(rules.reveal_timeout_blocks.to_field(), public[22].clone());
    if rit {
        assert_eq(rules.rit_mode.to_field(), constant(1));
    }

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
    let mut post = pre.clone();
    post.call_seq = pre.call_seq.add_checked(&U32::one());
    let post_state = compose_state_root(
        hash_global(&post),
        compute_full_seat_root(&seats, &post.seat_capacity),
        hash_bet_vector(&post.seat_capacity, &zero_bets),
    );
    assert_eq(post_state.clone(), public[8].clone());

    let pre_lifecycle = inject_reveal_lifecycle(&witness.pre_lifecycle);
    assert_eq(pre_lifecycle.table_id.clone(), pre.table_id.clone());
    assert_eq(pre_lifecycle.hand_id.to_field(), pre.hand_id.to_field());
    assert_eq(pre_lifecycle.call_seq.to_field(), pre.call_seq.to_field());
    assert_eq(pre_lifecycle.phase.to_field(), constant(5));
    assert_eq(pre_lifecycle.timeout_blocks.to_field(), public[22].clone());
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
    let overlay_participants = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.participant_mask),
    );
    let shuffle = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.shuffle_mask),
    );
    let lineage = CircuitField::new(Mode::Private, witness.pre_overlay.deck_lineage_root);
    let schedule = CircuitField::new(Mode::Private, witness.pre_overlay.reveal_schedule_root);
    assert_true(&economic.is_not_equal(&CircuitField::zero()));
    for (actual, expected) in [
        (opening.clone(), public[16].clone()),
        (overlay_table.clone(), pre.table_id.clone()),
        (overlay_hand.to_field(), pre.hand_id.to_field()),
        (phase.to_field(), constant(2)),
        (overlay_participants.to_field(), pre.dealt_mask.to_field()),
        (shuffle.to_field(), pre.dealt_mask.to_field()),
        (lineage.clone(), public[17].clone()),
        (schedule.clone(), public[18].clone()),
    ] {
        assert_eq(actual, expected);
    }
    assert_eq(
        schedule.clone(),
        schedule_root_circuit(
            pre.table_id.clone(),
            pre.hand_id.to_field(),
            pre.dealt_mask.to_field(),
            opening.clone(),
            lineage.clone(),
        ),
    );
    let pre_overlay = E::hash_psd8(&[
        domain(ROUND_OVERLAY_STATE_DOMAIN),
        opening.clone(),
        economic,
        overlay_table,
        overlay_hand.to_field(),
        action.to_field(),
        phase.to_field(),
        overlay_participants.to_field(),
        shuffle.to_field(),
        lineage.clone(),
        schedule.clone(),
    ]);
    assert_eq(action.to_field(), public[14].clone());
    assert_eq(pre_overlay.clone(), public[20].clone());
    assert_eq(pre_lifecycle.action_index.to_field(), action.to_field());
    assert_eq(pre_lifecycle.overlay_root.clone(), pre_overlay.clone());

    let deck = inject_and_constrain_deck(&witness.deck);
    constrain_deck_opening_root(
        opening.clone(),
        pre.table_id.clone(),
        pre.hand_id.to_field(),
        pre.dealt_mask.to_field(),
        lineage.clone(),
        &deck,
    );
    let participant_bits = pre.dealt_mask.to_bits_le();
    let mut holes = Vec::with_capacity(MAX_SEATS);
    let mut ordinal = U8::<E>::zero();
    for bit in participant_bits.iter().take(MAX_SEATS) {
        let first = select_deck(&deck, &ordinal);
        let second = select_deck(&deck, &participants.add_checked(&ordinal));
        holes.push([
            U8::ternary(bit, &first, &u8_constant(NO_CARD)),
            U8::ternary(bit, &second, &u8_constant(NO_CARD)),
        ]);
        ordinal = ordinal.add_checked(&U8::ternary(bit, &U8::one(), &U8::zero()));
    }
    let board_start = participants.mul_checked(&u8_constant(2));
    let board: [U8<E>; 5] = std::array::from_fn(|index| {
        select_deck(&deck, &board_start.add_checked(&u8_constant(index as u8)))
    });
    let second_board: [U8<E>; 5] = std::array::from_fn(|index| {
        let in_shared_prefix = u8_constant(index as u8).is_less_than(&pre.shared_prefix_len);
        let suffix_index = board_start
            .add_checked(&u8_constant(5))
            .add_checked(&u8_constant(index as u8))
            .sub_checked(&pre.shared_prefix_len);
        U8::ternary(
            &in_shared_prefix,
            &board[index],
            &select_deck(&deck, &suffix_index),
        )
    });
    let mut card_fields = vec![domain(if rit {
        crate::showdown::SHOWDOWN_READY_RIT_CARDS_DOMAIN
    } else {
        SHOWDOWN_READY_CARDS_DOMAIN
    })];
    if rit {
        card_fields.push(pre.shared_prefix_len.to_field());
    }
    card_fields.extend(board.iter().map(U8::to_field));
    if rit {
        card_fields.extend(second_board.iter().map(U8::to_field));
    }
    for pair in &holes {
        card_fields.extend(pair.iter().map(U8::to_field));
    }
    let cards_root = E::hash_psd8(&card_fields);
    assert_eq(cards_root.clone(), public[19].clone());
    let post_action = action.add_checked(&U16::one());
    let mut post_overlay_fields = vec![
        domain(if rit {
            crate::showdown::SHOWDOWN_READY_RIT_OVERLAY_DOMAIN
        } else {
            SHOWDOWN_READY_OVERLAY_DOMAIN
        }),
        opening,
        post_state.clone(),
        pre.table_id.clone(),
        pre.hand_id.to_field(),
        post_action.to_field(),
        pre.dealt_mask.to_field(),
        lineage,
        schedule,
    ];
    if rit {
        post_overlay_fields.push(pre.shared_prefix_len.to_field());
    }
    post_overlay_fields.push(cards_root);
    let post_overlay = E::hash_psd8(&post_overlay_fields);
    assert_eq(post_action.to_field(), public[15].clone());
    assert_eq(post_overlay.clone(), public[21].clone());
    let post_lifecycle = inject_reveal_lifecycle(&witness.post_lifecycle);
    assert_eq(post_lifecycle.table_id.clone(), pre.table_id.clone());
    assert_eq(post_lifecycle.hand_id.to_field(), pre.hand_id.to_field());
    assert_eq(
        post_lifecycle.call_seq.to_field(),
        pre.call_seq.add_checked(&U32::one()).to_field(),
    );
    assert_eq(post_lifecycle.phase.to_field(), constant(5));
    assert_eq(
        post_lifecycle.action_index.to_field(),
        post_action.to_field(),
    );
    assert_eq(post_lifecycle.timeout_blocks.to_field(), public[22].clone());
    assert_eq(post_lifecycle.overlay_root.clone(), post_overlay.clone());
    assert_eq(hash_reveal_lifecycle(&post_lifecycle), public[10].clone());
    assert_eq(post_lifecycle.call_seq.to_field(), public[6].clone());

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
        (transition.pre_overlay_root.clone(), pre_overlay),
        (transition.post_overlay_root.clone(), post_overlay),
        (transition.timeout_blocks.to_field(), public[22].clone()),
        (transition.circuit_id.clone(), public[1].clone()),
        (transition.manifest_digest.clone(), public[2].clone()),
    ] {
        assert_eq(actual, expected);
    }
    assert_eq(
        hash_async_transition_circuit(&transition),
        public[23].clone(),
    );
    let mut nullifier = vec![domain(if rit {
        SHOWDOWN_READY_RIT_NULLIFIER_DOMAIN
    } else {
        SHOWDOWN_READY_NULLIFIER_DOMAIN
    })];
    nullifier.extend(public[1..24].iter().cloned());
    assert_eq(E::hash_psd8(&nullifier), public[24].clone());
}

pub fn evaluate_showdown_ready_assignment(
    inputs: &ShowdownReadyPublicInputs,
    witness: &ShowdownReadyWitness,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    E::initialize_global_constants();
    let public = inputs
        .to_console_fields()
        .into_iter()
        .map(|value| CircuitField::new(Mode::Public, value))
        .collect::<Vec<_>>();
    emit_constraints(&public, witness, false);
    let satisfied = E::is_satisfied();
    let assignment = E::eject_assignment_and_reset();
    (satisfied, assignment)
}

pub fn evaluate_showdown_ready_rit_assignment(
    inputs: &ShowdownReadyRitPublicInputs,
    witness: &ShowdownReadyRitWitness,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    E::initialize_global_constants();
    let public = inputs
        .to_console_fields()
        .into_iter()
        .map(|value| CircuitField::new(Mode::Public, value))
        .collect::<Vec<_>>();
    emit_constraints(&public, witness, true);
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

    fn fixture() -> (ShowdownReadyPublicInputs, ShowdownReadyWitness) {
        let table = NativeField::from_u64(4_000);
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(4_001),
        };
        let mut seats = [empty_seat(); MAX_SEATS];
        for (index, (stack, total)) in [(200, 100), (250, 50), (200, 100)].into_iter().enumerate() {
            seats[index] = SeatOpening {
                address_commitment: NativeField::from_u64(4_100 + index as u64),
                key_commitment: NativeField::from_u64(4_200 + index as u64),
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
        let pre = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 10,
            call_seq: 30,
            street: 5,
            current_turn: u8::MAX,
            seat_capacity: 3,
            button: 0,
            acted_mask: 0b111,
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask: 0b111,
            matched_mask: 0,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 0,
            min_raise: 0,
            pot: 250,
            chip_pool: 900,
            reveal_phase: 5,
            community_cards_count: 5,
            cards_dealt: 11,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(4_002),
        };
        let state = compose_state_root_native(
            hash_reveal_global_native(&pre).unwrap(),
            compute_full_seat_root_native(&seats, 3).unwrap(),
            hash_bet_vector_native(3, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        let deck = std::array::from_fn(|index| index as u8);
        let lineage = NativeField::from_u64(4_003);
        let opening = deck_opening_root_native(table, 10, 0b111, lineage, &deck).unwrap();
        let schedule = round_deal_schedule_root_native(
            pre.table_id,
            pre.hand_id,
            pre.dealt_mask,
            opening,
            lineage,
        )
        .unwrap();
        let pre_overlay = RoundOverlayState {
            opening_root: opening,
            economic_state_root: state,
            table_id: table,
            hand_id: 10,
            action_index: 10,
            phase: 2,
            participant_mask: 0b111,
            shuffle_mask: 0b111,
            deck_lineage_root: lineage,
            reveal_schedule_root: schedule,
        };
        let pre_lifecycle = RevealLifecycle {
            table_id: table,
            hand_id: 10,
            call_seq: 30,
            phase: 5,
            action_index: 10,
            timeout_blocks: 20,
            overlay_root: pre_overlay.digest(3).unwrap(),
        };
        let manifest = NativeField::from_u64(4_004);
        let mut witness = ShowdownReadyWitness {
            pre_global: pre,
            seats,
            pre_lifecycle,
            post_lifecycle: pre_lifecycle,
            rules,
            pre_overlay,
            deck,
            async_transition: AsyncTransition {
                table_id: table,
                hand_id: 10,
                pre_call_seq: 30,
                post_call_seq: 31,
                pre_state_root: state,
                post_state_root: state,
                pre_lifecycle_root: NativeField::from_u64(1),
                post_lifecycle_root: NativeField::from_u64(1),
                pre_overlay_root: NativeField::from_u64(1),
                post_overlay_root: NativeField::from_u64(1),
                timeout_blocks: 20,
                circuit_id: showdown_ready_circuit_id(),
                manifest_digest: manifest,
            },
        };
        complete_showdown_ready_witness(&mut witness, manifest).unwrap();
        let public =
            derive_showdown_ready_public_inputs(&witness, manifest, NativeField::from_u64(4_005))
                .unwrap();
        (public, witness)
    }

    fn rit_fixture() -> (ShowdownReadyRitPublicInputs, ShowdownReadyRitWitness) {
        let (_, mut witness) = fixture();
        witness.rules.rit_mode = 1;
        witness.pre_global.rules_root = hash_rules_native(&witness.rules).unwrap();
        witness.pre_global.runout_count = 2;
        witness.pre_global.shared_prefix_len = 3;
        witness.pre_global.second_board_cards_count = 5;
        witness.pre_global.cards_dealt = 13;
        let state = compose_state_root_native(
            hash_reveal_global_native(&witness.pre_global).unwrap(),
            compute_full_seat_root_native(&witness.seats, 3).unwrap(),
            hash_bet_vector_native(3, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        witness.pre_overlay.economic_state_root = state;
        witness.pre_overlay.reveal_schedule_root = round_deal_schedule_root_native(
            witness.pre_global.table_id,
            witness.pre_global.hand_id,
            witness.pre_global.dealt_mask,
            witness.pre_overlay.opening_root,
            witness.pre_overlay.deck_lineage_root,
        )
        .unwrap();
        witness.pre_lifecycle.overlay_root = witness.pre_overlay.digest(3).unwrap();
        let manifest = NativeField::from_u64(4_006);
        complete_showdown_ready_rit_witness(&mut witness, manifest).unwrap();
        let public = derive_showdown_ready_rit_public_inputs(
            &witness,
            manifest,
            NativeField::from_u64(4_005),
        )
        .unwrap();
        (public, witness)
    }

    #[test]
    fn ready_derives_cards_from_the_precommitted_deck() {
        let (public, witness) = fixture();
        validate_showdown_ready_native(&public, &witness).unwrap();
        assert_eq!(public.participant_mask, 0b111);
        let (holes, board, second_board) = derive_cards(&witness.deck, 0b111, None);
        assert_eq!(holes[0], [0, 3]);
        assert_eq!(holes[1], [1, 4]);
        assert_eq!(holes[2], [2, 5]);
        assert_eq!(board, [6, 7, 8, 9, 10]);
        assert_eq!(second_board, [NO_CARD; 5]);
        assert_ne!(public.pre_state_root, public.post_state_root);
        assert_eq!(
            derive_ready(&witness, false)
                .unwrap()
                .ready
                .economic_state_root,
            public.post_state_root
        );
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_showdown_ready_assignment(&public, &witness).0);
    }

    #[test]
    fn ready_rejects_deck_state_and_lifecycle_splices() {
        let (public, witness) = fixture();
        let mut changed = witness.clone();
        changed.deck.swap(0, 1);
        assert!(validate_showdown_ready_native(&public, &changed).is_err());
        let mut changed = witness.clone();
        changed.seats[0].total_bet += 1;
        assert!(validate_showdown_ready_native(&public, &changed).is_err());
        let mut changed = witness;
        changed.post_lifecycle.action_index += 1;
        assert!(validate_showdown_ready_native(&public, &changed).is_err());
        #[cfg(feature = "r1cs-tests")]
        assert!(!evaluate_showdown_ready_assignment(&public, &changed).0);
        let mut changed_public = public.clone();
        changed_public.post_state_root = changed_public.pre_state_root;
        assert!(validate_showdown_ready_native(&changed_public, &fixture().1).is_err());
        #[cfg(feature = "r1cs-tests")]
        assert!(!evaluate_showdown_ready_assignment(&changed_public, &fixture().1).0);
    }

    #[test]
    fn rit_ready_binds_shared_prefix_and_unique_second_board_suffix() {
        let (public, witness) = rit_fixture();
        validate_showdown_ready_rit_native(&public, &witness).unwrap();
        let (holes, board, second) = derive_cards(&witness.deck, 0b111, Some(3));
        assert_eq!(holes[0], [0, 3]);
        assert_eq!(board, [6, 7, 8, 9, 10]);
        assert_eq!(second, [6, 7, 8, 11, 12]);
        assert_ne!(public.circuit_id, showdown_ready_circuit_id());
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_showdown_ready_rit_assignment(&public, &witness).0);
    }

    #[test]
    fn rit_ready_rejects_runout_and_deck_splices() {
        let (public, witness) = rit_fixture();
        let mut changed = witness.clone();
        changed.pre_global.shared_prefix_len = 2;
        assert!(validate_showdown_ready_rit_native(&public, &changed).is_err());
        let mut changed = witness;
        changed.deck.swap(11, 12);
        assert!(validate_showdown_ready_rit_native(&public, &changed).is_err());
        #[cfg(feature = "r1cs-tests")]
        assert!(!evaluate_showdown_ready_rit_assignment(&public, &changed).0);
    }
}
