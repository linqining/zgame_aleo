use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::{Field as ConsoleField, U128 as ConsoleU128},
};

use crate::{
    incremental_state::{
        BettingGlobal, BettingLifecycle, BettingRules, CircuitBettingGlobal, CircuitField,
        CircuitSeat, E, FeeConfig, MAX_SEATS, SeatOpening, TerminalLifecycle, assert_eq,
        assert_equal_when, assert_true, compose_state_root, compose_state_root_native,
        compute_full_seat_root, compute_full_seat_root_native, constant, constrain_fee_config,
        constrain_global, constrain_rules, constrain_terminal_global, domain, hash_bet_vector,
        hash_bet_vector_native, hash_fee_config, hash_fee_config_native, hash_global,
        hash_global_native, hash_lifecycle, hash_lifecycle_native, hash_rules, hash_rules_native,
        hash_terminal_global_native, hash_terminal_lifecycle, hash_terminal_lifecycle_native,
        inject_fee_config, inject_global, inject_lifecycle, inject_rules, inject_seats,
        inject_terminal_lifecycle, select_mask_bit, u8_constant,
    },
    transition::{
        AsyncTransition, NativeField, hash_async_transition_circuit, inject_async_transition,
    },
};

pub const PROTOCOL_VERSION: u8 = 1;
pub const FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT: usize = 28;
pub const FOLD_UNCONTESTED_TERMINAL_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.fold-uncontested-terminal.incremental.async.v1";
pub const FOLD_UNCONTESTED_TERMINAL_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.fold-uncontested-terminal.incremental.async.v1";
pub const TERMINAL_CUSTODY_DOMAIN: &str = "zgame.aleo.poker.terminal.custody.incremental.v1";
pub const TERMINAL_SETTLEMENT_DOMAIN: &str = "zgame.aleo.poker.terminal.settlement.incremental.v1";
pub const TERMINAL_CLOSED_OVERLAY_DOMAIN: &str =
    "zgame.aleo.poker.terminal.closed-overlay.incremental.v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldUncontestedTerminalWitness {
    pub pre_global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub pre_lifecycle: BettingLifecycle,
    pub post_lifecycle: TerminalLifecycle,
    pub rules: BettingRules,
    pub fee_config: FeeConfig,
    pub async_transition: AsyncTransition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldUncontestedTerminalPublicInputs {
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
    pub actor_seat: u8,
    pub actor: NativeField,
    pub winner_seat: u8,
    pub winner: NativeField,
    pub gross_pot: u64,
    pub rake: u64,
    pub operator_fee: u64,
    pub protocol_fee: u64,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub custody_commitment: NativeField,
    pub settlement_commitment: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl FoldUncontestedTerminalPublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT] {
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
            NativeField::from_u8(self.actor_seat),
            self.actor,
            NativeField::from_u8(self.winner_seat),
            self.winner,
            NativeField::from_u64(self.gross_pot),
            NativeField::from_u64(self.rake),
            NativeField::from_u64(self.operator_fee),
            NativeField::from_u64(self.protocol_fee),
            self.pre_overlay_root,
            self.post_overlay_root,
            self.custody_commitment,
            self.settlement_commitment,
            NativeField::from_u32(self.timeout_blocks),
            self.transition_commitment,
            self.nullifier,
        ]
    }
}

pub fn fold_uncontested_terminal_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(FOLD_UNCONTESTED_TERMINAL_CIRCUIT_ID_DOMAIN)
}

fn fee_breakdown(gross: u64, config: &FeeConfig) -> Result<(u64, u64, u64), String> {
    config.validate()?;
    let uncapped = u64::try_from((u128::from(gross) * u128::from(config.rake_bps)) / 10_000)
        .map_err(|_| "terminal uncapped rake exceeds u64")?;
    let rake = uncapped.min(config.rake_cap);
    let operator =
        u64::try_from((u128::from(rake) * u128::from(config.operator_share_bps)) / 10_000)
            .map_err(|_| "terminal operator fee exceeds u64")?;
    Ok((rake, operator, rake - operator))
}

fn custody_commitment_native(
    table: NativeField,
    hand: u32,
    post_seq: u32,
    winner_seat: u8,
    gross: u64,
    rake: u64,
    operator_fee: u64,
    protocol_fee: u64,
    post_seats: &[SeatOpening; MAX_SEATS],
    fee: &FeeConfig,
) -> Result<NativeField, String> {
    let mut fields = vec![
        ConsoleField::new_domain_separator(TERMINAL_CUSTODY_DOMAIN),
        table,
        NativeField::from_u32(hand),
        NativeField::from_u32(post_seq),
        NativeField::from_u8(winner_seat),
        NativeField::from_u64(gross),
        NativeField::from_u64(rake),
        NativeField::from_u64(operator_fee),
        NativeField::from_u64(protocol_fee),
        fee.operator_recipient,
        fee.protocol_recipient,
    ];
    for seat in post_seats {
        fields.extend([
            seat.address_commitment,
            NativeField::from_u64(seat.stack),
            NativeField::from_u8(u8::from(seat.occupied)),
        ]);
    }
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

fn settlement_commitment_native(
    table: NativeField,
    hand: u32,
    post_seq: u32,
    pre_state: NativeField,
    post_state: NativeField,
    custody: NativeField,
    winner_seat: u8,
    gross: u64,
    rake: u64,
) -> Result<NativeField, String> {
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(TERMINAL_SETTLEMENT_DOMAIN),
        table,
        NativeField::from_u32(hand),
        NativeField::from_u32(post_seq),
        pre_state,
        post_state,
        custody,
        NativeField::from_u8(winner_seat),
        NativeField::from_u64(gross),
        NativeField::from_u64(rake),
    ])
    .map_err(|error| error.to_string())
}

pub(crate) fn closed_overlay_native(
    table: NativeField,
    hand: u32,
    post_seq: u32,
    settlement: NativeField,
) -> Result<NativeField, String> {
    MainnetV0::hash_psd4(&[
        ConsoleField::new_domain_separator(TERMINAL_CLOSED_OVERLAY_DOMAIN),
        table,
        NativeField::from_u32(hand),
        NativeField::from_u32(post_seq),
        settlement,
    ])
    .map_err(|error| error.to_string())
}

struct DerivedTerminal {
    post_global: BettingGlobal,
    post_seats: [SeatOpening; MAX_SEATS],
    post_lifecycle_value: TerminalLifecycle,
    pre_state: NativeField,
    post_state: NativeField,
    pre_lifecycle: NativeField,
    post_lifecycle: NativeField,
    winner_seat: u8,
    gross: u64,
    rake: u64,
    operator_fee: u64,
    protocol_fee: u64,
    custody: NativeField,
    settlement: NativeField,
    post_overlay: NativeField,
}

fn derive_terminal_values(
    witness: &FoldUncontestedTerminalWitness,
    _circuit_id_domain: &str,
) -> Result<DerivedTerminal, String> {
    witness.pre_global.validate()?;
    witness
        .pre_lifecycle
        .validate(witness.pre_global.seat_capacity)?;
    witness.rules.validate()?;
    witness.fee_config.validate()?;
    let pre = witness.pre_global;
    let capacity = usize::from(pre.seat_capacity);
    let actor = usize::from(pre.current_turn);
    let actor_bit = 1u16 << actor;
    if hash_rules_native(&witness.rules)? != pre.rules_root
        || hash_fee_config_native(&witness.fee_config)? == NativeField::from_u64(0)
        || witness.rules.table_id != pre.table_id
        || witness.rules.max_players != pre.seat_capacity
        || witness.pre_lifecycle.table_id != pre.table_id
        || witness.pre_lifecycle.hand_id != pre.hand_id
        || witness.pre_lifecycle.call_seq != pre.call_seq
        || witness.pre_lifecycle.street != pre.street
        || witness.pre_lifecycle.current_turn != pre.current_turn
        || witness.pre_lifecycle.timeout_blocks != witness.rules.betting_timeout_blocks
        || pre.live_mask.count_ones() != 2
        || pre.active_mask & actor_bit == 0
        || pre.live_mask & actor_bit == 0
    {
        return Err("terminal fold pre-state is not canonical".into());
    }

    let mut current_bets = [0u64; MAX_SEATS];
    let mut total_stacks = 0u64;
    let mut total_contributions = 0u64;
    let mut total_addons = 0u64;
    for index in 0..MAX_SEATS {
        let seat = &witness.seats[index];
        let bit = 1u16 << index;
        if index >= capacity {
            if *seat
                != (SeatOpening {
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
                })
            {
                return Err("terminal seat array is not canonically padded".into());
            }
            continue;
        }
        if seat.occupied != (pre.occupied_mask & bit != 0)
            || (pre.live_mask & bit != 0) != (seat.occupied && !seat.folded)
            || (pre.active_mask & bit != 0)
                != (seat.occupied && !seat.folded && !seat.all_in && seat.status == 2)
            || (pre.matched_mask & bit != 0)
                != (pre.active_mask & bit != 0 && seat.bet == pre.current_bet)
            || (!seat.occupied
                && (seat.address_commitment != NativeField::from_u64(0)
                    || seat.key_commitment != NativeField::from_u64(0)
                    || seat.stack != 0
                    || seat.bet != 0
                    || seat.total_bet != 0
                    || seat.pending_addon != 0
                    || seat.status != 0
                    || seat.folded
                    || seat.all_in))
        {
            return Err("terminal seat openings differ from authenticated masks".into());
        }
        current_bets[index] = seat.bet;
        total_stacks = total_stacks
            .checked_add(seat.stack)
            .ok_or("stack sum overflow")?;
        total_contributions = total_contributions
            .checked_add(seat.total_bet)
            .ok_or("contribution sum overflow")?;
        total_addons = total_addons
            .checked_add(seat.pending_addon)
            .ok_or("addon sum overflow")?;
    }
    if total_stacks
        .checked_add(total_contributions)
        .and_then(|value| value.checked_add(total_addons))
        != Some(pre.chip_pool)
    {
        return Err("terminal pre-state does not reconcile to chip_pool".into());
    }
    let collected = current_bets
        .iter()
        .try_fold(0u64, |sum, bet| sum.checked_add(*bet))
        .ok_or("terminal current bets overflow")?;
    if pre.pot.checked_add(collected) != Some(total_contributions) {
        return Err("terminal collected pot differs from total contributions".into());
    }
    let remaining = pre.live_mask & !actor_bit;
    if remaining.count_ones() != 1 {
        return Err("terminal fold does not leave one live winner".into());
    }
    let winner_seat = remaining.trailing_zeros() as u8;
    let (rake, operator_fee, protocol_fee) =
        fee_breakdown(total_contributions, &witness.fee_config)?;
    let award = total_contributions
        .checked_sub(rake)
        .ok_or("terminal rake exceeds gross pot")?;
    let mut post_seats = witness.seats;
    let mut occupied_mask = 0u16;
    let mut post_stack_sum = 0u64;
    for (index, seat) in post_seats.iter_mut().enumerate().take(capacity) {
        let merged = seat
            .stack
            .checked_add(if index == usize::from(winner_seat) {
                award
            } else {
                0
            })
            .and_then(|value| value.checked_add(seat.pending_addon))
            .ok_or("terminal post stack overflow")?;
        if seat.occupied && merged > 0 {
            seat.stack = merged;
            seat.bet = 0;
            seat.total_bet = 0;
            seat.pending_addon = 0;
            seat.status = 2;
            seat.folded = false;
            seat.all_in = false;
            occupied_mask |= 1u16 << index;
            post_stack_sum = post_stack_sum
                .checked_add(merged)
                .ok_or("terminal post stacks overflow")?;
        } else {
            *seat = SeatOpening {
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
            };
        }
    }
    let post_chip_pool = pre
        .chip_pool
        .checked_sub(rake)
        .ok_or("rake exceeds chip pool")?;
    if post_stack_sum != post_chip_pool {
        return Err("terminal post stacks do not reconcile to chip_pool".into());
    }
    let post_global = BettingGlobal {
        call_seq: pre
            .call_seq
            .checked_add(1)
            .ok_or("terminal sequence overflow")?,
        street: 6,
        current_turn: u8::MAX,
        acted_mask: 0,
        occupied_mask,
        live_mask: 0,
        active_mask: 0,
        matched_mask: 0,
        dealt_mask: 0,
        deck_contributor_mask: 0,
        current_bet: 0,
        min_raise: 0,
        pot: 0,
        chip_pool: post_chip_pool,
        reveal_phase: 6,
        community_cards_count: 0,
        cards_dealt: 0,
        runout_count: 0,
        shared_prefix_len: 0,
        second_board_cards_count: 0,
        ..pre
    };
    hash_terminal_global_native(&post_global)?;
    let pre_state = compose_state_root_native(
        hash_global_native(&pre)?,
        compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?,
        hash_bet_vector_native(pre.seat_capacity, &current_bets)?,
    )?;
    let post_state = compose_state_root_native(
        hash_terminal_global_native(&post_global)?,
        compute_full_seat_root_native(&post_seats, post_global.seat_capacity)?,
        hash_bet_vector_native(post_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let custody = custody_commitment_native(
        pre.table_id,
        pre.hand_id,
        post_global.call_seq,
        winner_seat,
        total_contributions,
        rake,
        operator_fee,
        protocol_fee,
        &post_seats,
        &witness.fee_config,
    )?;
    let settlement = settlement_commitment_native(
        pre.table_id,
        pre.hand_id,
        post_global.call_seq,
        pre_state,
        post_state,
        custody,
        winner_seat,
        total_contributions,
        rake,
    )?;
    let post_overlay =
        closed_overlay_native(pre.table_id, pre.hand_id, post_global.call_seq, settlement)?;
    let expected_lifecycle = TerminalLifecycle {
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        call_seq: post_global.call_seq,
        phase: 6,
        settlement_commitment: settlement,
        custody_commitment: custody,
    };
    let pre_lifecycle = hash_lifecycle_native(&witness.pre_lifecycle, pre.seat_capacity)?;
    let post_lifecycle = hash_terminal_lifecycle_native(&expected_lifecycle)?;
    Ok(DerivedTerminal {
        post_global,
        post_seats,
        post_lifecycle_value: expected_lifecycle,
        pre_state,
        post_state,
        pre_lifecycle,
        post_lifecycle,
        winner_seat,
        gross: total_contributions,
        rake,
        operator_fee,
        protocol_fee,
        custody,
        settlement,
        post_overlay,
    })
}

fn derive_terminal(
    witness: &FoldUncontestedTerminalWitness,
    circuit_id_domain: &str,
) -> Result<DerivedTerminal, String> {
    let derived = derive_terminal_values(witness, circuit_id_domain)?;
    if witness.post_lifecycle != derived.post_lifecycle_value {
        return Err("terminal lifecycle differs from derived settlement".into());
    }
    let transition = &witness.async_transition;
    transition.validate()?;
    if transition.circuit_id != ConsoleField::new_domain_separator(circuit_id_domain)
        || transition.table_id != witness.pre_global.table_id
        || transition.hand_id != witness.pre_global.hand_id
        || transition.pre_call_seq != witness.pre_global.call_seq
        || transition.post_call_seq != derived.post_global.call_seq
        || transition.pre_state_root != derived.pre_state
        || transition.post_state_root != derived.post_state
        || transition.pre_lifecycle_root != derived.pre_lifecycle
        || transition.post_lifecycle_root != derived.post_lifecycle
        || transition.post_overlay_root != derived.post_overlay
        || transition.timeout_blocks != 1
    {
        return Err("terminal transition differs from its openings".into());
    }
    Ok(derived)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldUncontestedTerminalStateTransition {
    pub post_global: BettingGlobal,
    pub post_seats: [SeatOpening; MAX_SEATS],
    pub post_lifecycle: TerminalLifecycle,
    pub post_overlay_root: NativeField,
}

pub(crate) fn complete_terminal_like_witness(
    witness: &mut FoldUncontestedTerminalWitness,
    manifest_digest: NativeField,
    circuit_id_domain: &str,
) -> Result<FoldUncontestedTerminalStateTransition, String> {
    if manifest_digest == NativeField::from_u64(0) {
        return Err("terminal manifest digest is zero".into());
    }
    let derived = derive_terminal_values(witness, circuit_id_domain)?;
    witness.post_lifecycle = derived.post_lifecycle_value;
    witness.async_transition = AsyncTransition {
        table_id: witness.pre_global.table_id,
        hand_id: witness.pre_global.hand_id,
        pre_call_seq: witness.pre_global.call_seq,
        post_call_seq: derived.post_global.call_seq,
        pre_state_root: derived.pre_state,
        post_state_root: derived.post_state,
        pre_lifecycle_root: derived.pre_lifecycle,
        post_lifecycle_root: derived.post_lifecycle,
        pre_overlay_root: witness.async_transition.pre_overlay_root,
        post_overlay_root: derived.post_overlay,
        timeout_blocks: 1,
        circuit_id: ConsoleField::new_domain_separator(circuit_id_domain),
        manifest_digest,
    };
    derive_terminal(witness, circuit_id_domain)?;
    Ok(FoldUncontestedTerminalStateTransition {
        post_global: derived.post_global,
        post_seats: derived.post_seats,
        post_lifecycle: derived.post_lifecycle_value,
        post_overlay_root: derived.post_overlay,
    })
}

pub fn complete_fold_uncontested_terminal_witness(
    witness: &mut FoldUncontestedTerminalWitness,
    manifest_digest: NativeField,
) -> Result<FoldUncontestedTerminalStateTransition, String> {
    complete_terminal_like_witness(
        witness,
        manifest_digest,
        FOLD_UNCONTESTED_TERMINAL_CIRCUIT_ID_DOMAIN,
    )
}

fn nullifier(
    public: &FoldUncontestedTerminalPublicInputs,
    nullifier_domain: &str,
) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(nullifier_domain)];
    fields.extend(public.to_console_fields()[1..27].iter().copied());
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

pub fn derive_fold_uncontested_terminal_public_inputs(
    witness: &FoldUncontestedTerminalWitness,
    manifest_digest: NativeField,
) -> Result<FoldUncontestedTerminalPublicInputs, String> {
    derive_terminal_like_public_inputs(
        witness,
        manifest_digest,
        FOLD_UNCONTESTED_TERMINAL_CIRCUIT_ID_DOMAIN,
        FOLD_UNCONTESTED_TERMINAL_NULLIFIER_DOMAIN,
    )
}

pub(crate) fn derive_terminal_like_public_inputs(
    witness: &FoldUncontestedTerminalWitness,
    manifest_digest: NativeField,
    circuit_id_domain: &str,
    nullifier_domain: &str,
) -> Result<FoldUncontestedTerminalPublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0)
        || witness.async_transition.manifest_digest != manifest_digest
    {
        return Err("terminal manifest is not canonical".into());
    }
    let derived = derive_terminal(witness, circuit_id_domain)?;
    let actor = &witness.seats[usize::from(witness.pre_global.current_turn)];
    let winner = &witness.seats[usize::from(derived.winner_seat)];
    let mut public = FoldUncontestedTerminalPublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: ConsoleField::new_domain_separator(circuit_id_domain),
        manifest_digest,
        table_id: witness.pre_global.table_id,
        hand_id: witness.pre_global.hand_id,
        pre_call_seq: witness.pre_global.call_seq,
        post_call_seq: derived.post_global.call_seq,
        pre_state_root: derived.pre_state,
        post_state_root: derived.post_state,
        pre_lifecycle_root: derived.pre_lifecycle,
        post_lifecycle_root: derived.post_lifecycle,
        rules_root: witness.pre_global.rules_root,
        fee_config_hash: hash_fee_config_native(&witness.fee_config)?,
        actor_seat: witness.pre_global.current_turn,
        actor: actor.address_commitment,
        winner_seat: derived.winner_seat,
        winner: winner.address_commitment,
        gross_pot: derived.gross,
        rake: derived.rake,
        operator_fee: derived.operator_fee,
        protocol_fee: derived.protocol_fee,
        pre_overlay_root: witness.async_transition.pre_overlay_root,
        post_overlay_root: derived.post_overlay,
        custody_commitment: derived.custody,
        settlement_commitment: derived.settlement,
        timeout_blocks: 1,
        transition_commitment: witness.async_transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    public.nullifier = nullifier(&public, nullifier_domain)?;
    Ok(public)
}

pub fn validate_fold_uncontested_terminal_native(
    public: &FoldUncontestedTerminalPublicInputs,
    witness: &FoldUncontestedTerminalWitness,
) -> Result<(), String> {
    validate_terminal_like_native(
        public,
        witness,
        FOLD_UNCONTESTED_TERMINAL_CIRCUIT_ID_DOMAIN,
        FOLD_UNCONTESTED_TERMINAL_NULLIFIER_DOMAIN,
    )
}

pub(crate) fn validate_terminal_like_native(
    public: &FoldUncontestedTerminalPublicInputs,
    witness: &FoldUncontestedTerminalWitness,
    circuit_id_domain: &str,
    nullifier_domain: &str,
) -> Result<(), String> {
    let expected = derive_terminal_like_public_inputs(
        witness,
        public.manifest_digest,
        circuit_id_domain,
        nullifier_domain,
    )?;
    if public != &expected || public.nullifier == NativeField::from_u64(0) {
        return Err("terminal public statement differs from its openings".into());
    }
    Ok(())
}

// The fixed R1CS emitter is intentionally defined in this module so the
// native oracle and circuit cannot drift into separate terminal semantics.
// Its implementation follows below.

const PI_PROTOCOL: usize = 0;
const PI_CIRCUIT: usize = 1;
const PI_MANIFEST: usize = 2;
const PI_TABLE: usize = 3;
const PI_HAND: usize = 4;
const PI_PRE_SEQ: usize = 5;
const PI_POST_SEQ: usize = 6;
const PI_PRE_STATE: usize = 7;
const PI_POST_STATE: usize = 8;
const PI_PRE_LIFECYCLE: usize = 9;
const PI_POST_LIFECYCLE: usize = 10;
const PI_RULES: usize = 11;
const PI_FEE: usize = 12;
const PI_ACTOR_SEAT: usize = 13;
const PI_ACTOR: usize = 14;
const PI_WINNER_SEAT: usize = 15;
const PI_WINNER: usize = 16;
const PI_GROSS: usize = 17;
const PI_RAKE: usize = 18;
const PI_OPERATOR_FEE: usize = 19;
const PI_PROTOCOL_FEE: usize = 20;
const PI_PRE_OVERLAY: usize = 21;
const PI_POST_OVERLAY: usize = 22;
const PI_CUSTODY: usize = 23;
const PI_SETTLEMENT: usize = 24;
const PI_TIMEOUT: usize = 25;
const PI_TRANSITION: usize = 26;
const PI_NULLIFIER: usize = 27;

fn u128_constant(value: u128) -> U128<E> {
    U128::constant(ConsoleU128::new(value))
}

fn mask_count(mask: &U16<E>) -> CircuitField {
    mask.to_bits_le()
        .iter()
        .take(MAX_SEATS)
        .fold(CircuitField::zero(), |sum, bit| {
            sum + CircuitField::from_boolean(bit)
        })
}

fn clear_mask_bit(mask: &U16<E>, index: &U8<E>) -> U16<E> {
    let mut bits = mask.to_bits_le();
    for (seat, bit) in bits.iter_mut().take(MAX_SEATS).enumerate() {
        *bit &= index.is_equal(&u8_constant(seat as u8)).not();
    }
    U16::from_bits_le(&bits)
}

fn custody_commitment_circuit(
    table: CircuitField,
    hand: CircuitField,
    post_seq: CircuitField,
    winner_seat: CircuitField,
    gross: CircuitField,
    rake: CircuitField,
    operator_fee: CircuitField,
    protocol_fee: CircuitField,
    post_seats: &[CircuitSeat],
    operator_recipient: CircuitField,
    protocol_recipient: CircuitField,
) -> CircuitField {
    let mut fields = vec![
        domain(TERMINAL_CUSTODY_DOMAIN),
        table,
        hand,
        post_seq,
        winner_seat,
        gross,
        rake,
        operator_fee,
        protocol_fee,
        operator_recipient,
        protocol_recipient,
    ];
    for seat in post_seats {
        fields.extend([
            seat.address_commitment.clone(),
            seat.stack.to_field(),
            CircuitField::from_boolean(&seat.occupied),
        ]);
    }
    E::hash_psd8(&fields)
}

fn emit_constraints(
    public: &[CircuitField],
    witness: &FoldUncontestedTerminalWitness,
    circuit_id_domain: &str,
    nullifier_domain: &str,
) {
    debug_assert_eq!(public.len(), FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT);
    assert_eq(
        public[PI_PROTOCOL].clone(),
        constant(u64::from(PROTOCOL_VERSION)),
    );
    assert_eq(public[PI_CIRCUIT].clone(), domain(circuit_id_domain));
    for index in [
        PI_MANIFEST,
        PI_TABLE,
        PI_PRE_STATE,
        PI_POST_STATE,
        PI_PRE_LIFECYCLE,
        PI_POST_LIFECYCLE,
        PI_RULES,
        PI_FEE,
        PI_ACTOR,
        PI_WINNER,
        PI_PRE_OVERLAY,
        PI_POST_OVERLAY,
        PI_CUSTODY,
        PI_SETTLEMENT,
        PI_TRANSITION,
        PI_NULLIFIER,
    ] {
        assert_true(&public[index].is_not_equal(&CircuitField::zero()));
    }

    let pre = inject_global(&witness.pre_global);
    constrain_global(&pre);
    let actor = pre.current_turn.clone();
    let winner = U8::<E>::from_field(public[PI_WINNER_SEAT].clone());
    assert_eq(actor.to_field(), public[PI_ACTOR_SEAT].clone());
    assert_true(&actor.is_not_equal(&winner));
    assert_true(&select_mask_bit(&pre.active_mask, &actor));
    assert_true(&select_mask_bit(&pre.live_mask, &actor));
    assert_eq(mask_count(&pre.live_mask), constant(2));
    let remaining_live = clear_mask_bit(&pre.live_mask, &actor);
    assert_eq(mask_count(&remaining_live), CircuitField::one());
    assert_true(&select_mask_bit(&remaining_live, &winner));

    let rules = inject_rules(&witness.rules);
    constrain_rules(&rules);
    assert_eq(hash_rules(&rules), public[PI_RULES].clone());
    assert_eq(pre.rules_root.clone(), public[PI_RULES].clone());
    assert_eq(rules.table_id.clone(), pre.table_id.clone());
    assert_eq(rules.max_players.to_field(), pre.seat_capacity.to_field());

    let fee = inject_fee_config(&witness.fee_config);
    constrain_fee_config(&fee);
    assert_eq(hash_fee_config(&fee), public[PI_FEE].clone());

    let seats = inject_seats(&witness.seats);
    let occupied_bits = pre.occupied_mask.to_bits_le();
    let live_bits = pre.live_mask.to_bits_le();
    let active_bits = pre.active_mask.to_bits_le();
    let matched_bits = pre.matched_mask.to_bits_le();
    let mut current_bets = Vec::with_capacity(MAX_SEATS);
    let mut total_current_bets = U64::<E>::zero();
    let mut total_stacks = U64::<E>::zero();
    let mut gross = U64::<E>::zero();
    let mut total_addons = U64::<E>::zero();
    let mut actor_commitment = CircuitField::zero();
    let mut winner_commitment = CircuitField::zero();
    for (index, seat) in seats.iter().enumerate() {
        let seat_index = u8_constant(index as u8);
        let in_capacity = seat_index.is_less_than(&pre.seat_capacity);
        let is_actor = actor.is_equal(&seat_index);
        let is_winner = winner.is_equal(&seat_index);
        assert_eq(
            CircuitField::from_boolean(&seat.occupied),
            CircuitField::from_boolean(&occupied_bits[index]),
        );
        let expected_live = &seat.occupied & &seat.folded.clone().not();
        assert_eq(
            CircuitField::from_boolean(&expected_live),
            CircuitField::from_boolean(&live_bits[index]),
        );
        let expected_active =
            &expected_live & &seat.all_in.clone().not() & &seat.status.is_equal(&u8_constant(2));
        assert_eq(
            CircuitField::from_boolean(&expected_active),
            CircuitField::from_boolean(&active_bits[index]),
        );
        let expected_matched = &expected_active & &seat.bet.is_equal(&pre.current_bet);
        assert_eq(
            CircuitField::from_boolean(&expected_matched),
            CircuitField::from_boolean(&matched_bits[index]),
        );
        let unoccupied = &in_capacity & &seat.occupied.clone().not();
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
        ] {
            assert_equal_when(&unoccupied, value, CircuitField::zero());
        }
        actor_commitment += CircuitField::from_boolean(&is_actor) * seat.address_commitment.clone();
        winner_commitment +=
            CircuitField::from_boolean(&is_winner) * seat.address_commitment.clone();
        current_bets.push(seat.bet.clone());
        total_current_bets = total_current_bets.add_checked(&seat.bet);
        total_stacks = total_stacks.add_checked(&seat.stack);
        gross = gross.add_checked(&seat.total_bet);
        total_addons = total_addons.add_checked(&seat.pending_addon);
    }
    assert_eq(actor_commitment, public[PI_ACTOR].clone());
    assert_eq(winner_commitment, public[PI_WINNER].clone());
    assert_eq(gross.to_field(), public[PI_GROSS].clone());
    assert_eq(
        pre.pot.add_checked(&total_current_bets).to_field(),
        gross.to_field(),
    );
    assert_eq(
        total_stacks
            .add_checked(&gross)
            .add_checked(&total_addons)
            .to_field(),
        pre.chip_pool.to_field(),
    );

    let gross_u128 = U128::<E>::from_bits_le(&gross.to_bits_le());
    let rake_bps = U128::<E>::from_bits_le(&fee.rake_bps.to_bits_le());
    let rake_cap = U128::<E>::from_bits_le(&fee.rake_cap.to_bits_le());
    let uncapped = (&gross_u128 * &rake_bps) / &u128_constant(10_000);
    let expected_rake = U128::ternary(&rake_cap.is_less_than(&uncapped), &rake_cap, &uncapped);
    let rake = U64::<E>::from_field(public[PI_RAKE].clone());
    assert_eq(
        expected_rake.to_field(),
        U128::<E>::from_bits_le(&rake.to_bits_le()).to_field(),
    );
    let operator_share = U128::<E>::from_bits_le(&fee.operator_share_bps.to_bits_le());
    let operator_u128 =
        (&U128::<E>::from_bits_le(&rake.to_bits_le()) * &operator_share) / &u128_constant(10_000);
    let operator_fee = U64::<E>::from_field(public[PI_OPERATOR_FEE].clone());
    assert_eq(
        operator_u128.to_field(),
        U128::<E>::from_bits_le(&operator_fee.to_bits_le()).to_field(),
    );
    let protocol_fee = U64::<E>::from_field(public[PI_PROTOCOL_FEE].clone());
    assert_eq(
        operator_fee.add_checked(&protocol_fee).to_field(),
        rake.to_field(),
    );
    let award = gross.sub_checked(&rake);

    let mut post_seats = Vec::with_capacity(MAX_SEATS);
    let mut retained_bits = Vec::with_capacity(16);
    let mut post_stack_sum = U64::<E>::zero();
    for (index, seat) in seats.iter().enumerate() {
        let seat_index = u8_constant(index as u8);
        let is_winner = winner.is_equal(&seat_index);
        let prize = U64::ternary(&is_winner, &award, &U64::zero());
        let merged = seat
            .stack
            .add_checked(&prize)
            .add_checked(&seat.pending_addon);
        let retained = &seat.occupied & &merged.is_not_equal(&U64::zero());
        let post_stack = U64::ternary(&retained, &merged, &U64::zero());
        let post_seat = CircuitSeat {
            address_commitment: CircuitField::ternary(
                &retained,
                &seat.address_commitment,
                &CircuitField::zero(),
            ),
            key_commitment: CircuitField::ternary(
                &retained,
                &seat.key_commitment,
                &CircuitField::zero(),
            ),
            stack: post_stack.clone(),
            bet: U64::zero(),
            total_bet: U64::zero(),
            pending_addon: U64::zero(),
            status: U8::ternary(&retained, &u8_constant(2), &U8::zero()),
            folded: Boolean::constant(false),
            all_in: Boolean::constant(false),
            occupied: retained.clone(),
        };
        post_stack_sum = post_stack_sum.add_checked(&post_stack);
        retained_bits.push(retained);
        post_seats.push(post_seat);
    }
    retained_bits.extend(std::iter::repeat_n(
        Boolean::constant(false),
        16 - MAX_SEATS,
    ));
    let occupied_mask = U16::from_bits_le(&retained_bits);
    let post_chip_pool = pre.chip_pool.sub_checked(&rake);
    assert_eq(post_stack_sum.to_field(), post_chip_pool.to_field());
    let post = CircuitBettingGlobal {
        table_id: pre.table_id.clone(),
        rules_root: pre.rules_root.clone(),
        hand_id: pre.hand_id.clone(),
        call_seq: pre.call_seq.add_checked(&U32::one()),
        street: u8_constant(6),
        current_turn: u8_constant(u8::MAX),
        seat_capacity: pre.seat_capacity.clone(),
        button: pre.button.clone(),
        acted_mask: U16::zero(),
        occupied_mask,
        live_mask: U16::zero(),
        active_mask: U16::zero(),
        matched_mask: U16::zero(),
        dealt_mask: U16::zero(),
        deck_contributor_mask: U16::zero(),
        current_bet: U64::zero(),
        min_raise: U64::zero(),
        pot: U64::zero(),
        chip_pool: post_chip_pool,
        reveal_phase: u8_constant(6),
        community_cards_count: U8::zero(),
        cards_dealt: U8::zero(),
        runout_count: U8::zero(),
        shared_prefix_len: U8::zero(),
        second_board_cards_count: U8::zero(),
        other_global_root: pre.other_global_root.clone(),
    };
    constrain_terminal_global(&post);
    let pre_state = compose_state_root(
        hash_global(&pre),
        compute_full_seat_root(&seats, &pre.seat_capacity),
        hash_bet_vector(&pre.seat_capacity, &current_bets),
    );
    let zero_bets = (0..MAX_SEATS).map(|_| U64::<E>::zero()).collect::<Vec<_>>();
    let post_state = compose_state_root(
        hash_global(&post),
        compute_full_seat_root(&post_seats, &post.seat_capacity),
        hash_bet_vector(&post.seat_capacity, &zero_bets),
    );
    assert_eq(pre_state.clone(), public[PI_PRE_STATE].clone());
    assert_eq(post_state.clone(), public[PI_POST_STATE].clone());

    let custody = custody_commitment_circuit(
        pre.table_id.clone(),
        pre.hand_id.to_field(),
        post.call_seq.to_field(),
        winner.to_field(),
        gross.to_field(),
        rake.to_field(),
        operator_fee.to_field(),
        protocol_fee.to_field(),
        &post_seats,
        fee.operator_recipient.clone(),
        fee.protocol_recipient.clone(),
    );
    assert_eq(custody.clone(), public[PI_CUSTODY].clone());
    let settlement = E::hash_psd8(&[
        domain(TERMINAL_SETTLEMENT_DOMAIN),
        pre.table_id.clone(),
        pre.hand_id.to_field(),
        post.call_seq.to_field(),
        pre_state.clone(),
        post_state.clone(),
        custody.clone(),
        winner.to_field(),
        gross.to_field(),
        rake.to_field(),
    ]);
    assert_eq(settlement.clone(), public[PI_SETTLEMENT].clone());
    let post_overlay = E::hash_psd4(&[
        domain(TERMINAL_CLOSED_OVERLAY_DOMAIN),
        pre.table_id.clone(),
        pre.hand_id.to_field(),
        post.call_seq.to_field(),
        settlement.clone(),
    ]);
    assert_eq(post_overlay.clone(), public[PI_POST_OVERLAY].clone());

    let pre_lifecycle = inject_lifecycle(&witness.pre_lifecycle);
    assert_eq(pre_lifecycle.table_id.clone(), pre.table_id.clone());
    assert_eq(pre_lifecycle.hand_id.to_field(), pre.hand_id.to_field());
    assert_eq(pre_lifecycle.call_seq.to_field(), pre.call_seq.to_field());
    assert_eq(pre_lifecycle.street.to_field(), pre.street.to_field());
    assert_eq(
        pre_lifecycle.current_turn.to_field(),
        pre.current_turn.to_field(),
    );
    assert_eq(
        pre_lifecycle.deadline_subject.to_field(),
        pre.current_turn.to_field(),
    );
    assert_eq(
        pre_lifecycle.timeout_blocks.to_field(),
        rules.betting_timeout_blocks.to_field(),
    );
    assert_eq(
        hash_lifecycle(&pre_lifecycle),
        public[PI_PRE_LIFECYCLE].clone(),
    );
    let terminal_lifecycle = inject_terminal_lifecycle(&witness.post_lifecycle);
    assert_eq(terminal_lifecycle.table_id.clone(), pre.table_id.clone());
    assert_eq(
        terminal_lifecycle.hand_id.to_field(),
        pre.hand_id.to_field(),
    );
    assert_eq(
        terminal_lifecycle.call_seq.to_field(),
        post.call_seq.to_field(),
    );
    assert_eq(terminal_lifecycle.phase.to_field(), constant(6));
    assert_eq(terminal_lifecycle.settlement_commitment.clone(), settlement);
    assert_eq(terminal_lifecycle.custody_commitment.clone(), custody);
    assert_eq(
        hash_terminal_lifecycle(&terminal_lifecycle),
        public[PI_POST_LIFECYCLE].clone(),
    );

    for (actual, expected) in [
        (pre.table_id.clone(), public[PI_TABLE].clone()),
        (pre.hand_id.to_field(), public[PI_HAND].clone()),
        (pre.call_seq.to_field(), public[PI_PRE_SEQ].clone()),
        (post.call_seq.to_field(), public[PI_POST_SEQ].clone()),
    ] {
        assert_eq(actual, expected);
    }
    assert_eq(public[PI_TIMEOUT].clone(), CircuitField::one());
    let transition = inject_async_transition(&witness.async_transition);
    for (actual, expected) in [
        (transition.table_id.clone(), public[PI_TABLE].clone()),
        (transition.hand_id.to_field(), public[PI_HAND].clone()),
        (
            transition.pre_call_seq.to_field(),
            public[PI_PRE_SEQ].clone(),
        ),
        (
            transition.post_call_seq.to_field(),
            public[PI_POST_SEQ].clone(),
        ),
        (
            transition.pre_state_root.clone(),
            public[PI_PRE_STATE].clone(),
        ),
        (
            transition.post_state_root.clone(),
            public[PI_POST_STATE].clone(),
        ),
        (
            transition.pre_lifecycle_root.clone(),
            public[PI_PRE_LIFECYCLE].clone(),
        ),
        (
            transition.post_lifecycle_root.clone(),
            public[PI_POST_LIFECYCLE].clone(),
        ),
        (
            transition.pre_overlay_root.clone(),
            public[PI_PRE_OVERLAY].clone(),
        ),
        (
            transition.post_overlay_root.clone(),
            public[PI_POST_OVERLAY].clone(),
        ),
        (
            transition.timeout_blocks.to_field(),
            public[PI_TIMEOUT].clone(),
        ),
        (transition.circuit_id.clone(), public[PI_CIRCUIT].clone()),
        (
            transition.manifest_digest.clone(),
            public[PI_MANIFEST].clone(),
        ),
    ] {
        assert_eq(actual, expected);
    }
    assert_eq(
        hash_async_transition_circuit(&transition),
        public[PI_TRANSITION].clone(),
    );
    let mut fields = vec![domain(nullifier_domain)];
    fields.extend(public[PI_CIRCUIT..PI_NULLIFIER].iter().cloned());
    assert_eq(E::hash_psd8(&fields), public[PI_NULLIFIER].clone());
}

pub fn evaluate_fold_uncontested_terminal_assignment(
    inputs: &FoldUncontestedTerminalPublicInputs,
    witness: &FoldUncontestedTerminalWitness,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    evaluate_terminal_like_assignment(
        inputs,
        witness,
        FOLD_UNCONTESTED_TERMINAL_CIRCUIT_ID_DOMAIN,
        FOLD_UNCONTESTED_TERMINAL_NULLIFIER_DOMAIN,
    )
}

pub(crate) fn evaluate_terminal_like_assignment(
    inputs: &FoldUncontestedTerminalPublicInputs,
    witness: &FoldUncontestedTerminalWitness,
    circuit_id_domain: &str,
    nullifier_domain: &str,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    E::initialize_global_constants();
    let public = inputs
        .to_console_fields()
        .into_iter()
        .map(|value| CircuitField::new(Mode::Public, value))
        .collect::<Vec<_>>();
    emit_constraints(&public, witness, circuit_id_domain, nullifier_domain);
    let satisfied = E::is_satisfied();
    let assignment = E::eject_assignment_and_reset();
    (satisfied, assignment)
}

#[cfg(test)]
pub(crate) mod tests {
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

    pub(crate) fn fixture() -> (
        FoldUncontestedTerminalPublicInputs,
        FoldUncontestedTerminalWitness,
    ) {
        let table = NativeField::from_u64(900);
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(901),
        };
        let fee = FeeConfig {
            rake_bps: 500,
            rake_cap: 10,
            operator_share_bps: 6_000,
            operator_recipient: NativeField::from_u64(902),
            protocol_recipient: NativeField::from_u64(903),
        };
        let mut seats = [empty_seat(); MAX_SEATS];
        for (index, seat) in seats.iter_mut().take(2).enumerate() {
            *seat = SeatOpening {
                address_commitment: NativeField::from_u64(910 + index as u64),
                key_commitment: NativeField::from_u64(920 + index as u64),
                stack: 80,
                bet: 20,
                total_bet: 20,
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
            hand_id: 13,
            call_seq: 40,
            street: 3,
            current_turn: 0,
            seat_capacity: 3,
            button: 1,
            acted_mask: 0b10,
            occupied_mask: 0b11,
            live_mask: 0b11,
            active_mask: 0b11,
            matched_mask: 0b11,
            dealt_mask: 0b11,
            deck_contributor_mask: 0b11,
            current_bet: 20,
            min_raise: 20,
            pot: 0,
            chip_pool: 200,
            reveal_phase: 0,
            community_cards_count: 3,
            cards_dealt: 7,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(930),
        };
        let pre_lifecycle = BettingLifecycle {
            table_id: table,
            hand_id: pre.hand_id,
            call_seq: pre.call_seq,
            street: pre.street,
            current_turn: pre.current_turn,
            deadline_subject: pre.current_turn,
            timeout_blocks: rules.betting_timeout_blocks,
            time_bank_root: NativeField::from_u64(931),
        };
        let pre_bets = seats.map(|seat| seat.bet);
        let pre_state = compose_state_root_native(
            hash_global_native(&pre).unwrap(),
            compute_full_seat_root_native(&seats, pre.seat_capacity).unwrap(),
            hash_bet_vector_native(pre.seat_capacity, &pre_bets).unwrap(),
        )
        .unwrap();
        let (rake, operator_fee, protocol_fee) = fee_breakdown(40, &fee).unwrap();
        let mut post_seats = seats;
        post_seats[0].stack = 80;
        post_seats[1].stack = 118;
        for seat in post_seats.iter_mut().take(2) {
            seat.bet = 0;
            seat.total_bet = 0;
            seat.pending_addon = 0;
            seat.status = 2;
            seat.folded = false;
            seat.all_in = false;
        }
        let post = BettingGlobal {
            call_seq: 41,
            street: 6,
            current_turn: u8::MAX,
            acted_mask: 0,
            occupied_mask: 0b11,
            live_mask: 0,
            active_mask: 0,
            matched_mask: 0,
            dealt_mask: 0,
            deck_contributor_mask: 0,
            current_bet: 0,
            min_raise: 0,
            pot: 0,
            chip_pool: 198,
            reveal_phase: 6,
            community_cards_count: 0,
            cards_dealt: 0,
            runout_count: 0,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            ..pre
        };
        let post_state = compose_state_root_native(
            hash_terminal_global_native(&post).unwrap(),
            compute_full_seat_root_native(&post_seats, post.seat_capacity).unwrap(),
            hash_bet_vector_native(post.seat_capacity, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        let custody = custody_commitment_native(
            table,
            pre.hand_id,
            post.call_seq,
            1,
            40,
            rake,
            operator_fee,
            protocol_fee,
            &post_seats,
            &fee,
        )
        .unwrap();
        let settlement = settlement_commitment_native(
            table,
            pre.hand_id,
            post.call_seq,
            pre_state,
            post_state,
            custody,
            1,
            40,
            rake,
        )
        .unwrap();
        let post_overlay =
            closed_overlay_native(table, pre.hand_id, post.call_seq, settlement).unwrap();
        let post_lifecycle = TerminalLifecycle {
            table_id: table,
            hand_id: pre.hand_id,
            call_seq: post.call_seq,
            phase: 6,
            settlement_commitment: settlement,
            custody_commitment: custody,
        };
        let manifest = NativeField::from_u64(940);
        let witness = FoldUncontestedTerminalWitness {
            pre_global: pre,
            seats,
            pre_lifecycle,
            post_lifecycle,
            rules,
            fee_config: fee,
            async_transition: AsyncTransition {
                table_id: table,
                hand_id: pre.hand_id,
                pre_call_seq: pre.call_seq,
                post_call_seq: post.call_seq,
                pre_state_root: pre_state,
                post_state_root: post_state,
                pre_lifecycle_root: hash_lifecycle_native(&pre_lifecycle, 3).unwrap(),
                post_lifecycle_root: hash_terminal_lifecycle_native(&post_lifecycle).unwrap(),
                pre_overlay_root: NativeField::from_u64(941),
                post_overlay_root: post_overlay,
                timeout_blocks: 1,
                circuit_id: fold_uncontested_terminal_circuit_id(),
                manifest_digest: manifest,
            },
        };
        let public = derive_fold_uncontested_terminal_public_inputs(&witness, manifest).unwrap();
        (public, witness)
    }

    #[test]
    fn terminal_fold_derives_unique_payout_custody_and_reset() {
        let (public, witness) = fixture();
        validate_fold_uncontested_terminal_native(&public, &witness).unwrap();
        assert_eq!(public.winner_seat, 1);
        assert_eq!(public.gross_pot, 40);
        assert_eq!(public.rake, 2);
        assert_eq!(public.operator_fee, 1);
        assert_eq!(public.protocol_fee, 1);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_fold_uncontested_terminal_assignment(&public, &witness).0);
    }

    #[cfg(feature = "r1cs-tests")]
    #[test]
    fn payout_fee_overlay_and_seat_splices_fail_r1cs() {
        let (public, witness) = fixture();
        let mut bad_winner = public.clone();
        bad_winner.winner_seat = 0;
        assert!(!evaluate_fold_uncontested_terminal_assignment(&bad_winner, &witness).0);

        let mut bad_rake = public.clone();
        bad_rake.rake += 1;
        assert!(!evaluate_fold_uncontested_terminal_assignment(&bad_rake, &witness).0);

        let mut bad_overlay = public.clone();
        bad_overlay.post_overlay_root += NativeField::from_u64(1);
        assert!(!evaluate_fold_uncontested_terminal_assignment(&bad_overlay, &witness).0);

        let mut bad_seat = witness.clone();
        bad_seat.seats[1].total_bet += 1;
        assert!(!evaluate_fold_uncontested_terminal_assignment(&public, &bad_seat).0);
    }
}
