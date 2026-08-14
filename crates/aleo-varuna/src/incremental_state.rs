use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::{
        Field as ConsoleField, U8 as ConsoleU8, U16 as ConsoleU16, U32 as ConsoleU32,
        U64 as ConsoleU64,
    },
};

use crate::transition::NativeField;

pub const MAX_SEATS: usize = 9;
pub const STATE_TREE_DEPTH: usize = 4;

pub const BETTING_GLOBAL_DOMAIN: &str = "zgame.aleo.poker.incremental.betting-global.v1";
pub const SEAT_DOMAIN: &str = "zgame.aleo.poker.incremental.seat.v1";
pub const BET_VECTOR_DOMAIN: &str = "zgame.aleo.poker.incremental.bet-vector.v1";
pub const STATE_PADDING_DOMAIN: &str = "zgame.aleo.poker.incremental.padding.v1";
pub const STATE_NODE_DOMAIN: &str = "zgame.aleo.poker.incremental.node.v1";
pub const STATE_ROOT_DOMAIN: &str = "zgame.aleo.poker.incremental.root.v1";
pub const BETTING_LIFECYCLE_DOMAIN: &str = "zgame.aleo.poker.incremental.betting-lifecycle.v1";
pub const REVEAL_LIFECYCLE_DOMAIN: &str = "zgame.aleo.poker.incremental.reveal-lifecycle.v1";
pub const TERMINAL_LIFECYCLE_DOMAIN: &str = "zgame.aleo.poker.incremental.terminal-lifecycle.v1";
pub const BETTING_RULES_DOMAIN: &str = "zgame.aleo.poker.incremental.betting-rules.v1";
pub const FEE_CONFIG_DOMAIN: &str = "zgame.aleo.poker.incremental.fee-config.v1";

const STATUS_ACTIVE: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeeConfig {
    pub rake_bps: u16,
    pub rake_cap: u64,
    pub operator_share_bps: u16,
    pub operator_recipient: NativeField,
    pub protocol_recipient: NativeField,
}

impl FeeConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.rake_bps > 10_000
            || self.operator_share_bps > 10_000
            || self.operator_recipient == NativeField::from_u64(0)
            || self.protocol_recipient == NativeField::from_u64(0)
        {
            return Err("fee config is not canonical".into());
        }
        Ok(())
    }
}

pub fn hash_fee_config_native(config: &FeeConfig) -> Result<NativeField, String> {
    config.validate()?;
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(FEE_CONFIG_DOMAIN),
        NativeField::from_u16(config.rake_bps),
        NativeField::from_u64(config.rake_cap),
        NativeField::from_u16(config.operator_share_bps),
        config.operator_recipient,
        config.protocol_recipient,
    ])
    .map_err(|error| error.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BettingRules {
    pub table_id: NativeField,
    pub max_players: u8,
    pub small_blind: u64,
    pub big_blind: u64,
    pub betting_timeout_blocks: u32,
    pub reveal_timeout_blocks: u32,
    pub rit_mode: u8,
    pub other_rules_root: NativeField,
}

impl BettingRules {
    pub fn validate(&self) -> Result<(), String> {
        if self.table_id == NativeField::from_u64(0)
            || !(2..=MAX_SEATS as u8).contains(&self.max_players)
            || self.small_blind == 0
            || self.big_blind < self.small_blind
            || self.betting_timeout_blocks == 0
            || self.reveal_timeout_blocks == 0
            || self.rit_mode > 1
            || self.other_rules_root == NativeField::from_u64(0)
        {
            return Err("betting rules are not canonical".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BettingGlobal {
    pub table_id: NativeField,
    pub rules_root: NativeField,
    pub hand_id: u32,
    pub call_seq: u32,
    pub street: u8,
    pub current_turn: u8,
    pub seat_capacity: u8,
    pub button: u8,
    pub acted_mask: u16,
    pub occupied_mask: u16,
    pub live_mask: u16,
    pub active_mask: u16,
    pub matched_mask: u16,
    pub dealt_mask: u16,
    pub deck_contributor_mask: u16,
    pub current_bet: u64,
    pub min_raise: u64,
    pub pot: u64,
    pub chip_pool: u64,
    pub reveal_phase: u8,
    pub community_cards_count: u8,
    pub cards_dealt: u8,
    pub runout_count: u8,
    pub shared_prefix_len: u8,
    pub second_board_cards_count: u8,
    pub other_global_root: NativeField,
}

impl BettingGlobal {
    pub fn validate(&self) -> Result<(), String> {
        if self.table_id == NativeField::from_u64(0)
            || self.rules_root == NativeField::from_u64(0)
            || self.other_global_root == NativeField::from_u64(0)
            || !(2..=MAX_SEATS as u8).contains(&self.seat_capacity)
            || self.current_turn >= self.seat_capacity
            || !(2..=5).contains(&self.street)
            || self.reveal_phase != 0
        {
            return Err("betting global opening is not canonical".into());
        }
        let capacity_mask = (1u16 << self.seat_capacity) - 1;
        for mask in [
            self.acted_mask,
            self.occupied_mask,
            self.live_mask,
            self.active_mask,
            self.matched_mask,
            self.dealt_mask,
            self.deck_contributor_mask,
        ] {
            if mask & !capacity_mask != 0 {
                return Err("betting mask exceeds table capacity".into());
            }
        }
        if self.active_mask & !self.occupied_mask != 0
            || self.live_mask & !self.occupied_mask != 0
            || self.active_mask & !self.live_mask != 0
            || self.matched_mask & !self.active_mask != 0
            || self.live_mask & !self.dealt_mask != 0
            || self.deck_contributor_mask & !self.dealt_mask != 0
            || self.community_cards_count > 5
            || self.cards_dealt > 52
            || self.runout_count > 2
            || self.shared_prefix_len > 4
            || self.second_board_cards_count > 5
        {
            return Err("betting global masks or runout schedule are not canonical".into());
        }
        if self.runout_count == 1
            && (self.shared_prefix_len != 0 || self.second_board_cards_count != 0)
        {
            return Err("single-runout state contains a second board".into());
        }
        if self.runout_count == 2
            && (!matches!(self.shared_prefix_len, 0 | 3 | 4)
                || self.shared_prefix_len > self.community_cards_count
                || self.second_board_cards_count < self.shared_prefix_len)
        {
            return Err("run-it-twice schedule is not canonical".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeatOpening {
    pub address_commitment: NativeField,
    pub key_commitment: NativeField,
    pub stack: u64,
    pub bet: u64,
    pub total_bet: u64,
    pub pending_addon: u64,
    pub status: u8,
    pub folded: bool,
    pub all_in: bool,
    pub occupied: bool,
}

impl SeatOpening {
    pub fn validate_active_actor(&self) -> Result<(), String> {
        if self.address_commitment == NativeField::from_u64(0)
            || self.key_commitment == NativeField::from_u64(0)
            || self.status != STATUS_ACTIVE
            || self.folded
            || self.all_in
            || !self.occupied
        {
            return Err("actor seat is not an active betting seat".into());
        }
        Ok(())
    }
}

/// Proof-time lifecycle opening. This is a duration, never an Aleo height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BettingLifecycle {
    pub table_id: NativeField,
    pub hand_id: u32,
    pub call_seq: u32,
    pub street: u8,
    pub current_turn: u8,
    pub deadline_subject: u8,
    pub timeout_blocks: u32,
    pub time_bank_root: NativeField,
}

/// Proof-time lifecycle after a betting round has atomically entered board
/// reveal. Absolute Aleo height remains outside the proof; the proof binds the
/// reveal timeout duration and the exact overlay state that owns the schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevealLifecycle {
    pub table_id: NativeField,
    pub hand_id: u32,
    pub call_seq: u32,
    pub phase: u8,
    pub action_index: u16,
    pub timeout_blocks: u32,
    pub overlay_root: NativeField,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalLifecycle {
    pub table_id: NativeField,
    pub hand_id: u32,
    pub call_seq: u32,
    pub phase: u8,
    pub settlement_commitment: NativeField,
    pub custody_commitment: NativeField,
}

impl TerminalLifecycle {
    pub fn validate(&self) -> Result<(), String> {
        if self.table_id == NativeField::from_u64(0)
            || self.phase != 6
            || self.settlement_commitment == NativeField::from_u64(0)
            || self.custody_commitment == NativeField::from_u64(0)
        {
            return Err("terminal lifecycle is not canonical".into());
        }
        Ok(())
    }
}

impl RevealLifecycle {
    pub fn validate(&self) -> Result<(), String> {
        if self.table_id == NativeField::from_u64(0)
            || !(3..=5).contains(&self.phase)
            || self.timeout_blocks == 0
            || self.overlay_root == NativeField::from_u64(0)
        {
            return Err("reveal lifecycle is not canonical".into());
        }
        Ok(())
    }
}

impl BettingLifecycle {
    pub fn validate(&self, seat_capacity: u8) -> Result<(), String> {
        if self.table_id == NativeField::from_u64(0)
            || !(2..=MAX_SEATS as u8).contains(&seat_capacity)
            || !(2..=5).contains(&self.street)
            || self.current_turn >= seat_capacity
            || self.deadline_subject != self.current_turn
            || self.timeout_blocks == 0
            || self.time_bank_root == NativeField::from_u64(0)
        {
            return Err("betting lifecycle is not canonical".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatePath {
    pub leaf_index: u8,
    pub siblings: [NativeField; STATE_TREE_DEPTH],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncrementalContinueWitness {
    pub pre_global: BettingGlobal,
    pub actor_pre: SeatOpening,
    pub actor_path: StatePath,
    pub seat_bets: [u64; MAX_SEATS],
    pub pre_lifecycle: BettingLifecycle,
    pub rules: BettingRules,
}

fn bool_field(value: bool) -> NativeField {
    NativeField::from_u8(u8::from(value))
}

pub fn hash_rules_native(rules: &BettingRules) -> Result<NativeField, String> {
    rules.validate()?;
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(BETTING_RULES_DOMAIN),
        rules.table_id,
        NativeField::from_u8(rules.max_players),
        NativeField::from_u64(rules.small_blind),
        NativeField::from_u64(rules.big_blind),
        NativeField::from_u32(rules.betting_timeout_blocks),
        NativeField::from_u32(rules.reveal_timeout_blocks),
        NativeField::from_u8(rules.rit_mode),
        rules.other_rules_root,
    ])
    .map_err(|error| error.to_string())
}

pub fn hash_global_native(global: &BettingGlobal) -> Result<NativeField, String> {
    global.validate()?;
    hash_global_unchecked_native(global)
}

fn hash_global_unchecked_native(global: &BettingGlobal) -> Result<NativeField, String> {
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(BETTING_GLOBAL_DOMAIN),
        global.table_id,
        global.rules_root,
        NativeField::from_u32(global.hand_id),
        NativeField::from_u32(global.call_seq),
        NativeField::from_u8(global.street),
        NativeField::from_u8(global.current_turn),
        NativeField::from_u8(global.seat_capacity),
        NativeField::from_u8(global.button),
        NativeField::from_u16(global.acted_mask),
        NativeField::from_u16(global.occupied_mask),
        NativeField::from_u16(global.live_mask),
        NativeField::from_u16(global.active_mask),
        NativeField::from_u16(global.matched_mask),
        NativeField::from_u16(global.dealt_mask),
        NativeField::from_u16(global.deck_contributor_mask),
        NativeField::from_u64(global.current_bet),
        NativeField::from_u64(global.min_raise),
        NativeField::from_u64(global.pot),
        NativeField::from_u64(global.chip_pool),
        NativeField::from_u8(global.reveal_phase),
        NativeField::from_u8(global.community_cards_count),
        NativeField::from_u8(global.cards_dealt),
        NativeField::from_u8(global.runout_count),
        NativeField::from_u8(global.shared_prefix_len),
        NativeField::from_u8(global.second_board_cards_count),
        global.other_global_root,
    ])
    .map_err(|error| error.to_string())
}

pub fn hash_reveal_global_native(global: &BettingGlobal) -> Result<NativeField, String> {
    if global.table_id == NativeField::from_u64(0)
        || global.rules_root == NativeField::from_u64(0)
        || global.other_global_root == NativeField::from_u64(0)
        || !(2..=MAX_SEATS as u8).contains(&global.seat_capacity)
        || !(3..=5).contains(&global.street)
        || global.current_turn != u8::MAX
        || global.reveal_phase != global.street
        || global.current_bet != 0
        || global.min_raise != 0
    {
        return Err("reveal global opening is not canonical".into());
    }
    let capacity_mask = (1u16 << global.seat_capacity) - 1;
    for mask in [
        global.acted_mask,
        global.occupied_mask,
        global.live_mask,
        global.active_mask,
        global.matched_mask,
        global.dealt_mask,
        global.deck_contributor_mask,
    ] {
        if mask & !capacity_mask != 0 {
            return Err("reveal global mask exceeds table capacity".into());
        }
    }
    if global.active_mask & !global.occupied_mask != 0
        || global.live_mask & !global.occupied_mask != 0
        || global.active_mask & !global.live_mask != 0
        || global.matched_mask & !global.active_mask != 0
        || global.live_mask & !global.dealt_mask != 0
        || global.deck_contributor_mask & !global.dealt_mask != 0
        || global.community_cards_count > 5
        || global.cards_dealt > 52
        || !matches!(global.runout_count, 1 | 2)
        || global.shared_prefix_len > 4
        || global.second_board_cards_count > 5
    {
        return Err("reveal global masks or schedule are not canonical".into());
    }
    if global.runout_count == 1
        && (global.shared_prefix_len != 0 || global.second_board_cards_count != 0)
    {
        return Err("single-runout reveal state contains a second board".into());
    }
    if global.runout_count == 2
        && (!matches!(global.shared_prefix_len, 0 | 3 | 4)
            || global.shared_prefix_len > global.community_cards_count
            || global.second_board_cards_count < global.shared_prefix_len)
    {
        return Err("run-it-twice reveal schedule is not canonical".into());
    }
    hash_global_unchecked_native(global)
}

pub fn hash_terminal_global_native(global: &BettingGlobal) -> Result<NativeField, String> {
    if global.table_id == NativeField::from_u64(0)
        || global.rules_root == NativeField::from_u64(0)
        || global.other_global_root == NativeField::from_u64(0)
        || !(2..=MAX_SEATS as u8).contains(&global.seat_capacity)
        || global.button >= global.seat_capacity
        || global.street != 6
        || global.current_turn != u8::MAX
        || global.acted_mask != 0
        || global.live_mask != 0
        || global.active_mask != 0
        || global.matched_mask != 0
        || global.dealt_mask != 0
        || global.deck_contributor_mask != 0
        || global.current_bet != 0
        || global.min_raise != 0
        || global.pot != 0
        || global.reveal_phase != 6
        || global.community_cards_count != 0
        || global.cards_dealt != 0
        || global.runout_count != 0
        || global.shared_prefix_len != 0
        || global.second_board_cards_count != 0
    {
        return Err("terminal global opening is not canonical".into());
    }
    let capacity_mask = (1u16 << global.seat_capacity) - 1;
    if global.occupied_mask & !capacity_mask != 0 {
        return Err("terminal occupied mask exceeds table capacity".into());
    }
    hash_global_unchecked_native(global)
}

pub fn hash_seat_native(index: usize, seat: &SeatOpening) -> Result<NativeField, String> {
    if index >= MAX_SEATS {
        return Err("seat index is outside the fixed table".into());
    }
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(SEAT_DOMAIN),
        NativeField::from_u8(index as u8),
        seat.address_commitment,
        seat.key_commitment,
        NativeField::from_u64(seat.stack),
        NativeField::from_u64(seat.bet),
        NativeField::from_u64(seat.total_bet),
        NativeField::from_u64(seat.pending_addon),
        NativeField::from_u8(seat.status),
        bool_field(seat.folded),
        bool_field(seat.all_in),
        bool_field(seat.occupied),
    ])
    .map_err(|error| error.to_string())
}

pub fn hash_bet_vector_native(
    seat_capacity: u8,
    bets: &[u64; MAX_SEATS],
) -> Result<NativeField, String> {
    if !(2..=MAX_SEATS as u8).contains(&seat_capacity)
        || bets[usize::from(seat_capacity)..]
            .iter()
            .any(|bet| *bet != 0)
    {
        return Err("bet vector is not canonically padded".into());
    }
    let mut fields = Vec::with_capacity(MAX_SEATS + 2);
    fields.push(ConsoleField::new_domain_separator(BET_VECTOR_DOMAIN));
    fields.push(NativeField::from_u8(seat_capacity));
    fields.extend(bets.iter().copied().map(NativeField::from_u64));
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

pub fn hash_lifecycle_native(
    lifecycle: &BettingLifecycle,
    seat_capacity: u8,
) -> Result<NativeField, String> {
    lifecycle.validate(seat_capacity)?;
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(BETTING_LIFECYCLE_DOMAIN),
        lifecycle.table_id,
        NativeField::from_u32(lifecycle.hand_id),
        NativeField::from_u32(lifecycle.call_seq),
        NativeField::from_u8(lifecycle.street),
        NativeField::from_u8(lifecycle.current_turn),
        NativeField::from_u8(lifecycle.deadline_subject),
        NativeField::from_u32(lifecycle.timeout_blocks),
        lifecycle.time_bank_root,
    ])
    .map_err(|error| error.to_string())
}

pub fn hash_reveal_lifecycle_native(lifecycle: &RevealLifecycle) -> Result<NativeField, String> {
    lifecycle.validate()?;
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(REVEAL_LIFECYCLE_DOMAIN),
        lifecycle.table_id,
        NativeField::from_u32(lifecycle.hand_id),
        NativeField::from_u32(lifecycle.call_seq),
        NativeField::from_u8(lifecycle.phase),
        NativeField::from_u16(lifecycle.action_index),
        NativeField::from_u32(lifecycle.timeout_blocks),
        lifecycle.overlay_root,
    ])
    .map_err(|error| error.to_string())
}

pub fn hash_terminal_lifecycle_native(
    lifecycle: &TerminalLifecycle,
) -> Result<NativeField, String> {
    lifecycle.validate()?;
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(TERMINAL_LIFECYCLE_DOMAIN),
        lifecycle.table_id,
        NativeField::from_u32(lifecycle.hand_id),
        NativeField::from_u32(lifecycle.call_seq),
        NativeField::from_u8(lifecycle.phase),
        lifecycle.settlement_commitment,
        lifecycle.custody_commitment,
    ])
    .map_err(|error| error.to_string())
}

fn hash_node_native(
    depth: usize,
    left: NativeField,
    right: NativeField,
) -> Result<NativeField, String> {
    MainnetV0::hash_psd4(&[
        ConsoleField::new_domain_separator(STATE_NODE_DOMAIN),
        NativeField::from_u8(depth as u8),
        left,
        right,
    ])
    .map_err(|error| error.to_string())
}

fn padding_leaf_native(index: usize) -> Result<NativeField, String> {
    MainnetV0::hash_psd2(&[
        ConsoleField::new_domain_separator(STATE_PADDING_DOMAIN),
        NativeField::from_u8(index as u8),
    ])
    .map_err(|error| error.to_string())
}

fn seat_is_zero(seat: &SeatOpening) -> bool {
    seat.address_commitment == NativeField::from_u64(0)
        && seat.key_commitment == NativeField::from_u64(0)
        && seat.stack == 0
        && seat.bet == 0
        && seat.total_bet == 0
        && seat.pending_addon == 0
        && seat.status == 0
        && !seat.folded
        && !seat.all_in
        && !seat.occupied
}

/// Compute the complete fixed-depth seat tree used by round transitions.
/// Slots outside `seat_capacity` are canonical padding and cannot smuggle a
/// hidden seat opening into the state root.
pub fn compute_full_seat_root_native(
    seats: &[SeatOpening; MAX_SEATS],
    seat_capacity: u8,
) -> Result<NativeField, String> {
    if !(2..=MAX_SEATS as u8).contains(&seat_capacity) {
        return Err("seat capacity is outside the fixed table".into());
    }
    if seats[usize::from(seat_capacity)..]
        .iter()
        .any(|seat| !seat_is_zero(seat))
    {
        return Err("seat tree is not canonically padded".into());
    }
    let mut level = Vec::with_capacity(1 << STATE_TREE_DEPTH);
    for (index, seat) in seats.iter().enumerate() {
        level.push(if index < usize::from(seat_capacity) {
            hash_seat_native(index, seat)?
        } else {
            padding_leaf_native(index)?
        });
    }
    for index in MAX_SEATS..(1 << STATE_TREE_DEPTH) {
        level.push(padding_leaf_native(index)?);
    }
    for depth in 0..STATE_TREE_DEPTH {
        level = level
            .chunks_exact(2)
            .map(|pair| hash_node_native(depth, pair[0], pair[1]))
            .collect::<std::result::Result<Vec<_>, String>>()?;
    }
    Ok(level[0])
}

/// Build the canonical fixed-depth Merkle opening for one seat from the full
/// Aleo-native table state. Product runtimes use this helper directly so they
/// never need a parallel seat-tree implementation or an intermediate host
/// state format.
pub fn build_state_path_native(
    seats: &[SeatOpening; MAX_SEATS],
    seat_capacity: u8,
    leaf_index: u8,
) -> Result<StatePath, String> {
    if !(2..=MAX_SEATS as u8).contains(&seat_capacity) || leaf_index >= seat_capacity {
        return Err("seat path index is outside the canonical table".into());
    }
    if seats[usize::from(seat_capacity)..]
        .iter()
        .any(|seat| !seat_is_zero(seat))
    {
        return Err("seat tree is not canonically padded".into());
    }
    let mut level = Vec::with_capacity(1 << STATE_TREE_DEPTH);
    for (index, seat) in seats.iter().enumerate() {
        level.push(if index < usize::from(seat_capacity) {
            hash_seat_native(index, seat)?
        } else {
            padding_leaf_native(index)?
        });
    }
    for index in MAX_SEATS..(1 << STATE_TREE_DEPTH) {
        level.push(padding_leaf_native(index)?);
    }
    let mut index = usize::from(leaf_index);
    let mut siblings = [NativeField::from_u64(0); STATE_TREE_DEPTH];
    for (depth, sibling) in siblings.iter_mut().enumerate() {
        *sibling = level[index ^ 1];
        level = level
            .chunks_exact(2)
            .map(|pair| hash_node_native(depth, pair[0], pair[1]))
            .collect::<Result<Vec<_>, String>>()?;
        index /= 2;
    }
    Ok(StatePath {
        leaf_index,
        siblings,
    })
}

pub fn compute_seat_root_native(
    leaf: NativeField,
    path: &StatePath,
) -> Result<NativeField, String> {
    if usize::from(path.leaf_index) >= MAX_SEATS {
        return Err("seat path index is outside the fixed table".into());
    }
    let mut current = leaf;
    for depth in 0..STATE_TREE_DEPTH {
        current = if (path.leaf_index >> depth) & 1 == 0 {
            hash_node_native(depth, current, path.siblings[depth])?
        } else {
            hash_node_native(depth, path.siblings[depth], current)?
        };
    }
    Ok(current)
}

pub fn compose_state_root_native(
    global_root: NativeField,
    seats_root: NativeField,
    bets_root: NativeField,
) -> Result<NativeField, String> {
    MainnetV0::hash_psd4(&[
        ConsoleField::new_domain_separator(STATE_ROOT_DOMAIN),
        global_root,
        seats_root,
        bets_root,
    ])
    .map_err(|error| error.to_string())
}

pub fn expected_next_turn(global: &BettingGlobal, actor: u8) -> Result<u8, String> {
    let needs_action = global.active_mask & (!global.acted_mask | !global.matched_mask);
    for offset in 1..=usize::from(global.seat_capacity) {
        let candidate = (usize::from(actor) + offset) % usize::from(global.seat_capacity);
        if needs_action & (1u16 << candidate) != 0 {
            return Ok(candidate as u8);
        }
    }
    Err("continue transition has no next actionable seat".into())
}

pub(crate) type E = AleoV0;
pub(crate) type CircuitField = Field<E>;

#[derive(Clone)]
pub(crate) struct CircuitBettingGlobal {
    pub table_id: CircuitField,
    pub rules_root: CircuitField,
    pub hand_id: U32<E>,
    pub call_seq: U32<E>,
    pub street: U8<E>,
    pub current_turn: U8<E>,
    pub seat_capacity: U8<E>,
    pub button: U8<E>,
    pub acted_mask: U16<E>,
    pub occupied_mask: U16<E>,
    pub live_mask: U16<E>,
    pub active_mask: U16<E>,
    pub matched_mask: U16<E>,
    pub dealt_mask: U16<E>,
    pub deck_contributor_mask: U16<E>,
    pub current_bet: U64<E>,
    pub min_raise: U64<E>,
    pub pot: U64<E>,
    pub chip_pool: U64<E>,
    pub reveal_phase: U8<E>,
    pub community_cards_count: U8<E>,
    pub cards_dealt: U8<E>,
    pub runout_count: U8<E>,
    pub shared_prefix_len: U8<E>,
    pub second_board_cards_count: U8<E>,
    pub other_global_root: CircuitField,
}

#[derive(Clone)]
pub(crate) struct CircuitSeat {
    pub address_commitment: CircuitField,
    pub key_commitment: CircuitField,
    pub stack: U64<E>,
    pub bet: U64<E>,
    pub total_bet: U64<E>,
    pub pending_addon: U64<E>,
    pub status: U8<E>,
    pub folded: Boolean<E>,
    pub all_in: Boolean<E>,
    pub occupied: Boolean<E>,
}

#[derive(Clone)]
pub(crate) struct CircuitLifecycle {
    pub table_id: CircuitField,
    pub hand_id: U32<E>,
    pub call_seq: U32<E>,
    pub street: U8<E>,
    pub current_turn: U8<E>,
    pub deadline_subject: U8<E>,
    pub timeout_blocks: U32<E>,
    pub time_bank_root: CircuitField,
}

#[derive(Clone)]
pub(crate) struct CircuitRevealLifecycle {
    pub table_id: CircuitField,
    pub hand_id: U32<E>,
    pub call_seq: U32<E>,
    pub phase: U8<E>,
    pub action_index: U16<E>,
    pub timeout_blocks: U32<E>,
    pub overlay_root: CircuitField,
}

#[derive(Clone)]
pub(crate) struct CircuitTerminalLifecycle {
    pub table_id: CircuitField,
    pub hand_id: U32<E>,
    pub call_seq: U32<E>,
    pub phase: U8<E>,
    pub settlement_commitment: CircuitField,
    pub custody_commitment: CircuitField,
}

#[derive(Clone)]
pub(crate) struct CircuitRules {
    pub table_id: CircuitField,
    pub max_players: U8<E>,
    pub small_blind: U64<E>,
    pub big_blind: U64<E>,
    pub betting_timeout_blocks: U32<E>,
    pub reveal_timeout_blocks: U32<E>,
    pub rit_mode: U8<E>,
    pub other_rules_root: CircuitField,
}

#[derive(Clone)]
pub(crate) struct CircuitFeeConfig {
    pub rake_bps: U16<E>,
    pub rake_cap: U64<E>,
    pub operator_share_bps: U16<E>,
    pub operator_recipient: CircuitField,
    pub protocol_recipient: CircuitField,
}

pub(crate) fn domain(value: &str) -> CircuitField {
    CircuitField::constant(NativeField::new_domain_separator(value))
}

pub(crate) fn constant(value: u64) -> CircuitField {
    CircuitField::constant(NativeField::from_u64(value))
}

pub(crate) fn assert_eq(lhs: impl Into<CircuitField>, rhs: impl Into<CircuitField>) {
    E::assert_eq(lhs.into(), rhs.into()).expect("incremental equality failed");
}

pub(crate) fn assert_true(value: &Boolean<E>) {
    assert_eq(CircuitField::from_boolean(value), CircuitField::one());
}

pub(crate) fn u8_constant(value: u8) -> U8<E> {
    U8::constant(ConsoleU8::new(value))
}

pub(crate) fn inject_global(global: &BettingGlobal) -> CircuitBettingGlobal {
    CircuitBettingGlobal {
        table_id: CircuitField::new(Mode::Private, global.table_id),
        rules_root: CircuitField::new(Mode::Private, global.rules_root),
        hand_id: U32::new(Mode::Private, ConsoleU32::new(global.hand_id)),
        call_seq: U32::new(Mode::Private, ConsoleU32::new(global.call_seq)),
        street: U8::new(Mode::Private, ConsoleU8::new(global.street)),
        current_turn: U8::new(Mode::Private, ConsoleU8::new(global.current_turn)),
        seat_capacity: U8::new(Mode::Private, ConsoleU8::new(global.seat_capacity)),
        button: U8::new(Mode::Private, ConsoleU8::new(global.button)),
        acted_mask: U16::new(Mode::Private, ConsoleU16::new(global.acted_mask)),
        occupied_mask: U16::new(Mode::Private, ConsoleU16::new(global.occupied_mask)),
        live_mask: U16::new(Mode::Private, ConsoleU16::new(global.live_mask)),
        active_mask: U16::new(Mode::Private, ConsoleU16::new(global.active_mask)),
        matched_mask: U16::new(Mode::Private, ConsoleU16::new(global.matched_mask)),
        dealt_mask: U16::new(Mode::Private, ConsoleU16::new(global.dealt_mask)),
        deck_contributor_mask: U16::new(
            Mode::Private,
            ConsoleU16::new(global.deck_contributor_mask),
        ),
        current_bet: U64::new(Mode::Private, ConsoleU64::new(global.current_bet)),
        min_raise: U64::new(Mode::Private, ConsoleU64::new(global.min_raise)),
        pot: U64::new(Mode::Private, ConsoleU64::new(global.pot)),
        chip_pool: U64::new(Mode::Private, ConsoleU64::new(global.chip_pool)),
        reveal_phase: U8::new(Mode::Private, ConsoleU8::new(global.reveal_phase)),
        community_cards_count: U8::new(Mode::Private, ConsoleU8::new(global.community_cards_count)),
        cards_dealt: U8::new(Mode::Private, ConsoleU8::new(global.cards_dealt)),
        runout_count: U8::new(Mode::Private, ConsoleU8::new(global.runout_count)),
        shared_prefix_len: U8::new(Mode::Private, ConsoleU8::new(global.shared_prefix_len)),
        second_board_cards_count: U8::new(
            Mode::Private,
            ConsoleU8::new(global.second_board_cards_count),
        ),
        other_global_root: CircuitField::new(Mode::Private, global.other_global_root),
    }
}

pub(crate) fn inject_seat(seat: &SeatOpening) -> CircuitSeat {
    CircuitSeat {
        address_commitment: CircuitField::new(Mode::Private, seat.address_commitment),
        key_commitment: CircuitField::new(Mode::Private, seat.key_commitment),
        stack: U64::new(Mode::Private, ConsoleU64::new(seat.stack)),
        bet: U64::new(Mode::Private, ConsoleU64::new(seat.bet)),
        total_bet: U64::new(Mode::Private, ConsoleU64::new(seat.total_bet)),
        pending_addon: U64::new(Mode::Private, ConsoleU64::new(seat.pending_addon)),
        status: U8::new(Mode::Private, ConsoleU8::new(seat.status)),
        folded: Boolean::new(Mode::Private, seat.folded),
        all_in: Boolean::new(Mode::Private, seat.all_in),
        occupied: Boolean::new(Mode::Private, seat.occupied),
    }
}

pub(crate) fn inject_lifecycle(lifecycle: &BettingLifecycle) -> CircuitLifecycle {
    CircuitLifecycle {
        table_id: CircuitField::new(Mode::Private, lifecycle.table_id),
        hand_id: U32::new(Mode::Private, ConsoleU32::new(lifecycle.hand_id)),
        call_seq: U32::new(Mode::Private, ConsoleU32::new(lifecycle.call_seq)),
        street: U8::new(Mode::Private, ConsoleU8::new(lifecycle.street)),
        current_turn: U8::new(Mode::Private, ConsoleU8::new(lifecycle.current_turn)),
        deadline_subject: U8::new(Mode::Private, ConsoleU8::new(lifecycle.deadline_subject)),
        timeout_blocks: U32::new(Mode::Private, ConsoleU32::new(lifecycle.timeout_blocks)),
        time_bank_root: CircuitField::new(Mode::Private, lifecycle.time_bank_root),
    }
}

pub(crate) fn inject_reveal_lifecycle(lifecycle: &RevealLifecycle) -> CircuitRevealLifecycle {
    CircuitRevealLifecycle {
        table_id: CircuitField::new(Mode::Private, lifecycle.table_id),
        hand_id: U32::new(Mode::Private, ConsoleU32::new(lifecycle.hand_id)),
        call_seq: U32::new(Mode::Private, ConsoleU32::new(lifecycle.call_seq)),
        phase: U8::new(Mode::Private, ConsoleU8::new(lifecycle.phase)),
        action_index: U16::new(Mode::Private, ConsoleU16::new(lifecycle.action_index)),
        timeout_blocks: U32::new(Mode::Private, ConsoleU32::new(lifecycle.timeout_blocks)),
        overlay_root: CircuitField::new(Mode::Private, lifecycle.overlay_root),
    }
}

pub(crate) fn inject_terminal_lifecycle(lifecycle: &TerminalLifecycle) -> CircuitTerminalLifecycle {
    CircuitTerminalLifecycle {
        table_id: CircuitField::new(Mode::Private, lifecycle.table_id),
        hand_id: U32::new(Mode::Private, ConsoleU32::new(lifecycle.hand_id)),
        call_seq: U32::new(Mode::Private, ConsoleU32::new(lifecycle.call_seq)),
        phase: U8::new(Mode::Private, ConsoleU8::new(lifecycle.phase)),
        settlement_commitment: CircuitField::new(Mode::Private, lifecycle.settlement_commitment),
        custody_commitment: CircuitField::new(Mode::Private, lifecycle.custody_commitment),
    }
}

pub(crate) fn inject_rules(rules: &BettingRules) -> CircuitRules {
    CircuitRules {
        table_id: CircuitField::new(Mode::Private, rules.table_id),
        max_players: U8::new(Mode::Private, ConsoleU8::new(rules.max_players)),
        small_blind: U64::new(Mode::Private, ConsoleU64::new(rules.small_blind)),
        big_blind: U64::new(Mode::Private, ConsoleU64::new(rules.big_blind)),
        betting_timeout_blocks: U32::new(
            Mode::Private,
            ConsoleU32::new(rules.betting_timeout_blocks),
        ),
        reveal_timeout_blocks: U32::new(
            Mode::Private,
            ConsoleU32::new(rules.reveal_timeout_blocks),
        ),
        rit_mode: U8::new(Mode::Private, ConsoleU8::new(rules.rit_mode)),
        other_rules_root: CircuitField::new(Mode::Private, rules.other_rules_root),
    }
}

pub(crate) fn inject_fee_config(config: &FeeConfig) -> CircuitFeeConfig {
    CircuitFeeConfig {
        rake_bps: U16::new(Mode::Private, ConsoleU16::new(config.rake_bps)),
        rake_cap: U64::new(Mode::Private, ConsoleU64::new(config.rake_cap)),
        operator_share_bps: U16::new(Mode::Private, ConsoleU16::new(config.operator_share_bps)),
        operator_recipient: CircuitField::new(Mode::Private, config.operator_recipient),
        protocol_recipient: CircuitField::new(Mode::Private, config.protocol_recipient),
    }
}

pub(crate) fn hash_global(global: &CircuitBettingGlobal) -> CircuitField {
    E::hash_psd8(&[
        domain(BETTING_GLOBAL_DOMAIN),
        global.table_id.clone(),
        global.rules_root.clone(),
        global.hand_id.to_field(),
        global.call_seq.to_field(),
        global.street.to_field(),
        global.current_turn.to_field(),
        global.seat_capacity.to_field(),
        global.button.to_field(),
        global.acted_mask.to_field(),
        global.occupied_mask.to_field(),
        global.live_mask.to_field(),
        global.active_mask.to_field(),
        global.matched_mask.to_field(),
        global.dealt_mask.to_field(),
        global.deck_contributor_mask.to_field(),
        global.current_bet.to_field(),
        global.min_raise.to_field(),
        global.pot.to_field(),
        global.chip_pool.to_field(),
        global.reveal_phase.to_field(),
        global.community_cards_count.to_field(),
        global.cards_dealt.to_field(),
        global.runout_count.to_field(),
        global.shared_prefix_len.to_field(),
        global.second_board_cards_count.to_field(),
        global.other_global_root.clone(),
    ])
}

pub(crate) fn hash_seat(index: &U8<E>, seat: &CircuitSeat) -> CircuitField {
    E::hash_psd8(&[
        domain(SEAT_DOMAIN),
        index.to_field(),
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
    ])
}

pub(crate) fn hash_bet_vector(capacity: &U8<E>, bets: &[U64<E>]) -> CircuitField {
    let mut fields = Vec::with_capacity(MAX_SEATS + 2);
    fields.push(domain(BET_VECTOR_DOMAIN));
    fields.push(capacity.to_field());
    fields.extend(bets.iter().map(U64::to_field));
    E::hash_psd8(&fields)
}

pub(crate) fn hash_lifecycle(lifecycle: &CircuitLifecycle) -> CircuitField {
    E::hash_psd8(&[
        domain(BETTING_LIFECYCLE_DOMAIN),
        lifecycle.table_id.clone(),
        lifecycle.hand_id.to_field(),
        lifecycle.call_seq.to_field(),
        lifecycle.street.to_field(),
        lifecycle.current_turn.to_field(),
        lifecycle.deadline_subject.to_field(),
        lifecycle.timeout_blocks.to_field(),
        lifecycle.time_bank_root.clone(),
    ])
}

pub(crate) fn hash_reveal_lifecycle(lifecycle: &CircuitRevealLifecycle) -> CircuitField {
    E::hash_psd8(&[
        domain(REVEAL_LIFECYCLE_DOMAIN),
        lifecycle.table_id.clone(),
        lifecycle.hand_id.to_field(),
        lifecycle.call_seq.to_field(),
        lifecycle.phase.to_field(),
        lifecycle.action_index.to_field(),
        lifecycle.timeout_blocks.to_field(),
        lifecycle.overlay_root.clone(),
    ])
}

pub(crate) fn hash_terminal_lifecycle(lifecycle: &CircuitTerminalLifecycle) -> CircuitField {
    E::hash_psd8(&[
        domain(TERMINAL_LIFECYCLE_DOMAIN),
        lifecycle.table_id.clone(),
        lifecycle.hand_id.to_field(),
        lifecycle.call_seq.to_field(),
        lifecycle.phase.to_field(),
        lifecycle.settlement_commitment.clone(),
        lifecycle.custody_commitment.clone(),
    ])
}

pub(crate) fn hash_rules(rules: &CircuitRules) -> CircuitField {
    E::hash_psd8(&[
        domain(BETTING_RULES_DOMAIN),
        rules.table_id.clone(),
        rules.max_players.to_field(),
        rules.small_blind.to_field(),
        rules.big_blind.to_field(),
        rules.betting_timeout_blocks.to_field(),
        rules.reveal_timeout_blocks.to_field(),
        rules.rit_mode.to_field(),
        rules.other_rules_root.clone(),
    ])
}

pub(crate) fn hash_fee_config(config: &CircuitFeeConfig) -> CircuitField {
    E::hash_psd8(&[
        domain(FEE_CONFIG_DOMAIN),
        config.rake_bps.to_field(),
        config.rake_cap.to_field(),
        config.operator_share_bps.to_field(),
        config.operator_recipient.clone(),
        config.protocol_recipient.clone(),
    ])
}

pub(crate) fn constrain_fee_config(config: &CircuitFeeConfig) {
    let denominator = U16::constant(ConsoleU16::new(10_000));
    assert_true(&config.rake_bps.is_less_than_or_equal(&denominator));
    assert_true(
        &config
            .operator_share_bps
            .is_less_than_or_equal(&denominator),
    );
    assert_true(
        &config
            .operator_recipient
            .is_not_equal(&CircuitField::zero()),
    );
    assert_true(
        &config
            .protocol_recipient
            .is_not_equal(&CircuitField::zero()),
    );
}

fn node(depth: usize, left: CircuitField, right: CircuitField) -> CircuitField {
    E::hash_psd4(&[
        domain(STATE_NODE_DOMAIN),
        constant(depth as u64),
        left,
        right,
    ])
}

fn padding_leaf(index: usize) -> CircuitField {
    E::hash_psd2(&[domain(STATE_PADDING_DOMAIN), constant(index as u64)])
}

pub(crate) fn inject_seats(seats: &[SeatOpening; MAX_SEATS]) -> Vec<CircuitSeat> {
    seats.iter().map(inject_seat).collect()
}

pub(crate) fn compute_full_seat_root(seats: &[CircuitSeat], capacity: &U8<E>) -> CircuitField {
    let mut level = Vec::with_capacity(1 << STATE_TREE_DEPTH);
    for (index, seat) in seats.iter().enumerate() {
        let in_capacity = u8_constant(index as u8).is_less_than(capacity);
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
            assert_equal_when(&in_capacity.clone().not(), value, CircuitField::zero());
        }
        level.push(CircuitField::ternary(
            &in_capacity,
            &hash_seat(&u8_constant(index as u8), seat),
            &padding_leaf(index),
        ));
    }
    for index in MAX_SEATS..(1 << STATE_TREE_DEPTH) {
        level.push(padding_leaf(index));
    }
    for depth in 0..STATE_TREE_DEPTH {
        level = level
            .chunks_exact(2)
            .map(|pair| node(depth, pair[0].clone(), pair[1].clone()))
            .collect();
    }
    level[0].clone()
}

pub(crate) fn compute_seat_root(
    leaf: &CircuitField,
    path: &StatePath,
    index: &U8<E>,
) -> CircuitField {
    let actual = U8::new(Mode::Private, ConsoleU8::new(path.leaf_index));
    assert_eq(actual.to_field(), index.to_field());
    let bits = index.to_bits_le();
    let mut current = leaf.clone();
    for depth in 0..STATE_TREE_DEPTH {
        let sibling = CircuitField::new(Mode::Private, path.siblings[depth]);
        let left = CircuitField::ternary(&bits[depth], &sibling, &current);
        let right = CircuitField::ternary(&bits[depth], &current, &sibling);
        current = node(depth, left, right);
    }
    current
}

pub(crate) fn compose_state_root(
    global_root: CircuitField,
    seats_root: CircuitField,
    bets_root: CircuitField,
) -> CircuitField {
    E::hash_psd4(&[
        domain(STATE_ROOT_DOMAIN),
        global_root,
        seats_root,
        bets_root,
    ])
}

pub(crate) fn inject_and_bind_bets(
    bets: &[u64; MAX_SEATS],
    capacity: &U8<E>,
    actor: &U8<E>,
    actor_bet: &U64<E>,
) -> Vec<U64<E>> {
    let values = bets
        .iter()
        .map(|bet| U64::new(Mode::Private, ConsoleU64::new(*bet)))
        .collect::<Vec<_>>();
    for (index, bet) in values.iter().enumerate() {
        let seat = u8_constant(index as u8);
        let in_capacity = seat.is_less_than(capacity);
        assert_equal_when(&in_capacity.not(), bet.to_field(), CircuitField::zero());
        assert_equal_when(&actor.is_equal(&seat), bet.to_field(), actor_bet.to_field());
    }
    values
}

pub(crate) fn replace_actor_bet(
    pre_bets: &[U64<E>],
    actor: &U8<E>,
    post_actor_bet: &U64<E>,
) -> Vec<U64<E>> {
    pre_bets
        .iter()
        .enumerate()
        .map(|(index, bet)| {
            U64::ternary(
                &actor.is_equal(&u8_constant(index as u8)),
                post_actor_bet,
                bet,
            )
        })
        .collect()
}

pub(crate) fn assert_equal_when(
    gate: &Boolean<E>,
    lhs: impl Into<CircuitField>,
    rhs: impl Into<CircuitField>,
) {
    assert_eq(
        CircuitField::from_boolean(gate) * (lhs.into() - rhs.into()),
        CircuitField::zero(),
    );
}

pub(crate) fn select_mask_bit(mask: &U16<E>, index: &U8<E>) -> Boolean<E> {
    let bits = mask.to_bits_le();
    let mut selected = Boolean::constant(false);
    for seat in 0..MAX_SEATS {
        selected |= &index.is_equal(&u8_constant(seat as u8)) & &bits[seat];
    }
    selected
}

pub(crate) fn set_mask_bit(mask: &U16<E>, index: &U8<E>) -> U16<E> {
    let mut bits = mask.to_bits_le();
    for seat in 0..MAX_SEATS {
        bits[seat] |= index.is_equal(&u8_constant(seat as u8));
    }
    U16::from_bits_le(&bits)
}

fn successor(current: &U8<E>, capacity: &U8<E>) -> U8<E> {
    let plus_one = current + u8_constant(1);
    U8::ternary(&plus_one.is_equal(capacity), &U8::zero(), &plus_one)
}

pub(crate) fn constrain_next_turn(global: &CircuitBettingGlobal, actor: &U8<E>, next: &U8<E>) {
    let active = global.active_mask.to_bits_le();
    let acted = global.acted_mask.to_bits_le();
    let matched = global.matched_mask.to_bits_le();
    let needs_bits = std::array::from_fn::<Boolean<E>, MAX_SEATS, _>(|index| {
        &active[index] & &(&acted[index].clone().not() | &matched[index].clone().not())
    });
    let needs_mask = U16::from_bits_le(
        &needs_bits
            .iter()
            .cloned()
            .chain(std::iter::repeat_n(
                Boolean::constant(false),
                16 - MAX_SEATS,
            ))
            .collect::<Vec<_>>(),
    );
    let mut cursor = actor.clone();
    let mut found = Boolean::constant(false);
    for _ in 0..MAX_SEATS {
        cursor = successor(&cursor, &global.seat_capacity);
        let needs_action = select_mask_bit(&needs_mask, &cursor);
        let first = &found.clone().not() & &needs_action;
        assert_equal_when(&first, next.to_field(), cursor.to_field());
        found |= needs_action;
    }
    assert_true(&found);
    assert_true(&next.is_less_than(&global.seat_capacity));
}

pub(crate) fn constrain_rules(rules: &CircuitRules) {
    assert_true(&rules.table_id.is_not_equal(&CircuitField::zero()));
    assert_true(&rules.max_players.is_greater_than_or_equal(&u8_constant(2)));
    assert_true(
        &rules
            .max_players
            .is_less_than_or_equal(&u8_constant(MAX_SEATS as u8)),
    );
    assert_true(&rules.small_blind.is_not_equal(&U64::zero()));
    assert_true(&rules.big_blind.is_greater_than_or_equal(&rules.small_blind));
    assert_true(&rules.betting_timeout_blocks.is_not_equal(&U32::zero()));
    assert_true(&rules.reveal_timeout_blocks.is_not_equal(&U32::zero()));
    assert_true(&rules.rit_mode.is_less_than_or_equal(&u8_constant(1)));
    assert_true(&rules.other_rules_root.is_not_equal(&CircuitField::zero()));
}

pub(crate) fn constrain_global(global: &CircuitBettingGlobal) {
    assert_true(&global.table_id.is_not_equal(&CircuitField::zero()));
    assert_true(&global.rules_root.is_not_equal(&CircuitField::zero()));
    assert_true(&global.other_global_root.is_not_equal(&CircuitField::zero()));
    assert_true(
        &global
            .seat_capacity
            .is_greater_than_or_equal(&u8_constant(2)),
    );
    assert_true(
        &global
            .seat_capacity
            .is_less_than_or_equal(&u8_constant(MAX_SEATS as u8)),
    );
    assert_true(&global.current_turn.is_less_than(&global.seat_capacity));
    let betting = global.street.is_equal(&u8_constant(2))
        | global.street.is_equal(&u8_constant(3))
        | global.street.is_equal(&u8_constant(4))
        | global.street.is_equal(&u8_constant(5));
    assert_true(&betting);
    assert_true(&global.reveal_phase.is_equal(&U8::zero()));
    assert_true(&global.runout_count.is_less_than_or_equal(&u8_constant(2)));
    constrain_runout_schedule(global);

    let masks = [
        global.acted_mask.to_bits_le(),
        global.occupied_mask.to_bits_le(),
        global.live_mask.to_bits_le(),
        global.active_mask.to_bits_le(),
        global.matched_mask.to_bits_le(),
        global.dealt_mask.to_bits_le(),
        global.deck_contributor_mask.to_bits_le(),
    ];
    for index in 0..16 {
        let in_capacity = if index < MAX_SEATS {
            u8_constant(index as u8).is_less_than(&global.seat_capacity)
        } else {
            Boolean::constant(false)
        };
        for mask in &masks {
            assert_true(&(&in_capacity | &mask[index].clone().not()));
        }
    }
    let occupied = &masks[1];
    let live = &masks[2];
    let active = &masks[3];
    let matched = &masks[4];
    let dealt = &masks[5];
    let contributors = &masks[6];
    for index in 0..16 {
        assert_true(&(&active[index].clone().not() | &occupied[index]));
        assert_true(&(&live[index].clone().not() | &occupied[index]));
        assert_true(&(&active[index].clone().not() | &live[index]));
        assert_true(&(&matched[index].clone().not() | &active[index]));
        assert_true(&(&live[index].clone().not() | &dealt[index]));
        assert_true(&(&contributors[index].clone().not() | &dealt[index]));
    }
}

pub(crate) fn constrain_reveal_global(global: &CircuitBettingGlobal) {
    assert_true(&global.table_id.is_not_equal(&CircuitField::zero()));
    assert_true(&global.rules_root.is_not_equal(&CircuitField::zero()));
    assert_true(&global.other_global_root.is_not_equal(&CircuitField::zero()));
    assert_true(
        &global
            .seat_capacity
            .is_greater_than_or_equal(&u8_constant(2)),
    );
    assert_true(
        &global
            .seat_capacity
            .is_less_than_or_equal(&u8_constant(MAX_SEATS as u8)),
    );
    assert_eq(global.current_turn.to_field(), constant(u64::from(u8::MAX)));
    let reveal = global.street.is_equal(&u8_constant(3))
        | global.street.is_equal(&u8_constant(4))
        | global.street.is_equal(&u8_constant(5));
    assert_true(&reveal);
    assert_eq(global.reveal_phase.to_field(), global.street.to_field());
    assert_eq(global.current_bet.to_field(), CircuitField::zero());
    assert_eq(global.min_raise.to_field(), CircuitField::zero());
    assert_true(
        &global
            .runout_count
            .is_greater_than_or_equal(&u8_constant(1)),
    );
    assert_true(&global.runout_count.is_less_than_or_equal(&u8_constant(2)));
    assert_true(
        &global
            .community_cards_count
            .is_less_than_or_equal(&u8_constant(5)),
    );
    assert_true(&global.cards_dealt.is_less_than_or_equal(&u8_constant(52)));
    assert_true(
        &global
            .second_board_cards_count
            .is_less_than_or_equal(&u8_constant(5)),
    );
    constrain_runout_schedule(global);

    let masks = [
        global.acted_mask.to_bits_le(),
        global.occupied_mask.to_bits_le(),
        global.live_mask.to_bits_le(),
        global.active_mask.to_bits_le(),
        global.matched_mask.to_bits_le(),
        global.dealt_mask.to_bits_le(),
        global.deck_contributor_mask.to_bits_le(),
    ];
    for index in 0..16 {
        let in_capacity = if index < MAX_SEATS {
            u8_constant(index as u8).is_less_than(&global.seat_capacity)
        } else {
            Boolean::constant(false)
        };
        for mask in &masks {
            assert_true(&(&in_capacity | &mask[index].clone().not()));
        }
    }
    let occupied = &masks[1];
    let live = &masks[2];
    let active = &masks[3];
    let matched = &masks[4];
    let dealt = &masks[5];
    let contributors = &masks[6];
    for index in 0..16 {
        assert_true(&(&active[index].clone().not() | &occupied[index]));
        assert_true(&(&live[index].clone().not() | &occupied[index]));
        assert_true(&(&active[index].clone().not() | &live[index]));
        assert_true(&(&matched[index].clone().not() | &active[index]));
        assert_true(&(&live[index].clone().not() | &dealt[index]));
        assert_true(&(&contributors[index].clone().not() | &dealt[index]));
    }
}

pub(crate) fn constrain_terminal_global(global: &CircuitBettingGlobal) {
    assert_true(&global.table_id.is_not_equal(&CircuitField::zero()));
    assert_true(&global.rules_root.is_not_equal(&CircuitField::zero()));
    assert_true(&global.other_global_root.is_not_equal(&CircuitField::zero()));
    assert_true(
        &global
            .seat_capacity
            .is_greater_than_or_equal(&u8_constant(2)),
    );
    assert_true(
        &global
            .seat_capacity
            .is_less_than_or_equal(&u8_constant(MAX_SEATS as u8)),
    );
    assert_true(&global.button.is_less_than(&global.seat_capacity));
    assert_eq(global.street.to_field(), constant(6));
    assert_eq(global.current_turn.to_field(), constant(u64::from(u8::MAX)));
    assert_eq(global.reveal_phase.to_field(), constant(6));
    for value in [
        global.acted_mask.to_field(),
        global.live_mask.to_field(),
        global.active_mask.to_field(),
        global.matched_mask.to_field(),
        global.dealt_mask.to_field(),
        global.deck_contributor_mask.to_field(),
        global.current_bet.to_field(),
        global.min_raise.to_field(),
        global.pot.to_field(),
        global.community_cards_count.to_field(),
        global.cards_dealt.to_field(),
        global.runout_count.to_field(),
        global.shared_prefix_len.to_field(),
        global.second_board_cards_count.to_field(),
    ] {
        assert_eq(value, CircuitField::zero());
    }
    let occupied = global.occupied_mask.to_bits_le();
    for (index, bit) in occupied.iter().enumerate() {
        let in_capacity = if index < MAX_SEATS {
            u8_constant(index as u8).is_less_than(&global.seat_capacity)
        } else {
            Boolean::constant(false)
        };
        assert_true(&(&in_capacity | &bit.clone().not()));
    }
}

fn constrain_runout_schedule(global: &CircuitBettingGlobal) {
    assert_true(
        &global
            .community_cards_count
            .is_less_than_or_equal(&u8_constant(5)),
    );
    assert_true(&global.cards_dealt.is_less_than_or_equal(&u8_constant(52)));
    assert_true(
        &global
            .shared_prefix_len
            .is_less_than_or_equal(&u8_constant(4)),
    );
    assert_true(
        &global
            .second_board_cards_count
            .is_less_than_or_equal(&u8_constant(5)),
    );

    let one = global.runout_count.is_equal(&u8_constant(1));
    assert_equal_when(
        &one,
        global.shared_prefix_len.to_field(),
        CircuitField::zero(),
    );
    assert_equal_when(
        &one,
        global.second_board_cards_count.to_field(),
        CircuitField::zero(),
    );

    let two = global.runout_count.is_equal(&u8_constant(2));
    let shared_canonical = global.shared_prefix_len.is_equal(&U8::zero())
        | global.shared_prefix_len.is_equal(&u8_constant(3))
        | global.shared_prefix_len.is_equal(&u8_constant(4));
    assert_true(&(&two.clone().not() | &shared_canonical));
    assert_true(
        &(&two.clone().not()
            | &global
                .shared_prefix_len
                .is_less_than_or_equal(&global.community_cards_count)),
    );
    assert_true(
        &(&two.not()
            | &global
                .second_board_cards_count
                .is_greater_than_or_equal(&global.shared_prefix_len)),
    );
}
