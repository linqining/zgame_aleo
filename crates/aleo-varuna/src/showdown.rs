use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::{
        Field as ConsoleField, U8 as ConsoleU8, U16 as ConsoleU16, U64 as ConsoleU64,
        U128 as ConsoleU128,
    },
};

use crate::{
    fold_uncontested_terminal::TERMINAL_CLOSED_OVERLAY_DOMAIN,
    incremental_state::{
        BettingGlobal, BettingRules, CircuitBettingGlobal, CircuitField, CircuitSeat, E, FeeConfig,
        MAX_SEATS, RevealLifecycle, SeatOpening, TerminalLifecycle, assert_eq, assert_equal_when,
        assert_true, compose_state_root, compose_state_root_native, compute_full_seat_root,
        compute_full_seat_root_native, constant, constrain_fee_config, constrain_reveal_global,
        constrain_rules, constrain_terminal_global, domain, hash_bet_vector,
        hash_bet_vector_native, hash_fee_config, hash_fee_config_native, hash_global,
        hash_reveal_global_native, hash_reveal_lifecycle, hash_reveal_lifecycle_native, hash_rules,
        hash_rules_native, hash_terminal_global_native, hash_terminal_lifecycle,
        hash_terminal_lifecycle_native, inject_fee_config, inject_global, inject_reveal_lifecycle,
        inject_rules, inject_seats, inject_terminal_lifecycle, u8_constant,
    },
    transition::{
        AsyncTransition, NativeField, hash_async_transition_circuit, inject_async_transition,
    },
};

pub const PROTOCOL_VERSION: u8 = 1;
pub const NO_CARD: u8 = u8::MAX;
pub const SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT: usize = 28;
pub const SHOWDOWN_TERMINAL_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.showdown-terminal.single-runout.incremental.confirmed.v1";
pub const SHOWDOWN_TERMINAL_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.showdown-terminal.single-runout.incremental.confirmed.v1";
pub const SHOWDOWN_TERMINAL_RIT_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.showdown-terminal.run-it-twice.incremental.confirmed.v1";
pub const SHOWDOWN_TERMINAL_RIT_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.showdown-terminal.run-it-twice.incremental.confirmed.v1";
pub const SHOWDOWN_READY_CARDS_DOMAIN: &str =
    "zgame.aleo.poker.showdown-ready.cards.single-runout.v1";
pub const SHOWDOWN_READY_OVERLAY_DOMAIN: &str =
    "zgame.aleo.poker.showdown-ready.overlay.single-runout.v1";
pub const SHOWDOWN_READY_RIT_CARDS_DOMAIN: &str =
    "zgame.aleo.poker.showdown-ready.cards.run-it-twice.v1";
pub const SHOWDOWN_READY_RIT_OVERLAY_DOMAIN: &str =
    "zgame.aleo.poker.showdown-ready.overlay.run-it-twice.v1";
pub const SHOWDOWN_RANKS_DOMAIN: &str = "zgame.aleo.poker.showdown.ranks.single-runout.v1";
pub const SHOWDOWN_RIT_RANKS_DOMAIN: &str = "zgame.aleo.poker.showdown.ranks.run-it-twice.v1";
pub const SHOWDOWN_PAYOUTS_DOMAIN: &str = "zgame.aleo.poker.showdown.payouts.v1";
pub const SHOWDOWN_CUSTODY_DOMAIN: &str = "zgame.aleo.poker.showdown.custody.v1";
pub const SHOWDOWN_RIT_CUSTODY_DOMAIN: &str = "zgame.aleo.poker.showdown.custody.run-it-twice.v1";
pub const SHOWDOWN_SETTLEMENT_DOMAIN: &str = "zgame.aleo.poker.showdown.settlement.v1";
pub const SHOWDOWN_RIT_SETTLEMENT_DOMAIN: &str =
    "zgame.aleo.poker.showdown.settlement.run-it-twice.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShowdownReadyOpening {
    pub opening_root: NativeField,
    pub economic_state_root: NativeField,
    pub table_id: NativeField,
    pub hand_id: u32,
    pub action_index: u16,
    pub participant_mask: u16,
    pub deck_lineage_root: NativeField,
    pub reveal_schedule_root: NativeField,
    pub board: [u8; 5],
    pub second_board: [u8; 5],
    pub shared_prefix_len: u8,
    pub hole_cards: [[u8; 2]; MAX_SEATS],
}

impl ShowdownReadyOpening {
    pub fn validate(&self, seat_capacity: u8) -> Result<(), String> {
        if self.shared_prefix_len != 0 || self.second_board != [NO_CARD; 5] {
            return Err("single-runout READY opening contains a second board".into());
        }
        self.validate_common(seat_capacity, false)
    }

    pub fn validate_rit(&self, seat_capacity: u8) -> Result<(), String> {
        if self.shared_prefix_len >= 5
            || self.second_board[..usize::from(self.shared_prefix_len)]
                != self.board[..usize::from(self.shared_prefix_len)]
        {
            return Err("RIT READY opening has a non-canonical shared prefix".into());
        }
        self.validate_common(seat_capacity, true)
    }

    fn validate_common(&self, seat_capacity: u8, rit: bool) -> Result<(), String> {
        if self.opening_root == NativeField::from_u64(0)
            || self.economic_state_root == NativeField::from_u64(0)
            || self.table_id == NativeField::from_u64(0)
            || self.deck_lineage_root == NativeField::from_u64(0)
            || self.reveal_schedule_root == NativeField::from_u64(0)
            || !(2..=MAX_SEATS as u8).contains(&seat_capacity)
        {
            return Err("showdown READY opening contains a zero identity".into());
        }
        let capacity_mask = (1u16 << seat_capacity) - 1;
        if self.participant_mask & !capacity_mask != 0 || self.participant_mask.count_ones() < 2 {
            return Err("showdown READY participant mask is not canonical".into());
        }
        if self.board.iter().any(|card| *card >= 52)
            || (rit && self.second_board.iter().any(|card| *card >= 52))
        {
            return Err("showdown board contains an invalid card".into());
        }
        let mut cards = self.board.to_vec();
        if rit {
            cards.extend_from_slice(&self.second_board[usize::from(self.shared_prefix_len)..]);
        }
        for (seat, pair) in self.hole_cards.iter().enumerate() {
            let participates = self.participant_mask & (1u16 << seat) != 0;
            if participates {
                if pair[0] >= 52 || pair[1] >= 52 {
                    return Err("showdown participant has an invalid hole card".into());
                }
                cards.extend(pair);
            } else if *pair != [NO_CARD; 2] {
                return Err("showdown nonparticipant hole cards are not padded".into());
            }
        }
        cards.sort_unstable();
        if cards.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("showdown READY opening contains duplicate cards".into());
        }
        Ok(())
    }

    pub fn cards_root(&self, seat_capacity: u8) -> Result<NativeField, String> {
        self.validate(seat_capacity)?;
        let mut fields = vec![ConsoleField::new_domain_separator(
            SHOWDOWN_READY_CARDS_DOMAIN,
        )];
        fields.extend(self.board.into_iter().map(NativeField::from_u8));
        for pair in self.hole_cards {
            fields.extend(pair.into_iter().map(NativeField::from_u8));
        }
        MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
    }

    pub fn digest(&self, seat_capacity: u8) -> Result<NativeField, String> {
        let cards_root = self.cards_root(seat_capacity)?;
        MainnetV0::hash_psd8(&[
            ConsoleField::new_domain_separator(SHOWDOWN_READY_OVERLAY_DOMAIN),
            self.opening_root,
            self.economic_state_root,
            self.table_id,
            NativeField::from_u32(self.hand_id),
            NativeField::from_u16(self.action_index),
            NativeField::from_u16(self.participant_mask),
            self.deck_lineage_root,
            self.reveal_schedule_root,
            cards_root,
        ])
        .map_err(|error| error.to_string())
    }

    pub fn rit_cards_root(&self, seat_capacity: u8) -> Result<NativeField, String> {
        self.validate_rit(seat_capacity)?;
        let mut fields = vec![ConsoleField::new_domain_separator(
            SHOWDOWN_READY_RIT_CARDS_DOMAIN,
        )];
        fields.push(NativeField::from_u8(self.shared_prefix_len));
        fields.extend(self.board.into_iter().map(NativeField::from_u8));
        fields.extend(self.second_board.into_iter().map(NativeField::from_u8));
        for pair in self.hole_cards {
            fields.extend(pair.into_iter().map(NativeField::from_u8));
        }
        MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
    }

    pub fn rit_digest(&self, seat_capacity: u8) -> Result<NativeField, String> {
        let cards_root = self.rit_cards_root(seat_capacity)?;
        MainnetV0::hash_psd8(&[
            ConsoleField::new_domain_separator(SHOWDOWN_READY_RIT_OVERLAY_DOMAIN),
            self.opening_root,
            self.economic_state_root,
            self.table_id,
            NativeField::from_u32(self.hand_id),
            NativeField::from_u16(self.action_index),
            NativeField::from_u16(self.participant_mask),
            self.deck_lineage_root,
            self.reveal_schedule_root,
            NativeField::from_u8(self.shared_prefix_len),
            cards_root,
        ])
        .map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowdownTerminalWitness {
    pub pre_global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub pre_lifecycle: RevealLifecycle,
    pub post_lifecycle: TerminalLifecycle,
    pub rules: BettingRules,
    pub fee_config: FeeConfig,
    pub ready: ShowdownReadyOpening,
    pub async_transition: AsyncTransition,
}

pub type ShowdownTerminalRitWitness = ShowdownTerminalWitness;
pub type ShowdownTerminalRitPublicInputs = ShowdownTerminalPublicInputs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowdownTerminalTransition {
    pub post_global: BettingGlobal,
    pub post_seats: [SeatOpening; MAX_SEATS],
    pub post_lifecycle: TerminalLifecycle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowdownTerminalPublicInputs {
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
    pub winner_mask: u16,
    pub gross_pot: u64,
    pub rake: u64,
    pub operator_fee: u64,
    pub protocol_fee: u64,
    pub cards_root: NativeField,
    pub ranks_root: NativeField,
    pub payouts_root: NativeField,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub custody_commitment: NativeField,
    pub settlement_commitment: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl ShowdownTerminalPublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT] {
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
            NativeField::from_u16(self.winner_mask),
            NativeField::from_u64(self.gross_pot),
            NativeField::from_u64(self.rake),
            NativeField::from_u64(self.operator_fee),
            NativeField::from_u64(self.protocol_fee),
            self.cards_root,
            self.ranks_root,
            self.payouts_root,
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

#[derive(Debug, Clone)]
struct DerivedShowdown {
    post_global: BettingGlobal,
    post_seats: [SeatOpening; MAX_SEATS],
    post_lifecycle_value: TerminalLifecycle,
    winner_mask: u16,
    gross: u64,
    rake: u64,
    operator_fee: u64,
    protocol_fee: u64,
    pre_state: NativeField,
    post_state: NativeField,
    pre_lifecycle: NativeField,
    post_lifecycle: NativeField,
    cards_root: NativeField,
    ranks_root: NativeField,
    payouts_root: NativeField,
    pre_overlay: NativeField,
    post_overlay: NativeField,
    custody: NativeField,
    settlement: NativeField,
}

pub fn showdown_terminal_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(SHOWDOWN_TERMINAL_CIRCUIT_ID_DOMAIN)
}

pub fn showdown_terminal_rit_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(SHOWDOWN_TERMINAL_RIT_CIRCUIT_ID_DOMAIN)
}

fn card_rank(card: u8) -> u8 {
    card / 4 + 2
}

fn card_suit(card: u8) -> u8 {
    card % 4
}

fn encode_score(category: u8, kickers: [u8; 5]) -> u64 {
    kickers
        .into_iter()
        .fold(u64::from(category), |score, rank| {
            score * 15 + u64::from(rank)
        })
}

fn straight_high(present: &[bool; 15]) -> u8 {
    for high in (6..=14).rev() {
        if (0..5).all(|offset| present[usize::from(high - offset)]) {
            return high;
        }
    }
    if present[14] && present[2] && present[3] && present[4] && present[5] {
        return 5;
    }
    0
}

/// Canonical best-five score for seven distinct cards. Category order is high
/// card, pair, two pair, trips, straight, flush, full house, quads, straight
/// flush; base-15 kickers preserve lexicographic poker ordering.
pub fn evaluate_seven_cards(cards: [u8; 7]) -> Result<u64, String> {
    if cards.iter().any(|card| *card >= 52) {
        return Err("hand evaluator received an invalid card".into());
    }
    let mut sorted_cards = cards;
    sorted_cards.sort_unstable();
    if sorted_cards.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("hand evaluator received duplicate cards".into());
    }
    let mut rank_count = [0u8; 15];
    let mut suit_count = [0u8; 4];
    let mut suit_ranks = [[false; 15]; 4];
    for card in cards {
        let rank = card_rank(card);
        let suit = card_suit(card);
        rank_count[usize::from(rank)] += 1;
        suit_count[usize::from(suit)] += 1;
        suit_ranks[usize::from(suit)][usize::from(rank)] = true;
    }
    for suit in 0..4 {
        if suit_count[suit] >= 5 {
            let high = straight_high(&suit_ranks[suit]);
            if high != 0 {
                return Ok(encode_score(8, [high, 0, 0, 0, 0]));
            }
        }
    }
    if let Some(quad) = (2u8..=14)
        .rev()
        .find(|rank| rank_count[usize::from(*rank)] == 4)
    {
        let kicker = (2u8..=14)
            .rev()
            .find(|rank| *rank != quad && rank_count[usize::from(*rank)] != 0)
            .ok_or("quad hand has no kicker")?;
        return Ok(encode_score(7, [quad, kicker, 0, 0, 0]));
    }
    let trips = (2u8..=14)
        .rev()
        .filter(|rank| rank_count[usize::from(*rank)] >= 3)
        .collect::<Vec<_>>();
    if let Some(&trip) = trips.first() {
        if let Some(pair) = (2u8..=14)
            .rev()
            .find(|rank| *rank != trip && rank_count[usize::from(*rank)] >= 2)
        {
            return Ok(encode_score(6, [trip, pair, 0, 0, 0]));
        }
    }
    for suit in 0..4 {
        if suit_count[suit] >= 5 {
            let ranks = (2u8..=14)
                .rev()
                .filter(|rank| suit_ranks[suit][usize::from(*rank)])
                .take(5)
                .collect::<Vec<_>>();
            return Ok(encode_score(
                5,
                [ranks[0], ranks[1], ranks[2], ranks[3], ranks[4]],
            ));
        }
    }
    let mut present = [false; 15];
    for rank in 2..=14 {
        present[rank] = rank_count[rank] != 0;
    }
    let high = straight_high(&present);
    if high != 0 {
        return Ok(encode_score(4, [high, 0, 0, 0, 0]));
    }
    if let Some(&trip) = trips.first() {
        let kickers = (2u8..=14)
            .rev()
            .filter(|rank| *rank != trip && rank_count[usize::from(*rank)] != 0)
            .take(2)
            .collect::<Vec<_>>();
        return Ok(encode_score(3, [trip, kickers[0], kickers[1], 0, 0]));
    }
    let pairs = (2u8..=14)
        .rev()
        .filter(|rank| rank_count[usize::from(*rank)] >= 2)
        .collect::<Vec<_>>();
    if pairs.len() >= 2 {
        let kicker = (2u8..=14)
            .rev()
            .find(|rank| {
                *rank != pairs[0] && *rank != pairs[1] && rank_count[usize::from(*rank)] != 0
            })
            .ok_or("two-pair hand has no kicker")?;
        return Ok(encode_score(2, [pairs[0], pairs[1], kicker, 0, 0]));
    }
    if let Some(&pair) = pairs.first() {
        let kickers = (2u8..=14)
            .rev()
            .filter(|rank| *rank != pair && rank_count[usize::from(*rank)] != 0)
            .take(3)
            .collect::<Vec<_>>();
        return Ok(encode_score(
            1,
            [pair, kickers[0], kickers[1], kickers[2], 0],
        ));
    }
    let high = (2u8..=14)
        .rev()
        .filter(|rank| rank_count[usize::from(*rank)] != 0)
        .take(5)
        .collect::<Vec<_>>();
    Ok(encode_score(
        0,
        [high[0], high[1], high[2], high[3], high[4]],
    ))
}

fn fee_breakdown(gross: u64, config: &FeeConfig) -> Result<(u64, u64, u64), String> {
    config.validate()?;
    let uncapped = u64::try_from((u128::from(gross) * u128::from(config.rake_bps)) / 10_000)
        .map_err(|_| "showdown uncapped rake exceeds u64")?;
    let rake = uncapped.min(config.rake_cap);
    let operator =
        u64::try_from((u128::from(rake) * u128::from(config.operator_share_bps)) / 10_000)
            .map_err(|_| "showdown operator fee exceeds u64")?;
    Ok((rake, operator, rake - operator))
}

fn derive_side_pots(
    contributions: [u64; MAX_SEATS],
    live_mask: u16,
    ranks: [u64; MAX_SEATS],
    rake: u64,
) -> Result<([u64; MAX_SEATS], u16), String> {
    let mut levels = contributions
        .into_iter()
        .filter(|amount| *amount != 0)
        .collect::<Vec<_>>();
    levels.sort_unstable();
    levels.dedup();
    if levels.is_empty() {
        return Err("showdown has no contributed pot".into());
    }
    let main_level = levels[0];
    let main_count = contributions
        .iter()
        .filter(|amount| **amount >= main_level)
        .count() as u64;
    let main_gross = main_level
        .checked_mul(main_count)
        .ok_or("showdown main pot overflow")?;
    if rake > main_gross {
        return Err("showdown rake exceeds the deterministic main-pot charge".into());
    }
    let mut payouts = [0u64; MAX_SEATS];
    let mut winner_mask = 0u16;
    let mut previous = 0u64;
    for level in levels {
        let contributors = contributions
            .iter()
            .filter(|amount| **amount >= level)
            .count() as u64;
        let gross = level
            .checked_sub(previous)
            .and_then(|delta| delta.checked_mul(contributors))
            .ok_or("showdown side-pot layer overflow")?;
        let net = if previous == 0 {
            gross
                .checked_sub(rake)
                .ok_or("showdown rake exceeds main pot")?
        } else {
            gross
        };
        let eligible = (0..MAX_SEATS)
            .filter(|seat| live_mask & (1u16 << seat) != 0 && contributions[*seat] >= level)
            .collect::<Vec<_>>();
        if eligible.is_empty() {
            return Err("showdown contains an uncalled contribution layer".into());
        }
        let best = eligible
            .iter()
            .map(|seat| ranks[*seat])
            .max()
            .ok_or("showdown side pot has no rank")?;
        let winners = eligible
            .into_iter()
            .filter(|seat| ranks[*seat] == best)
            .collect::<Vec<_>>();
        let winner_count = winners.len() as u64;
        let share = net / winner_count;
        let remainder = usize::try_from(net % winner_count).map_err(|_| "remainder overflow")?;
        for (ordinal, seat) in winners.into_iter().enumerate() {
            payouts[seat] = payouts[seat]
                .checked_add(share + u64::from(ordinal < remainder))
                .ok_or("showdown payout overflow")?;
            winner_mask |= 1u16 << seat;
        }
        previous = level;
    }
    Ok((payouts, winner_mask))
}

fn distribute_layer(
    payouts: &mut [u64; MAX_SEATS],
    amount: u64,
    eligible: &[usize],
    ranks: &[u64; MAX_SEATS],
) -> Result<u16, String> {
    let best = eligible
        .iter()
        .map(|seat| ranks[*seat])
        .max()
        .ok_or("RIT side pot has no eligible rank")?;
    let winners = eligible
        .iter()
        .copied()
        .filter(|seat| ranks[*seat] == best)
        .collect::<Vec<_>>();
    if winners.is_empty() {
        return Err("RIT side pot has no winner".into());
    }
    let share = amount / winners.len() as u64;
    let remainder = amount % winners.len() as u64;
    let mut mask = 0u16;
    for (ordinal, seat) in winners.into_iter().enumerate() {
        payouts[seat] = payouts[seat]
            .checked_add(share + u64::from((ordinal as u64) < remainder))
            .ok_or("RIT payout overflow")?;
        mask |= 1u16 << seat;
    }
    Ok(mask)
}

fn derive_side_pots_rit(
    contributions: [u64; MAX_SEATS],
    live_mask: u16,
    primary_ranks: [u64; MAX_SEATS],
    secondary_ranks: [u64; MAX_SEATS],
    rake: u64,
) -> Result<([u64; MAX_SEATS], u16), String> {
    let mut levels = contributions
        .into_iter()
        .filter(|amount| *amount != 0)
        .collect::<Vec<_>>();
    levels.sort_unstable();
    levels.dedup();
    if levels.is_empty() {
        return Err("RIT showdown has no contributed pot".into());
    }
    let mut payouts = [0u64; MAX_SEATS];
    let mut winner_mask = 0u16;
    let mut previous = 0u64;
    for level in levels {
        let contributors = contributions
            .iter()
            .filter(|amount| **amount >= level)
            .count() as u64;
        let gross = level
            .checked_sub(previous)
            .and_then(|delta| delta.checked_mul(contributors))
            .ok_or("RIT side-pot layer overflow")?;
        let net = if previous == 0 {
            gross.checked_sub(rake).ok_or("RIT rake exceeds main pot")?
        } else {
            gross
        };
        let eligible = (0..MAX_SEATS)
            .filter(|seat| live_mask & (1u16 << seat) != 0 && contributions[*seat] >= level)
            .collect::<Vec<_>>();
        if eligible.is_empty() {
            return Err("RIT showdown contains an uncalled contribution layer".into());
        }
        let primary = net / 2 + net % 2;
        let secondary = net / 2;
        winner_mask |= distribute_layer(&mut payouts, primary, &eligible, &primary_ranks)?;
        winner_mask |= distribute_layer(&mut payouts, secondary, &eligible, &secondary_ranks)?;
        previous = level;
    }
    Ok((payouts, winner_mask))
}

fn rit_ranks_root(
    primary: &[u64; MAX_SEATS],
    secondary: &[u64; MAX_SEATS],
) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(
        SHOWDOWN_RIT_RANKS_DOMAIN,
    )];
    fields.extend(primary.iter().copied().map(NativeField::from_u64));
    fields.extend(secondary.iter().copied().map(NativeField::from_u64));
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

fn vector_root(domain_name: &str, values: &[u64; MAX_SEATS]) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(domain_name)];
    fields.extend(values.iter().copied().map(NativeField::from_u64));
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

fn closed_overlay(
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

fn derive_showdown(
    witness: &ShowdownTerminalWitness,
    rit: bool,
) -> Result<DerivedShowdown, String> {
    let pre = witness.pre_global;
    hash_reveal_global_native(&pre)?;
    witness.pre_lifecycle.validate()?;
    witness.rules.validate()?;
    witness.fee_config.validate()?;
    if rit {
        witness.ready.validate_rit(pre.seat_capacity)?;
    } else {
        witness.ready.validate(pre.seat_capacity)?;
    }
    let canonical_runout = if rit {
        pre.runout_count == 2
            && pre.shared_prefix_len == witness.ready.shared_prefix_len
            && pre.shared_prefix_len < 5
            && pre.second_board_cards_count == 5
            && witness.rules.rit_mode == 1
    } else {
        pre.runout_count == 1 && pre.shared_prefix_len == 0 && pre.second_board_cards_count == 0
    };
    if pre.street != 5
        || pre.reveal_phase != 5
        || pre.community_cards_count != 5
        || !canonical_runout
        || pre.current_bet != 0
        || pre.min_raise != 0
        || hash_rules_native(&witness.rules)? != pre.rules_root
        || witness.rules.table_id != pre.table_id
        || witness.rules.max_players != pre.seat_capacity
        || witness.ready.table_id != pre.table_id
        || witness.ready.hand_id != pre.hand_id
        || witness.ready.participant_mask != pre.dealt_mask
        || witness.ready.economic_state_root == NativeField::from_u64(0)
        || witness.pre_lifecycle.table_id != pre.table_id
        || witness.pre_lifecycle.hand_id != pre.hand_id
        || witness.pre_lifecycle.call_seq != pre.call_seq
        || witness.pre_lifecycle.phase != 5
        || witness.pre_lifecycle.action_index != witness.ready.action_index
        || witness.pre_lifecycle.timeout_blocks != witness.rules.reveal_timeout_blocks
    {
        return Err("showdown pre-state is not a canonical single-runout river".into());
    }
    let capacity = usize::from(pre.seat_capacity);
    let mut contributions = [0u64; MAX_SEATS];
    let mut bets = [0u64; MAX_SEATS];
    let mut stack_sum = 0u64;
    let mut contribution_sum = 0u64;
    let mut addon_sum = 0u64;
    for (index, seat) in witness.seats.iter().enumerate() {
        let in_capacity = index < capacity;
        let bit = 1u16 << index;
        let occupied = in_capacity && pre.occupied_mask & bit != 0;
        if seat.occupied != occupied
            || (pre.live_mask & bit != 0) != (seat.occupied && !seat.folded)
            || (pre.active_mask & bit != 0)
                != (seat.occupied && !seat.folded && !seat.all_in && seat.status == 2)
            || seat.bet != 0
            || (!seat.occupied
                && (seat.address_commitment != NativeField::from_u64(0)
                    || seat.key_commitment != NativeField::from_u64(0)
                    || seat.stack != 0
                    || seat.total_bet != 0
                    || seat.pending_addon != 0
                    || seat.status != 0
                    || seat.folded
                    || seat.all_in))
        {
            return Err("showdown seat openings differ from authenticated masks".into());
        }
        contributions[index] = seat.total_bet;
        bets[index] = seat.bet;
        stack_sum = stack_sum
            .checked_add(seat.stack)
            .ok_or("stack sum overflow")?;
        contribution_sum = contribution_sum
            .checked_add(seat.total_bet)
            .ok_or("contribution sum overflow")?;
        addon_sum = addon_sum
            .checked_add(seat.pending_addon)
            .ok_or("addon sum overflow")?;
    }
    if pre.live_mask.count_ones() < 2
        || pre.pot != contribution_sum
        || stack_sum
            .checked_add(contribution_sum)
            .and_then(|value| value.checked_add(addon_sum))
            != Some(pre.chip_pool)
        || pre.cards_dealt
            != u8::try_from(
                pre.dealt_mask.count_ones() * 2
                    + if rit {
                        10 - u32::from(pre.shared_prefix_len)
                    } else {
                        5
                    },
            )
            .map_err(|_| "showdown card count overflow")?
    {
        return Err("showdown pot, chip pool, or card schedule is inconsistent".into());
    }
    let pre_state = compose_state_root_native(
        hash_reveal_global_native(&pre)?,
        compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?,
        hash_bet_vector_native(pre.seat_capacity, &bets)?,
    )?;
    let ready_overlay = if rit {
        witness.ready.rit_digest(pre.seat_capacity)?
    } else {
        witness.ready.digest(pre.seat_capacity)?
    };
    if witness.ready.economic_state_root != pre_state
        || witness.pre_lifecycle.overlay_root != ready_overlay
    {
        return Err("showdown READY overlay is spliced from the economic state".into());
    }
    let mut ranks = [0u64; MAX_SEATS];
    let mut secondary_ranks = [0u64; MAX_SEATS];
    for seat in 0..capacity {
        if pre.live_mask & (1u16 << seat) != 0 {
            ranks[seat] = evaluate_seven_cards([
                witness.ready.hole_cards[seat][0],
                witness.ready.hole_cards[seat][1],
                witness.ready.board[0],
                witness.ready.board[1],
                witness.ready.board[2],
                witness.ready.board[3],
                witness.ready.board[4],
            ])?;
            if rit {
                secondary_ranks[seat] = evaluate_seven_cards([
                    witness.ready.hole_cards[seat][0],
                    witness.ready.hole_cards[seat][1],
                    witness.ready.second_board[0],
                    witness.ready.second_board[1],
                    witness.ready.second_board[2],
                    witness.ready.second_board[3],
                    witness.ready.second_board[4],
                ])?;
            }
        }
    }
    let (rake, operator_fee, protocol_fee) = fee_breakdown(contribution_sum, &witness.fee_config)?;
    let (payouts, winner_mask) = if rit {
        derive_side_pots_rit(contributions, pre.live_mask, ranks, secondary_ranks, rake)?
    } else {
        derive_side_pots(contributions, pre.live_mask, ranks, rake)?
    };
    let payout_sum = payouts
        .iter()
        .try_fold(0u64, |sum, payout| sum.checked_add(*payout))
        .ok_or("showdown payout sum overflow")?;
    if payout_sum != contribution_sum - rake {
        return Err("showdown payouts do not equal the net pot".into());
    }
    let mut post_seats = witness.seats;
    let mut occupied_mask = 0u16;
    let mut post_stack_sum = 0u64;
    for (index, seat) in post_seats.iter_mut().enumerate().take(capacity) {
        let merged = seat
            .stack
            .checked_add(payouts[index])
            .and_then(|value| value.checked_add(seat.pending_addon))
            .ok_or("showdown post stack overflow")?;
        if seat.occupied && merged != 0 {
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
                .ok_or("showdown post stack sum overflow")?;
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
        return Err("showdown post stacks do not reconcile to chip pool".into());
    }
    let post_global = BettingGlobal {
        call_seq: pre
            .call_seq
            .checked_add(1)
            .ok_or("showdown sequence overflow")?,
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
    let post_state = compose_state_root_native(
        hash_terminal_global_native(&post_global)?,
        compute_full_seat_root_native(&post_seats, post_global.seat_capacity)?,
        hash_bet_vector_native(post_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let cards_root = if rit {
        witness.ready.rit_cards_root(pre.seat_capacity)?
    } else {
        witness.ready.cards_root(pre.seat_capacity)?
    };
    let ranks_root = if rit {
        rit_ranks_root(&ranks, &secondary_ranks)?
    } else {
        vector_root(SHOWDOWN_RANKS_DOMAIN, &ranks)?
    };
    let payouts_root = vector_root(SHOWDOWN_PAYOUTS_DOMAIN, &payouts)?;
    let mut custody_fields = vec![
        ConsoleField::new_domain_separator(if rit {
            SHOWDOWN_RIT_CUSTODY_DOMAIN
        } else {
            SHOWDOWN_CUSTODY_DOMAIN
        }),
        pre.table_id,
        NativeField::from_u32(pre.hand_id),
        NativeField::from_u32(post_global.call_seq),
        NativeField::from_u64(contribution_sum),
        NativeField::from_u64(rake),
        NativeField::from_u64(operator_fee),
        NativeField::from_u64(protocol_fee),
        payouts_root,
        witness.fee_config.operator_recipient,
        witness.fee_config.protocol_recipient,
    ];
    for seat in &post_seats {
        custody_fields.extend([
            seat.address_commitment,
            NativeField::from_u64(seat.stack),
            NativeField::from_u8(u8::from(seat.occupied)),
        ]);
    }
    let custody = MainnetV0::hash_psd8(&custody_fields).map_err(|error| error.to_string())?;
    let settlement = MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(if rit {
            SHOWDOWN_RIT_SETTLEMENT_DOMAIN
        } else {
            SHOWDOWN_SETTLEMENT_DOMAIN
        }),
        pre.table_id,
        NativeField::from_u32(pre.hand_id),
        NativeField::from_u32(post_global.call_seq),
        pre_state,
        post_state,
        cards_root,
        ranks_root,
        payouts_root,
        custody,
        NativeField::from_u64(contribution_sum),
        NativeField::from_u64(rake),
    ])
    .map_err(|error| error.to_string())?;
    let expected_lifecycle = TerminalLifecycle {
        table_id: pre.table_id,
        hand_id: pre.hand_id,
        call_seq: post_global.call_seq,
        phase: 6,
        settlement_commitment: settlement,
        custody_commitment: custody,
    };
    let pre_lifecycle = hash_reveal_lifecycle_native(&witness.pre_lifecycle)?;
    let post_lifecycle = hash_terminal_lifecycle_native(&expected_lifecycle)?;
    let pre_overlay = ready_overlay;
    let post_overlay = closed_overlay(pre.table_id, pre.hand_id, post_global.call_seq, settlement)?;
    Ok(DerivedShowdown {
        post_global,
        post_seats,
        post_lifecycle_value: expected_lifecycle,
        winner_mask,
        gross: contribution_sum,
        rake,
        operator_fee,
        protocol_fee,
        pre_state,
        post_state,
        pre_lifecycle,
        post_lifecycle,
        cards_root,
        ranks_root,
        payouts_root,
        pre_overlay,
        post_overlay,
        custody,
        settlement,
    })
}

pub fn derive_showdown_terminal_public_inputs(
    witness: &ShowdownTerminalWitness,
    manifest_digest: NativeField,
) -> Result<ShowdownTerminalPublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0)
        || witness.async_transition.manifest_digest != manifest_digest
    {
        return Err("showdown manifest is not canonical".into());
    }
    let derived = derive_showdown(witness, false)?;
    if witness.post_lifecycle != derived.post_lifecycle_value {
        return Err("showdown terminal lifecycle differs from derived settlement".into());
    }
    let transition = &witness.async_transition;
    transition.validate()?;
    if transition.circuit_id != showdown_terminal_circuit_id()
        || transition.table_id != witness.pre_global.table_id
        || transition.hand_id != witness.pre_global.hand_id
        || transition.pre_call_seq != witness.pre_global.call_seq
        || transition.post_call_seq != derived.post_global.call_seq
        || transition.pre_state_root != derived.pre_state
        || transition.post_state_root != derived.post_state
        || transition.pre_lifecycle_root != derived.pre_lifecycle
        || transition.post_lifecycle_root != derived.post_lifecycle
        || transition.pre_overlay_root != derived.pre_overlay
        || transition.post_overlay_root != derived.post_overlay
        || transition.timeout_blocks != 1
    {
        return Err("showdown async transition differs from derived boundary".into());
    }
    let mut public = ShowdownTerminalPublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: showdown_terminal_circuit_id(),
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
        winner_mask: derived.winner_mask,
        gross_pot: derived.gross,
        rake: derived.rake,
        operator_fee: derived.operator_fee,
        protocol_fee: derived.protocol_fee,
        cards_root: derived.cards_root,
        ranks_root: derived.ranks_root,
        payouts_root: derived.payouts_root,
        pre_overlay_root: derived.pre_overlay,
        post_overlay_root: derived.post_overlay,
        custody_commitment: derived.custody,
        settlement_commitment: derived.settlement,
        timeout_blocks: 1,
        transition_commitment: witness.async_transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    let mut fields = vec![ConsoleField::new_domain_separator(
        SHOWDOWN_TERMINAL_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..27].iter().copied());
    public.nullifier = MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())?;
    Ok(public)
}

/// Complete the proof-bound lifecycle and transition from the authenticated
/// economic state and READY card opening. This is a native adapter helper; the
/// resulting witness remains fully re-derived and checked by the circuit.
pub fn complete_showdown_terminal_witness(
    witness: &mut ShowdownTerminalWitness,
    manifest_digest: NativeField,
) -> Result<ShowdownTerminalTransition, String> {
    if manifest_digest == NativeField::from_u64(0) {
        return Err("showdown manifest is zero".into());
    }
    let derived = derive_showdown(witness, false)?;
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
        pre_overlay_root: derived.pre_overlay,
        post_overlay_root: derived.post_overlay,
        timeout_blocks: 1,
        circuit_id: showdown_terminal_circuit_id(),
        manifest_digest,
    };
    Ok(ShowdownTerminalTransition {
        post_global: derived.post_global,
        post_seats: derived.post_seats,
        post_lifecycle: derived.post_lifecycle_value,
    })
}

pub fn validate_showdown_terminal_native(
    public: &ShowdownTerminalPublicInputs,
    witness: &ShowdownTerminalWitness,
) -> Result<(), String> {
    let expected = derive_showdown_terminal_public_inputs(witness, public.manifest_digest)?;
    if &expected != public || public.nullifier == NativeField::from_u64(0) {
        return Err("showdown public statement differs from its openings".into());
    }
    Ok(())
}

pub fn derive_showdown_terminal_rit_public_inputs(
    witness: &ShowdownTerminalRitWitness,
    manifest_digest: NativeField,
) -> Result<ShowdownTerminalRitPublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0)
        || witness.async_transition.manifest_digest != manifest_digest
    {
        return Err("RIT showdown manifest is not canonical".into());
    }
    let derived = derive_showdown(witness, true)?;
    if witness.post_lifecycle != derived.post_lifecycle_value {
        return Err("RIT showdown terminal lifecycle differs from settlement".into());
    }
    let transition = &witness.async_transition;
    transition.validate()?;
    if transition.circuit_id != showdown_terminal_rit_circuit_id()
        || transition.table_id != witness.pre_global.table_id
        || transition.hand_id != witness.pre_global.hand_id
        || transition.pre_call_seq != witness.pre_global.call_seq
        || transition.post_call_seq != derived.post_global.call_seq
        || transition.pre_state_root != derived.pre_state
        || transition.post_state_root != derived.post_state
        || transition.pre_lifecycle_root != derived.pre_lifecycle
        || transition.post_lifecycle_root != derived.post_lifecycle
        || transition.pre_overlay_root != derived.pre_overlay
        || transition.post_overlay_root != derived.post_overlay
        || transition.timeout_blocks != 1
    {
        return Err("RIT showdown transition differs from derived settlement".into());
    }
    let mut public = ShowdownTerminalPublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: showdown_terminal_rit_circuit_id(),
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
        winner_mask: derived.winner_mask,
        gross_pot: derived.gross,
        rake: derived.rake,
        operator_fee: derived.operator_fee,
        protocol_fee: derived.protocol_fee,
        cards_root: derived.cards_root,
        ranks_root: derived.ranks_root,
        payouts_root: derived.payouts_root,
        pre_overlay_root: derived.pre_overlay,
        post_overlay_root: derived.post_overlay,
        custody_commitment: derived.custody,
        settlement_commitment: derived.settlement,
        timeout_blocks: 1,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    let mut fields = vec![ConsoleField::new_domain_separator(
        SHOWDOWN_TERMINAL_RIT_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..27].iter().copied());
    public.nullifier = MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())?;
    Ok(public)
}

pub fn complete_showdown_terminal_rit_witness(
    witness: &mut ShowdownTerminalRitWitness,
    manifest_digest: NativeField,
) -> Result<ShowdownTerminalTransition, String> {
    if manifest_digest == NativeField::from_u64(0) {
        return Err("RIT showdown manifest is zero".into());
    }
    let derived = derive_showdown(witness, true)?;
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
        pre_overlay_root: derived.pre_overlay,
        post_overlay_root: derived.post_overlay,
        timeout_blocks: 1,
        circuit_id: showdown_terminal_rit_circuit_id(),
        manifest_digest,
    };
    Ok(ShowdownTerminalTransition {
        post_global: derived.post_global,
        post_seats: derived.post_seats,
        post_lifecycle: derived.post_lifecycle_value,
    })
}

pub fn validate_showdown_terminal_rit_native(
    public: &ShowdownTerminalRitPublicInputs,
    witness: &ShowdownTerminalRitWitness,
) -> Result<(), String> {
    let expected = derive_showdown_terminal_rit_public_inputs(witness, public.manifest_digest)?;
    if &expected != public || public.nullifier == NativeField::from_u64(0) {
        return Err("RIT showdown public statement differs from its openings".into());
    }
    Ok(())
}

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
const PI_WINNERS: usize = 13;
const PI_GROSS: usize = 14;
const PI_RAKE: usize = 15;
const PI_OPERATOR_FEE: usize = 16;
const PI_PROTOCOL_FEE: usize = 17;
const PI_CARDS: usize = 18;
const PI_RANKS: usize = 19;
const PI_PAYOUTS: usize = 20;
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

fn rank_of(card: &U8<E>) -> U8<E> {
    card / u8_constant(4) + u8_constant(2)
}

fn suit_of(card: &U8<E>) -> U8<E> {
    card % u8_constant(4)
}

fn encode_rank(category: u8, kickers: &[U8<E>; 5]) -> U64<E> {
    kickers.iter().fold(
        U64::constant(ConsoleU64::new(u64::from(category))),
        |score, rank| {
            score
                .mul_checked(&U64::constant(ConsoleU64::new(15)))
                .add_checked(&U64::from_bits_le(&rank.to_bits_le()))
        },
    )
}

fn seven_card_rank(cards: &[U8<E>; 7]) -> U64<E> {
    let ranks = cards.iter().map(rank_of).collect::<Vec<_>>();
    let suits = cards.iter().map(suit_of).collect::<Vec<_>>();
    let mut counts = Vec::with_capacity(13);
    let mut present = Vec::with_capacity(13);
    for rank in 2u8..=14 {
        let count = ranks.iter().fold(U8::zero(), |sum, actual| {
            sum.add_checked(&U8::ternary(
                &actual.is_equal(&u8_constant(rank)),
                &U8::one(),
                &U8::zero(),
            ))
        });
        present.push(count.is_not_equal(&U8::zero()));
        counts.push(count);
    }
    let mut straight = Boolean::constant(false);
    let mut straight_high = U8::zero();
    for high in 5u8..=14 {
        let sequence = if high == 5 {
            [14, 2, 3, 4, 5]
        } else {
            [high - 4, high - 3, high - 2, high - 1, high]
        };
        let sequence_present = sequence.iter().fold(Boolean::constant(true), |all, rank| {
            all & present[usize::from(*rank - 2)].clone()
        });
        straight_high = U8::ternary(&sequence_present, &u8_constant(high), &straight_high);
        straight |= sequence_present;
    }

    let mut flush = Boolean::constant(false);
    let mut flush_ranks = [U8::zero(), U8::zero(), U8::zero(), U8::zero(), U8::zero()];
    let mut straight_flush = Boolean::constant(false);
    let mut straight_flush_high = U8::zero();
    for suit in 0u8..4 {
        let suit_matches = suits
            .iter()
            .map(|actual| actual.is_equal(&u8_constant(suit)))
            .collect::<Vec<_>>();
        let suit_count = suit_matches.iter().fold(U8::zero(), |sum, bit| {
            sum.add_checked(&U8::ternary(bit, &U8::one(), &U8::zero()))
        });
        let is_flush = suit_count.is_greater_than_or_equal(&u8_constant(5));
        flush |= is_flush.clone();
        let mut filled = U8::zero();
        for rank in (2u8..=14).rev() {
            let in_suit = suit_matches.iter().enumerate().fold(
                Boolean::constant(false),
                |found, (index, matches)| {
                    found | (matches & &ranks[index].is_equal(&u8_constant(rank)))
                },
            );
            for slot in 0u8..5 {
                let use_slot = &is_flush & &in_suit & &filled.is_equal(&u8_constant(slot));
                flush_ranks[usize::from(slot)] = U8::ternary(
                    &use_slot,
                    &u8_constant(rank),
                    &flush_ranks[usize::from(slot)],
                );
            }
            filled = filled.add_checked(&U8::ternary(&in_suit, &U8::one(), &U8::zero()));
        }
        for high in 5u8..=14 {
            let sequence = if high == 5 {
                [14, 2, 3, 4, 5]
            } else {
                [high - 4, high - 3, high - 2, high - 1, high]
            };
            let sequence_present = sequence.iter().fold(Boolean::constant(true), |all, rank| {
                let rank_in_suit = suit_matches.iter().enumerate().fold(
                    Boolean::constant(false),
                    |found, (index, matches)| {
                        found | (matches & &ranks[index].is_equal(&u8_constant(*rank)))
                    },
                );
                all & rank_in_suit
            });
            straight_flush_high =
                U8::ternary(&sequence_present, &u8_constant(high), &straight_flush_high);
            straight_flush |= sequence_present;
        }
    }

    let mut quad = U8::zero();
    let mut trip = U8::zero();
    let mut pair_high = U8::zero();
    let mut pair_low = U8::zero();
    for rank in 2u8..=14 {
        let count = &counts[usize::from(rank - 2)];
        let is_quad = count.is_equal(&u8_constant(4));
        let is_trip = count.is_equal(&u8_constant(3));
        let is_pair = count.is_greater_than_or_equal(&u8_constant(2));
        quad = U8::ternary(&is_quad, &u8_constant(rank), &quad);
        trip = U8::ternary(&is_trip, &u8_constant(rank), &trip);
        pair_low = U8::ternary(&is_pair, &pair_high, &pair_low);
        pair_high = U8::ternary(&is_pair, &u8_constant(rank), &pair_high);
    }
    let mut distinct_desc = [U8::zero(), U8::zero(), U8::zero(), U8::zero(), U8::zero()];
    let mut filled = U8::zero();
    for rank in (2u8..=14).rev() {
        let rank_present = present[usize::from(rank - 2)].clone();
        for slot in 0u8..5 {
            let use_slot = &rank_present & &filled.is_equal(&u8_constant(slot));
            distinct_desc[usize::from(slot)] = U8::ternary(
                &use_slot,
                &u8_constant(rank),
                &distinct_desc[usize::from(slot)],
            );
        }
        filled = filled.add_checked(&U8::ternary(&rank_present, &U8::one(), &U8::zero()));
    }
    let mut quad_kicker = U8::zero();
    let mut trip_kickers = [U8::zero(), U8::zero()];
    let mut pair_kickers = [U8::zero(), U8::zero(), U8::zero()];
    let mut two_pair_kicker = U8::zero();
    let mut full_house_pair = U8::zero();
    let mut trip_filled = U8::zero();
    let mut pair_filled = U8::zero();
    for rank in (2u8..=14).rev() {
        let rank_present = present[usize::from(rank - 2)].clone();
        let not_quad = u8_constant(rank).is_not_equal(&quad);
        quad_kicker = U8::ternary(
            &(&rank_present & &not_quad & &quad_kicker.is_equal(&U8::zero())),
            &u8_constant(rank),
            &quad_kicker,
        );
        let trip_candidate = &rank_present & &u8_constant(rank).is_not_equal(&trip);
        for slot in 0u8..2 {
            let use_slot = &trip_candidate & &trip_filled.is_equal(&u8_constant(slot));
            trip_kickers[usize::from(slot)] = U8::ternary(
                &use_slot,
                &u8_constant(rank),
                &trip_kickers[usize::from(slot)],
            );
        }
        trip_filled =
            trip_filled.add_checked(&U8::ternary(&trip_candidate, &U8::one(), &U8::zero()));
        let pair_candidate = &rank_present & &u8_constant(rank).is_not_equal(&pair_high);
        for slot in 0u8..3 {
            let use_slot = &pair_candidate & &pair_filled.is_equal(&u8_constant(slot));
            pair_kickers[usize::from(slot)] = U8::ternary(
                &use_slot,
                &u8_constant(rank),
                &pair_kickers[usize::from(slot)],
            );
        }
        pair_filled =
            pair_filled.add_checked(&U8::ternary(&pair_candidate, &U8::one(), &U8::zero()));
        let outside_two_pair = &rank_present
            & &u8_constant(rank).is_not_equal(&pair_high)
            & &u8_constant(rank).is_not_equal(&pair_low)
            & &two_pair_kicker.is_equal(&U8::zero());
        two_pair_kicker = U8::ternary(&outside_two_pair, &u8_constant(rank), &two_pair_kicker);
        let pair_for_house = counts[usize::from(rank - 2)]
            .is_greater_than_or_equal(&u8_constant(2))
            & u8_constant(rank).is_not_equal(&trip)
            & full_house_pair.is_equal(&U8::zero());
        full_house_pair = U8::ternary(&pair_for_house, &u8_constant(rank), &full_house_pair);
    }
    let has_quad = quad.is_not_equal(&U8::zero());
    let full_house = trip.is_not_equal(&U8::zero()) & full_house_pair.is_not_equal(&U8::zero());
    let has_trip = trip.is_not_equal(&U8::zero());
    let two_pair = pair_low.is_not_equal(&U8::zero());
    let pair = pair_high.is_not_equal(&U8::zero());
    let high_score = encode_rank(0, &distinct_desc);
    let pair_score = encode_rank(
        1,
        &[
            pair_high.clone(),
            pair_kickers[0].clone(),
            pair_kickers[1].clone(),
            pair_kickers[2].clone(),
            U8::zero(),
        ],
    );
    let two_pair_score = encode_rank(
        2,
        &[
            pair_high.clone(),
            pair_low.clone(),
            two_pair_kicker,
            U8::zero(),
            U8::zero(),
        ],
    );
    let trip_score = encode_rank(
        3,
        &[
            trip.clone(),
            trip_kickers[0].clone(),
            trip_kickers[1].clone(),
            U8::zero(),
            U8::zero(),
        ],
    );
    let straight_score = encode_rank(
        4,
        &[
            straight_high.clone(),
            U8::zero(),
            U8::zero(),
            U8::zero(),
            U8::zero(),
        ],
    );
    let flush_score = encode_rank(5, &flush_ranks);
    let full_house_score = encode_rank(
        6,
        &[
            trip.clone(),
            full_house_pair,
            U8::zero(),
            U8::zero(),
            U8::zero(),
        ],
    );
    let quad_score = encode_rank(7, &[quad, quad_kicker, U8::zero(), U8::zero(), U8::zero()]);
    let straight_flush_score = encode_rank(
        8,
        &[
            straight_flush_high,
            U8::zero(),
            U8::zero(),
            U8::zero(),
            U8::zero(),
        ],
    );
    let score = U64::ternary(&pair, &pair_score, &high_score);
    let score = U64::ternary(&two_pair, &two_pair_score, &score);
    let score = U64::ternary(&has_trip, &trip_score, &score);
    let score = U64::ternary(&straight, &straight_score, &score);
    let score = U64::ternary(&flush, &flush_score, &score);
    let score = U64::ternary(&full_house, &full_house_score, &score);
    let score = U64::ternary(&has_quad, &quad_score, &score);
    U64::ternary(&straight_flush, &straight_flush_score, &score)
}

fn vector_root_circuit(domain_name: &str, values: &[U64<E>]) -> CircuitField {
    let mut fields = vec![domain(domain_name)];
    fields.extend(values.iter().map(U64::to_field));
    E::hash_psd8(&fields)
}

fn emit_constraints(public: &[CircuitField], witness: &ShowdownTerminalWitness, rit: bool) {
    debug_assert_eq!(public.len(), SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT);
    assert_eq(
        public[PI_PROTOCOL].clone(),
        constant(u64::from(PROTOCOL_VERSION)),
    );
    assert_eq(
        public[PI_CIRCUIT].clone(),
        domain(if rit {
            SHOWDOWN_TERMINAL_RIT_CIRCUIT_ID_DOMAIN
        } else {
            SHOWDOWN_TERMINAL_CIRCUIT_ID_DOMAIN
        }),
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
        PI_CARDS,
        PI_RANKS,
        PI_PAYOUTS,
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
    constrain_reveal_global(&pre);
    for (actual, expected) in [
        (pre.table_id.clone(), public[PI_TABLE].clone()),
        (pre.hand_id.to_field(), public[PI_HAND].clone()),
        (pre.call_seq.to_field(), public[PI_PRE_SEQ].clone()),
        (pre.rules_root.clone(), public[PI_RULES].clone()),
    ] {
        assert_eq(actual, expected);
    }
    assert_eq(pre.street.to_field(), constant(5));
    assert_eq(pre.community_cards_count.to_field(), constant(5));
    assert_eq(
        pre.runout_count.to_field(),
        constant(if rit { 2 } else { 1 }),
    );
    assert_eq(
        pre.second_board_cards_count.to_field(),
        constant(if rit { 5 } else { 0 }),
    );
    if rit {
        assert_true(&pre.shared_prefix_len.is_less_than(&u8_constant(5)));
    } else {
        assert_eq(pre.shared_prefix_len.to_field(), CircuitField::zero());
    }

    let rules = inject_rules(&witness.rules);
    constrain_rules(&rules);
    assert_eq(hash_rules(&rules), public[PI_RULES].clone());
    assert_eq(rules.table_id.clone(), pre.table_id.clone());
    assert_eq(rules.max_players.to_field(), pre.seat_capacity.to_field());
    if rit {
        assert_eq(rules.rit_mode.to_field(), constant(1));
    }
    let fee = inject_fee_config(&witness.fee_config);
    constrain_fee_config(&fee);
    assert_eq(hash_fee_config(&fee), public[PI_FEE].clone());

    let board = witness
        .ready
        .board
        .map(|card| U8::new(Mode::Private, ConsoleU8::new(card)));
    let second_board = witness
        .ready
        .second_board
        .map(|card| U8::new(Mode::Private, ConsoleU8::new(card)));
    let ready_shared = U8::<E>::new(
        Mode::Private,
        ConsoleU8::new(witness.ready.shared_prefix_len),
    );
    let hole = witness
        .ready
        .hole_cards
        .map(|pair| pair.map(|card| U8::new(Mode::Private, ConsoleU8::new(card))));
    let participant_bits = pre.dealt_mask.to_bits_le();
    let ready_table = CircuitField::new(Mode::Private, witness.ready.table_id);
    let ready_hand = U32::<E>::new(
        Mode::Private,
        snarkvm_console::types::U32::new(witness.ready.hand_id),
    );
    let ready_economic = CircuitField::new(Mode::Private, witness.ready.economic_state_root);
    let ready_participants = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.ready.participant_mask),
    );
    assert_eq(ready_table, pre.table_id.clone());
    assert_eq(ready_hand.to_field(), pre.hand_id.to_field());
    assert_eq(ready_participants.to_field(), pre.dealt_mask.to_field());
    for card in &board {
        assert_true(&card.is_less_than(&u8_constant(52)));
    }
    if rit {
        assert_eq(ready_shared.to_field(), pre.shared_prefix_len.to_field());
        for (index, card) in second_board.iter().enumerate() {
            assert_true(&card.is_less_than(&u8_constant(52)));
            let shared = u8_constant(index as u8).is_less_than(&ready_shared);
            assert_equal_when(&shared, card.to_field(), board[index].to_field());
        }
    } else {
        assert_eq(ready_shared.to_field(), CircuitField::zero());
        for card in &second_board {
            assert_eq(card.to_field(), constant(u64::from(NO_CARD)));
        }
    }
    let mut all_cards = board
        .iter()
        .cloned()
        .map(|card| (Boolean::constant(true), card))
        .collect::<Vec<_>>();
    if rit {
        for (index, card) in second_board.iter().enumerate() {
            let unique_suffix = ready_shared.is_less_than_or_equal(&u8_constant(index as u8));
            all_cards.push((unique_suffix, card.clone()));
        }
    }
    for seat in 0..MAX_SEATS {
        let participates = participant_bits[seat].clone();
        for card in &hole[seat] {
            assert_equal_when(
                &participates.clone().not(),
                card.to_field(),
                constant(u64::from(NO_CARD)),
            );
            assert_true(&(&participates.clone().not() | &card.is_less_than(&u8_constant(52))));
            all_cards.push((participates.clone(), card.clone()));
        }
    }
    for left in 0..all_cards.len() {
        for right in left + 1..all_cards.len() {
            assert_true(
                &(&all_cards[left].0.clone().not()
                    | &all_cards[right].0.clone().not()
                    | &all_cards[left].1.is_not_equal(&all_cards[right].1)),
            );
        }
    }
    let mut card_fields = vec![domain(if rit {
        SHOWDOWN_READY_RIT_CARDS_DOMAIN
    } else {
        SHOWDOWN_READY_CARDS_DOMAIN
    })];
    if rit {
        card_fields.push(ready_shared.to_field());
    }
    card_fields.extend(board.iter().map(U8::to_field));
    if rit {
        card_fields.extend(second_board.iter().map(U8::to_field));
    }
    for pair in &hole {
        card_fields.extend(pair.iter().map(U8::to_field));
    }
    let cards_root = E::hash_psd8(&card_fields);
    assert_eq(cards_root.clone(), public[PI_CARDS].clone());

    let seats = inject_seats(&witness.seats);
    let occupied = pre.occupied_mask.to_bits_le();
    let live = pre.live_mask.to_bits_le();
    let active = pre.active_mask.to_bits_le();
    let mut stacks = U64::<E>::zero();
    let mut gross = U64::<E>::zero();
    let mut addons = U64::<E>::zero();
    let mut contributions = Vec::with_capacity(MAX_SEATS);
    let mut ranks = Vec::with_capacity(MAX_SEATS);
    let mut secondary_ranks = Vec::with_capacity(MAX_SEATS);
    for index in 0..MAX_SEATS {
        let seat = &seats[index];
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
        gross = gross.add_checked(&seat.total_bet);
        addons = addons.add_checked(&seat.pending_addon);
        contributions.push(seat.total_bet.clone());
        let seven = [
            hole[index][0].clone(),
            hole[index][1].clone(),
            board[0].clone(),
            board[1].clone(),
            board[2].clone(),
            board[3].clone(),
            board[4].clone(),
        ];
        ranks.push(U64::ternary(
            &live[index],
            &seven_card_rank(&seven),
            &U64::zero(),
        ));
        let second_seven = [
            hole[index][0].clone(),
            hole[index][1].clone(),
            second_board[0].clone(),
            second_board[1].clone(),
            second_board[2].clone(),
            second_board[3].clone(),
            second_board[4].clone(),
        ];
        secondary_ranks.push(if rit {
            U64::ternary(&live[index], &seven_card_rank(&second_seven), &U64::zero())
        } else {
            U64::zero()
        });
    }
    assert_eq(gross.to_field(), public[PI_GROSS].clone());
    assert_eq(pre.pot.to_field(), gross.to_field());
    assert_eq(
        stacks.add_checked(&gross).add_checked(&addons).to_field(),
        pre.chip_pool.to_field(),
    );
    let live_count = live
        .iter()
        .take(MAX_SEATS)
        .fold(U8::<E>::zero(), |sum, bit| {
            sum.add_checked(&U8::ternary(bit, &U8::one(), &U8::zero()))
        });
    assert_true(&live_count.is_greater_than_or_equal(&u8_constant(2)));
    let dealt_count = participant_bits
        .iter()
        .take(MAX_SEATS)
        .fold(U8::<E>::zero(), |sum, bit| {
            sum.add_checked(&U8::ternary(bit, &U8::one(), &U8::zero()))
        });
    assert_eq(
        pre.cards_dealt.to_field(),
        dealt_count.mul_checked(&u8_constant(2)).to_field() + constant(if rit { 10 } else { 5 })
            - if rit {
                ready_shared.to_field()
            } else {
                CircuitField::zero()
            },
    );
    let ranks_root = if rit {
        let mut fields = vec![domain(SHOWDOWN_RIT_RANKS_DOMAIN)];
        fields.extend(ranks.iter().map(U64::to_field));
        fields.extend(secondary_ranks.iter().map(U64::to_field));
        E::hash_psd8(&fields)
    } else {
        vector_root_circuit(SHOWDOWN_RANKS_DOMAIN, &ranks)
    };
    assert_eq(ranks_root, public[PI_RANKS].clone());

    let gross_u128 = U128::<E>::from_bits_le(&gross.to_bits_le());
    let uncapped = (&gross_u128 * &U128::<E>::from_bits_le(&fee.rake_bps.to_bits_le()))
        / &u128_constant(10_000);
    let cap = U128::<E>::from_bits_le(&fee.rake_cap.to_bits_le());
    let expected_rake = U128::ternary(&cap.is_less_than(&uncapped), &cap, &uncapped);
    let rake = U64::<E>::from_field(public[PI_RAKE].clone());
    assert_eq(
        expected_rake.to_field(),
        U128::<E>::from_bits_le(&rake.to_bits_le()).to_field(),
    );
    let operator = U64::<E>::from_field(public[PI_OPERATOR_FEE].clone());
    let expected_operator = (&U128::<E>::from_bits_le(&rake.to_bits_le())
        * &U128::<E>::from_bits_le(&fee.operator_share_bps.to_bits_le()))
        / &u128_constant(10_000);
    assert_eq(
        expected_operator.to_field(),
        U128::<E>::from_bits_le(&operator.to_bits_le()).to_field(),
    );
    let protocol = U64::<E>::from_field(public[PI_PROTOCOL_FEE].clone());
    assert_eq(operator.add_checked(&protocol).to_field(), rake.to_field());

    // Side pots: process each seat contribution as a candidate level. Duplicate
    // and zero candidates produce a zero layer; the first positive layer pays
    // the deterministic rake. This avoids private sorting branches.
    let mut payouts = (0..MAX_SEATS).map(|_| U64::<E>::zero()).collect::<Vec<_>>();
    let mut winner_bits = (0..16)
        .map(|_| Boolean::constant(false))
        .collect::<Vec<_>>();
    for level_index in 0..MAX_SEATS {
        let level = &contributions[level_index];
        let nonzero = level.is_not_equal(&U64::zero());
        let duplicate_before = (0..level_index).fold(Boolean::constant(false), |dup, prior| {
            dup | level.is_equal(&contributions[prior])
        });
        let active_level = &nonzero & &duplicate_before.not();
        let mut previous = U64::<E>::zero();
        for candidate in &contributions {
            let below = candidate.is_less_than(level) & candidate.is_greater_than(&previous);
            previous = U64::ternary(&below, candidate, &previous);
        }
        let delta = level.sub_checked(&previous);
        let contributor_count = contributions
            .iter()
            .fold(U64::<E>::zero(), |sum, contribution| {
                sum.add_checked(&U64::ternary(
                    &contribution.is_greater_than_or_equal(level),
                    &U64::one(),
                    &U64::zero(),
                ))
            });
        let layer_gross = delta.mul_checked(&contributor_count);
        let has_lower_positive =
            contributions
                .iter()
                .fold(Boolean::constant(false), |found, contribution| {
                    found
                        | (&contribution.is_not_equal(&U64::zero())
                            & &contribution.is_less_than(level))
                });
        let charge_rake = &active_level & &has_lower_positive.not();
        let layer_net = layer_gross.sub_checked(&U64::ternary(&charge_rake, &rake, &U64::zero()));
        let mut eligible = Vec::with_capacity(MAX_SEATS);
        for seat in 0..MAX_SEATS {
            let is_eligible = &live[seat] & &contributions[seat].is_greater_than_or_equal(level);
            eligible.push(is_eligible);
        }
        let board_amounts = if rit {
            let secondary_amount = &layer_net / &U64::constant(ConsoleU64::new(2));
            let primary_amount = layer_net.sub_checked(&secondary_amount);
            vec![primary_amount, secondary_amount]
        } else {
            vec![layer_net]
        };
        for (board_index, board_amount) in board_amounts.iter().enumerate() {
            let board_ranks = if board_index == 0 {
                &ranks
            } else {
                &secondary_ranks
            };
            let mut best = U64::<E>::zero();
            for seat in 0..MAX_SEATS {
                best = U64::ternary(
                    &(&eligible[seat] & &best.is_less_than(&board_ranks[seat])),
                    &board_ranks[seat],
                    &best,
                );
            }
            let winners = eligible
                .iter()
                .enumerate()
                .map(|(seat, eligible)| eligible & &board_ranks[seat].is_equal(&best))
                .collect::<Vec<_>>();
            let winner_count = winners.iter().fold(U64::<E>::zero(), |sum, winner| {
                sum.add_checked(&U64::ternary(winner, &U64::one(), &U64::zero()))
            });
            assert_true(&(&active_level.clone().not() | &winner_count.is_not_equal(&U64::zero())));
            let safe_count = U64::ternary(&active_level, &winner_count, &U64::one());
            let share = board_amount / &safe_count;
            let remainder = board_amount % &safe_count;
            let mut ordinal = U64::<E>::zero();
            for seat in 0..MAX_SEATS {
                let winner = &active_level & &winners[seat];
                let bonus = &winner & &ordinal.is_less_than(&remainder);
                let amount = U64::ternary(
                    &winner,
                    &share.add_checked(&U64::ternary(&bonus, &U64::one(), &U64::zero())),
                    &U64::zero(),
                );
                payouts[seat] = payouts[seat].add_checked(&amount);
                winner_bits[seat] |= winner.clone();
                ordinal = ordinal.add_checked(&U64::ternary(&winner, &U64::one(), &U64::zero()));
            }
        }
    }
    let payout_sum = payouts
        .iter()
        .fold(U64::<E>::zero(), |sum, payout| sum.add_checked(payout));
    assert_eq(payout_sum.add_checked(&rake).to_field(), gross.to_field());
    let winner_mask = U16::from_bits_le(&winner_bits);
    assert_eq(winner_mask.to_field(), public[PI_WINNERS].clone());
    let payouts_root = vector_root_circuit(SHOWDOWN_PAYOUTS_DOMAIN, &payouts);
    assert_eq(payouts_root.clone(), public[PI_PAYOUTS].clone());

    let pre_state = compose_state_root(
        hash_global(&pre),
        compute_full_seat_root(&seats, &pre.seat_capacity),
        hash_bet_vector(
            &pre.seat_capacity,
            &(0..MAX_SEATS).map(|_| U64::<E>::zero()).collect::<Vec<_>>(),
        ),
    );
    assert_eq(pre_state.clone(), public[PI_PRE_STATE].clone());
    assert_eq(ready_economic, pre_state.clone());
    let opening = CircuitField::new(Mode::Private, witness.ready.opening_root);
    let lineage = CircuitField::new(Mode::Private, witness.ready.deck_lineage_root);
    let schedule = CircuitField::new(Mode::Private, witness.ready.reveal_schedule_root);
    assert_true(&opening.is_not_equal(&CircuitField::zero()));
    assert_true(&lineage.is_not_equal(&CircuitField::zero()));
    assert_true(&schedule.is_not_equal(&CircuitField::zero()));
    let action = U16::<E>::new(Mode::Private, ConsoleU16::new(witness.ready.action_index));
    let mut pre_overlay_fields = vec![
        domain(if rit {
            SHOWDOWN_READY_RIT_OVERLAY_DOMAIN
        } else {
            SHOWDOWN_READY_OVERLAY_DOMAIN
        }),
        opening,
        pre_state.clone(),
        pre.table_id.clone(),
        pre.hand_id.to_field(),
        action.to_field(),
        pre.dealt_mask.to_field(),
        lineage,
        schedule,
    ];
    if rit {
        pre_overlay_fields.push(ready_shared.to_field());
    }
    pre_overlay_fields.push(cards_root);
    let pre_overlay = E::hash_psd8(&pre_overlay_fields);
    assert_eq(pre_overlay.clone(), public[PI_PRE_OVERLAY].clone());
    let reveal_lifecycle = inject_reveal_lifecycle(&witness.pre_lifecycle);
    assert_eq(reveal_lifecycle.table_id.clone(), pre.table_id.clone());
    assert_eq(reveal_lifecycle.hand_id.to_field(), pre.hand_id.to_field());
    assert_eq(
        reveal_lifecycle.call_seq.to_field(),
        pre.call_seq.to_field(),
    );
    assert_eq(reveal_lifecycle.phase.to_field(), constant(5));
    assert_eq(reveal_lifecycle.action_index.to_field(), action.to_field());
    assert_eq(
        reveal_lifecycle.timeout_blocks.to_field(),
        rules.reveal_timeout_blocks.to_field(),
    );
    assert_eq(reveal_lifecycle.overlay_root.clone(), pre_overlay);
    assert_eq(
        hash_reveal_lifecycle(&reveal_lifecycle),
        public[PI_PRE_LIFECYCLE].clone(),
    );

    let mut post_seats = Vec::with_capacity(MAX_SEATS);
    let mut retained = Vec::with_capacity(16);
    let mut post_stack_sum = U64::<E>::zero();
    for index in 0..MAX_SEATS {
        let seat = &seats[index];
        let merged = seat
            .stack
            .add_checked(&payouts[index])
            .add_checked(&seat.pending_addon);
        let keep = &seat.occupied & &merged.is_not_equal(&U64::zero());
        let post_stack = U64::ternary(&keep, &merged, &U64::zero());
        post_stack_sum = post_stack_sum.add_checked(&post_stack);
        retained.push(keep.clone());
        post_seats.push(CircuitSeat {
            address_commitment: CircuitField::ternary(
                &keep,
                &seat.address_commitment,
                &CircuitField::zero(),
            ),
            key_commitment: CircuitField::ternary(
                &keep,
                &seat.key_commitment,
                &CircuitField::zero(),
            ),
            stack: post_stack,
            bet: U64::zero(),
            total_bet: U64::zero(),
            pending_addon: U64::zero(),
            status: U8::ternary(&keep, &u8_constant(2), &U8::zero()),
            folded: Boolean::constant(false),
            all_in: Boolean::constant(false),
            occupied: keep,
        });
    }
    retained.extend(std::iter::repeat_n(
        Boolean::constant(false),
        16 - MAX_SEATS,
    ));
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
        occupied_mask: U16::from_bits_le(&retained),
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
    let zero_bets = (0..MAX_SEATS).map(|_| U64::<E>::zero()).collect::<Vec<_>>();
    let post_state = compose_state_root(
        hash_global(&post),
        compute_full_seat_root(&post_seats, &post.seat_capacity),
        hash_bet_vector(&post.seat_capacity, &zero_bets),
    );
    assert_eq(post_state.clone(), public[PI_POST_STATE].clone());
    let mut custody_fields = vec![
        domain(if rit {
            SHOWDOWN_RIT_CUSTODY_DOMAIN
        } else {
            SHOWDOWN_CUSTODY_DOMAIN
        }),
        pre.table_id.clone(),
        pre.hand_id.to_field(),
        post.call_seq.to_field(),
        gross.to_field(),
        rake.to_field(),
        operator.to_field(),
        protocol.to_field(),
        payouts_root,
        fee.operator_recipient.clone(),
        fee.protocol_recipient.clone(),
    ];
    for seat in &post_seats {
        custody_fields.extend([
            seat.address_commitment.clone(),
            seat.stack.to_field(),
            CircuitField::from_boolean(&seat.occupied),
        ]);
    }
    let custody = E::hash_psd8(&custody_fields);
    assert_eq(custody.clone(), public[PI_CUSTODY].clone());
    let settlement = E::hash_psd8(&[
        domain(if rit {
            SHOWDOWN_RIT_SETTLEMENT_DOMAIN
        } else {
            SHOWDOWN_SETTLEMENT_DOMAIN
        }),
        pre.table_id.clone(),
        pre.hand_id.to_field(),
        post.call_seq.to_field(),
        pre_state,
        post_state,
        public[PI_CARDS].clone(),
        public[PI_RANKS].clone(),
        public[PI_PAYOUTS].clone(),
        custody.clone(),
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
    assert_eq(post_overlay, public[PI_POST_OVERLAY].clone());
    let terminal = inject_terminal_lifecycle(&witness.post_lifecycle);
    assert_eq(terminal.table_id.clone(), pre.table_id.clone());
    assert_eq(terminal.hand_id.to_field(), pre.hand_id.to_field());
    assert_eq(terminal.call_seq.to_field(), post.call_seq.to_field());
    assert_eq(terminal.phase.to_field(), constant(6));
    assert_eq(terminal.settlement_commitment.clone(), settlement);
    assert_eq(terminal.custody_commitment.clone(), custody);
    assert_eq(
        hash_terminal_lifecycle(&terminal),
        public[PI_POST_LIFECYCLE].clone(),
    );
    assert_eq(post.call_seq.to_field(), public[PI_POST_SEQ].clone());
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
    let mut nullifier = vec![domain(if rit {
        SHOWDOWN_TERMINAL_RIT_NULLIFIER_DOMAIN
    } else {
        SHOWDOWN_TERMINAL_NULLIFIER_DOMAIN
    })];
    nullifier.extend(public[PI_CIRCUIT..PI_NULLIFIER].iter().cloned());
    assert_eq(E::hash_psd8(&nullifier), public[PI_NULLIFIER].clone());
}

pub fn evaluate_showdown_terminal_assignment(
    inputs: &ShowdownTerminalPublicInputs,
    witness: &ShowdownTerminalWitness,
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

pub fn evaluate_showdown_terminal_rit_assignment(
    inputs: &ShowdownTerminalRitPublicInputs,
    witness: &ShowdownTerminalRitWitness,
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

    const fn card(rank: u8, suit: u8) -> u8 {
        (rank - 2) * 4 + suit
    }

    fn fixture() -> (ShowdownTerminalPublicInputs, ShowdownTerminalWitness) {
        let table = NativeField::from_u64(3_000);
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(3_001),
        };
        let mut seats = [SeatOpening {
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
        }; MAX_SEATS];
        for (index, (stack, contribution)) in
            [(200, 100), (250, 50), (200, 100)].into_iter().enumerate()
        {
            seats[index] = SeatOpening {
                address_commitment: NativeField::from_u64(3_100 + index as u64),
                key_commitment: NativeField::from_u64(3_200 + index as u64),
                stack,
                bet: 0,
                total_bet: contribution,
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
            hand_id: 9,
            call_seq: 24,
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
            other_global_root: NativeField::from_u64(3_002),
        };
        let pre_state = compose_state_root_native(
            hash_reveal_global_native(&pre).unwrap(),
            compute_full_seat_root_native(&seats, 3).unwrap(),
            hash_bet_vector_native(3, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        let mut hole_cards = [[NO_CARD; 2]; MAX_SEATS];
        hole_cards[0] = [44, 45];
        hole_cards[1] = [48, 49];
        hole_cards[2] = [40, 41];
        let ready = ShowdownReadyOpening {
            opening_root: NativeField::from_u64(3_003),
            economic_state_root: pre_state,
            table_id: table,
            hand_id: 9,
            action_index: 8,
            participant_mask: 0b111,
            deck_lineage_root: NativeField::from_u64(3_004),
            reveal_schedule_root: NativeField::from_u64(3_005),
            board: [0, 5, 10, 15, 20],
            second_board: [NO_CARD; 5],
            shared_prefix_len: 0,
            hole_cards,
        };
        let pre_lifecycle = RevealLifecycle {
            table_id: table,
            hand_id: 9,
            call_seq: 24,
            phase: 5,
            action_index: 8,
            timeout_blocks: 20,
            overlay_root: ready.digest(3).unwrap(),
        };
        let fee = FeeConfig {
            rake_bps: 1_000,
            rake_cap: 100,
            operator_share_bps: 6_000,
            operator_recipient: NativeField::from_u64(3_006),
            protocol_recipient: NativeField::from_u64(3_007),
        };
        let manifest = NativeField::from_u64(3_008);
        let mut witness = ShowdownTerminalWitness {
            pre_global: pre,
            seats,
            pre_lifecycle,
            post_lifecycle: TerminalLifecycle {
                table_id: table,
                hand_id: 9,
                call_seq: 25,
                phase: 6,
                settlement_commitment: NativeField::from_u64(1),
                custody_commitment: NativeField::from_u64(1),
            },
            rules,
            fee_config: fee,
            ready,
            async_transition: AsyncTransition {
                table_id: table,
                hand_id: 9,
                pre_call_seq: 24,
                post_call_seq: 25,
                pre_state_root: NativeField::from_u64(1),
                post_state_root: NativeField::from_u64(1),
                pre_lifecycle_root: NativeField::from_u64(1),
                post_lifecycle_root: NativeField::from_u64(1),
                pre_overlay_root: NativeField::from_u64(1),
                post_overlay_root: NativeField::from_u64(1),
                timeout_blocks: 1,
                circuit_id: showdown_terminal_circuit_id(),
                manifest_digest: manifest,
            },
        };
        complete_showdown_terminal_witness(&mut witness, manifest).unwrap();
        let public = derive_showdown_terminal_public_inputs(&witness, manifest).unwrap();
        (public, witness)
    }

    fn rit_fixture() -> (ShowdownTerminalRitPublicInputs, ShowdownTerminalRitWitness) {
        let (_, mut witness) = fixture();
        witness.rules.rit_mode = 1;
        witness.pre_global.rules_root = hash_rules_native(&witness.rules).unwrap();
        witness.pre_global.runout_count = 2;
        witness.pre_global.shared_prefix_len = 3;
        witness.pre_global.second_board_cards_count = 5;
        witness.pre_global.cards_dealt = 13;
        witness.ready.shared_prefix_len = 3;
        witness.ready.second_board = [0, 5, 10, 25, 30];
        witness.ready.economic_state_root = compose_state_root_native(
            hash_reveal_global_native(&witness.pre_global).unwrap(),
            compute_full_seat_root_native(&witness.seats, 3).unwrap(),
            hash_bet_vector_native(3, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        witness.pre_lifecycle.overlay_root = witness.ready.rit_digest(3).unwrap();
        let manifest = NativeField::from_u64(3_009);
        complete_showdown_terminal_rit_witness(&mut witness, manifest).unwrap();
        let public = derive_showdown_terminal_rit_public_inputs(&witness, manifest).unwrap();
        (public, witness)
    }

    #[test]
    fn seven_card_evaluator_orders_major_categories_and_wheel() {
        let straight_flush = evaluate_seven_cards([32, 36, 40, 44, 48, 1, 6]).unwrap();
        let quads = evaluate_seven_cards([48, 49, 50, 51, 44, 1, 6]).unwrap();
        let full_house = evaluate_seven_cards([44, 45, 46, 40, 41, 1, 6]).unwrap();
        let wheel = evaluate_seven_cards([48, 0, 4, 8, 12, 21, 26]).unwrap();
        let trips = evaluate_seven_cards([44, 45, 46, 36, 32, 1, 6]).unwrap();
        assert!(straight_flush > quads);
        assert!(quads > full_house);
        assert!(wheel > trips);
    }

    #[test]
    fn rit_terminal_splits_each_pot_across_two_authenticated_boards() {
        let (public, witness) = rit_fixture();
        validate_showdown_terminal_rit_native(&public, &witness).unwrap();
        assert_ne!(public.circuit_id, showdown_terminal_circuit_id());
        assert_eq!(public.cards_root, witness.ready.rit_cards_root(3).unwrap());
        assert_eq!(public.gross_pot, 250);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_showdown_terminal_rit_assignment(&public, &witness).0);
    }

    #[test]
    fn rit_terminal_rejects_second_board_and_runout_splices() {
        let (public, witness) = rit_fixture();
        let mut changed = witness.clone();
        changed.ready.second_board[4] = 31;
        assert!(validate_showdown_terminal_rit_native(&public, &changed).is_err());
        let mut changed = witness;
        changed.pre_global.shared_prefix_len = 2;
        assert!(validate_showdown_terminal_rit_native(&public, &changed).is_err());
        #[cfg(feature = "r1cs-tests")]
        assert!(!evaluate_showdown_terminal_rit_assignment(&public, &changed).0);
    }

    #[test]
    fn seven_card_evaluator_selects_exact_kickers_and_same_suit_straights() {
        let cases = [
            (
                [
                    card(8, 2),
                    card(9, 2),
                    card(10, 2),
                    card(11, 2),
                    card(12, 2),
                    card(14, 0),
                    card(2, 1),
                ],
                encode_score(8, [12, 0, 0, 0, 0]),
            ),
            (
                [
                    card(9, 0),
                    card(9, 1),
                    card(9, 2),
                    card(9, 3),
                    card(14, 0),
                    card(13, 1),
                    card(12, 2),
                ],
                encode_score(7, [9, 14, 0, 0, 0]),
            ),
            (
                [
                    card(14, 0),
                    card(14, 1),
                    card(14, 2),
                    card(13, 0),
                    card(13, 1),
                    card(13, 2),
                    card(12, 3),
                ],
                encode_score(6, [14, 13, 0, 0, 0]),
            ),
            (
                [
                    card(14, 1),
                    card(11, 1),
                    card(9, 1),
                    card(6, 1),
                    card(2, 1),
                    card(13, 0),
                    card(12, 2),
                ],
                encode_score(5, [14, 11, 9, 6, 2]),
            ),
            (
                [
                    card(14, 0),
                    card(2, 1),
                    card(3, 2),
                    card(4, 3),
                    card(5, 0),
                    card(13, 1),
                    card(12, 2),
                ],
                encode_score(4, [5, 0, 0, 0, 0]),
            ),
            (
                [
                    card(14, 0),
                    card(14, 1),
                    card(13, 0),
                    card(13, 1),
                    card(12, 0),
                    card(12, 1),
                    card(11, 2),
                ],
                encode_score(2, [14, 13, 12, 0, 0]),
            ),
        ];
        for (cards, expected) in cases {
            assert_eq!(evaluate_seven_cards(cards).unwrap(), expected);
        }
    }

    #[cfg(feature = "r1cs-tests")]
    #[test]
    fn seven_card_r1cs_matches_native_for_all_critical_selection_cases() {
        E::initialize_global_constants();
        let cases = [
            [
                card(8, 2),
                card(9, 2),
                card(10, 2),
                card(11, 2),
                card(12, 2),
                card(14, 0),
                card(2, 1),
            ],
            [
                card(9, 0),
                card(9, 1),
                card(9, 2),
                card(9, 3),
                card(14, 0),
                card(13, 1),
                card(12, 2),
            ],
            [
                card(14, 0),
                card(14, 1),
                card(14, 2),
                card(13, 0),
                card(13, 1),
                card(13, 2),
                card(12, 3),
            ],
            [
                card(14, 1),
                card(11, 1),
                card(9, 1),
                card(6, 1),
                card(2, 1),
                card(13, 0),
                card(12, 2),
            ],
            [
                card(14, 0),
                card(2, 1),
                card(3, 2),
                card(4, 3),
                card(5, 0),
                card(13, 1),
                card(12, 2),
            ],
            [
                card(14, 0),
                card(14, 1),
                card(13, 0),
                card(13, 1),
                card(12, 0),
                card(12, 1),
                card(11, 2),
            ],
        ];
        for cards in cases {
            let injected = cards.map(|value| U8::<E>::new(Mode::Private, ConsoleU8::new(value)));
            let actual = seven_card_rank(&injected);
            let expected = U64::<E>::constant(ConsoleU64::new(
                evaluate_seven_cards(cards).expect("valid critical hand"),
            ));
            assert_eq(actual.to_field(), expected.to_field());
        }
        assert!(E::is_satisfied());
        E::reset();
    }

    #[test]
    fn side_pots_respect_eligibility_ties_and_main_pot_rake() {
        let contributions = [100, 50, 100, 0, 0, 0, 0, 0, 0];
        let ranks = [900, 1_000, 800, 0, 0, 0, 0, 0, 0];
        let (payouts, winners) = derive_side_pots(contributions, 0b111, ranks, 10).unwrap();
        assert_eq!(payouts[1], 140);
        assert_eq!(payouts[0], 100);
        assert_eq!(payouts.iter().sum::<u64>(), 240);
        assert_eq!(winners, 0b011);

        let tied = [1_000, 1_000, 800, 0, 0, 0, 0, 0, 0];
        let (payouts, _) = derive_side_pots(contributions, 0b111, tied, 9).unwrap();
        assert_eq!(payouts.iter().sum::<u64>(), 241);
        assert_eq!(payouts[0], 171);
        assert_eq!(payouts[1], 70);
    }

    #[test]
    fn ready_opening_rejects_duplicate_and_unpadded_cards() {
        let mut ready = ShowdownReadyOpening {
            opening_root: NativeField::from_u64(1),
            economic_state_root: NativeField::from_u64(2),
            table_id: NativeField::from_u64(3),
            hand_id: 4,
            action_index: 5,
            participant_mask: 0b11,
            deck_lineage_root: NativeField::from_u64(6),
            reveal_schedule_root: NativeField::from_u64(7),
            board: [0, 1, 2, 3, 4],
            second_board: [NO_CARD; 5],
            shared_prefix_len: 0,
            hole_cards: [[NO_CARD; 2]; MAX_SEATS],
        };
        ready.hole_cards[0] = [5, 6];
        ready.hole_cards[1] = [7, 8];
        ready.validate(2).unwrap();
        ready.hole_cards[1][0] = 5;
        assert!(ready.validate(2).is_err());
        ready.hole_cards[1][0] = 7;
        ready.hole_cards[2] = [9, 10];
        assert!(ready.validate(3).is_err());
    }

    #[test]
    fn showdown_terminal_derives_hand_ranks_side_pots_and_terminal_boundary() {
        let (public, witness) = fixture();
        assert_eq!(public.gross_pot, 250);
        assert_eq!(public.rake, 25);
        assert_eq!(public.operator_fee, 15);
        assert_eq!(public.protocol_fee, 10);
        assert_eq!(public.winner_mask, 0b011);
        assert_eq!(public.post_call_seq, public.pre_call_seq + 1);
        assert_ne!(public.pre_overlay_root, public.post_overlay_root);
        validate_showdown_terminal_native(&public, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_showdown_terminal_assignment(&public, &witness).0);
    }

    #[test]
    fn showdown_card_contribution_lifecycle_and_transition_splices_fail() {
        let (public, witness) = fixture();
        let mut changed = witness.clone();
        changed.ready.hole_cards[1][0] = 47;
        assert!(validate_showdown_terminal_native(&public, &changed).is_err());
        let mut changed = witness.clone();
        changed.seats[1].total_bet += 1;
        assert!(validate_showdown_terminal_native(&public, &changed).is_err());
        let mut changed = witness.clone();
        changed.pre_lifecycle.action_index += 1;
        assert!(validate_showdown_terminal_native(&public, &changed).is_err());
        let mut changed = witness;
        changed.async_transition.post_overlay_root += NativeField::from_u64(1);
        assert!(validate_showdown_terminal_native(&public, &changed).is_err());
        #[cfg(feature = "r1cs-tests")]
        assert!(!evaluate_showdown_terminal_assignment(&public, &changed).0);
    }
}
