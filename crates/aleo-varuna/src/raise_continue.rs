use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::Field as ConsoleField,
};

use crate::{
    incremental_state::{
        BettingGlobal, BettingLifecycle, CircuitBettingGlobal, CircuitField, CircuitLifecycle,
        CircuitSeat, E, IncrementalContinueWitness, MAX_SEATS, SeatOpening, assert_eq, assert_true,
        compose_state_root, compose_state_root_native, compute_seat_root, compute_seat_root_native,
        constant, constrain_global, constrain_next_turn, constrain_rules, domain,
        expected_next_turn, hash_bet_vector, hash_bet_vector_native, hash_global,
        hash_global_native, hash_lifecycle, hash_lifecycle_native, hash_rules, hash_rules_native,
        hash_seat, hash_seat_native, inject_and_bind_bets, inject_global, inject_lifecycle,
        inject_rules, inject_seat, replace_actor_bet, select_mask_bit, u8_constant,
    },
    transition::{
        AsyncTransition, NativeField, hash_async_transition_circuit, inject_async_transition,
    },
};

pub const PROTOCOL_VERSION: u8 = 1;
pub const RAISE_CONTINUE_PUBLIC_INPUT_COUNT: usize = 23;
pub const RAISE_CONTINUE_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.raise-continue.incremental.async.v1";
pub const RAISE_CONTINUE_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.raise-continue.incremental.async.v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaiseContinuePublicInputs {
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
    pub target_total_bet: u64,
    pub stack_debit: u64,
    pub next_turn: u8,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl RaiseContinuePublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; RAISE_CONTINUE_PUBLIC_INPUT_COUNT] {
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
            NativeField::from_u64(self.target_total_bet),
            NativeField::from_u64(self.stack_debit),
            NativeField::from_u8(self.next_turn),
            self.pre_overlay_root,
            self.post_overlay_root,
            NativeField::from_u32(self.timeout_blocks),
            self.transition_commitment,
            self.nullifier,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaiseContinueWitness {
    pub transition: IncrementalContinueWitness,
    pub async_transition: AsyncTransition,
    pub target_total_bet: u64,
}

pub fn raise_continue_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(RAISE_CONTINUE_CIRCUIT_ID_DOMAIN)
}

fn nullifier(public: &RaiseContinuePublicInputs) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(
        RAISE_CONTINUE_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..22].iter().copied());
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

pub fn apply_raise_continue_native(
    witness: &IncrementalContinueWitness,
    target: u64,
) -> Result<(u64, BettingGlobal, SeatOpening, BettingLifecycle), String> {
    witness.pre_global.validate()?;
    witness.actor_pre.validate_active_actor()?;
    witness
        .pre_lifecycle
        .validate(witness.pre_global.seat_capacity)?;
    witness.rules.validate()?;
    let pre = witness.pre_global;
    let actor = pre.current_turn;
    let bit = 1u16 << actor;
    let before = witness.actor_pre;
    if witness.actor_path.leaf_index != actor
        || witness.seat_bets[usize::from(actor)] != before.bet
        || pre.active_mask & bit == 0
        || pre.acted_mask & bit != 0
        || target <= pre.current_bet
        || target <= before.bet
    {
        return Err("raise actor or target is not canonical".into());
    }
    let rules_root = hash_rules_native(&witness.rules)?;
    if rules_root != pre.rules_root
        || witness.rules.table_id != pre.table_id
        || witness.rules.max_players != pre.seat_capacity
        || witness.pre_lifecycle.table_id != pre.table_id
        || witness.pre_lifecycle.hand_id != pre.hand_id
        || witness.pre_lifecycle.call_seq != pre.call_seq
        || witness.pre_lifecycle.street != pre.street
        || witness.pre_lifecycle.current_turn != pre.current_turn
        || witness.pre_lifecycle.timeout_blocks != witness.rules.betting_timeout_blocks
    {
        return Err("raise rules or lifecycle opening is spliced".into());
    }
    let debit = target
        .checked_sub(before.bet)
        .ok_or("raise debit underflow")?;
    if debit > before.stack {
        return Err("raise debit exceeds stack".into());
    }
    let raise_delta = target
        .checked_sub(pre.current_bet)
        .ok_or("raise delta underflow")?;
    let post_stack = before
        .stack
        .checked_sub(debit)
        .ok_or("raise stack underflow")?;
    let all_in = post_stack == 0;
    let full_raise = raise_delta >= pre.min_raise;
    if !full_raise && !all_in {
        return Err("a short raise must be all-in".into());
    }
    let actor_post = SeatOpening {
        stack: post_stack,
        bet: target,
        total_bet: before
            .total_bet
            .checked_add(debit)
            .ok_or("raise total bet overflow")?,
        all_in,
        status: if all_in { 4 } else { 2 },
        ..before
    };
    let mut post = pre;
    post.call_seq = post
        .call_seq
        .checked_add(1)
        .ok_or("raise sequence overflow")?;
    post.current_bet = target;
    if full_raise {
        post.min_raise = raise_delta;
        post.acted_mask = (pre.acted_mask & !pre.active_mask) | bit;
    } else {
        // A short all-in increases the price but does not reopen raising for
        // seats that have already acted. They remain acted but become
        // unmatched and therefore must call or fold.
        post.acted_mask |= bit;
    }
    if all_in {
        post.active_mask &= !bit;
        post.matched_mask = 0;
    } else {
        post.matched_mask = bit;
    }
    post.current_turn = expected_next_turn(&post, actor)?;
    post.validate()?;
    let lifecycle = BettingLifecycle {
        table_id: post.table_id,
        hand_id: post.hand_id,
        call_seq: post.call_seq,
        street: post.street,
        current_turn: post.current_turn,
        deadline_subject: post.current_turn,
        timeout_blocks: witness.rules.betting_timeout_blocks,
        time_bank_root: witness.pre_lifecycle.time_bank_root,
    };
    lifecycle.validate(post.seat_capacity)?;
    Ok((debit, post, actor_post, lifecycle))
}

fn roots(
    witness: &IncrementalContinueWitness,
    post: &BettingGlobal,
    actor_post: &SeatOpening,
    post_lifecycle: &BettingLifecycle,
) -> Result<(NativeField, NativeField, NativeField, NativeField), String> {
    let actor = usize::from(witness.pre_global.current_turn);
    let mut post_bets = witness.seat_bets;
    post_bets[actor] = actor_post.bet;
    Ok((
        compose_state_root_native(
            hash_global_native(&witness.pre_global)?,
            compute_seat_root_native(
                hash_seat_native(actor, &witness.actor_pre)?,
                &witness.actor_path,
            )?,
            hash_bet_vector_native(witness.pre_global.seat_capacity, &witness.seat_bets)?,
        )?,
        compose_state_root_native(
            hash_global_native(post)?,
            compute_seat_root_native(hash_seat_native(actor, actor_post)?, &witness.actor_path)?,
            hash_bet_vector_native(post.seat_capacity, &post_bets)?,
        )?,
        hash_lifecycle_native(&witness.pre_lifecycle, witness.pre_global.seat_capacity)?,
        hash_lifecycle_native(post_lifecycle, post.seat_capacity)?,
    ))
}

pub fn derive_raise_continue_public_inputs(
    witness: &RaiseContinueWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<RaiseContinuePublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0) || fee_config_hash == NativeField::from_u64(0) {
        return Err("deployment identity is zero".into());
    }
    let (debit, post, actor_post, post_lifecycle) =
        apply_raise_continue_native(&witness.transition, witness.target_total_bet)?;
    let (pre_state, post_state, pre_lifecycle, post_lifecycle_root) =
        roots(&witness.transition, &post, &actor_post, &post_lifecycle)?;
    let transition = &witness.async_transition;
    transition.validate()?;
    if transition.circuit_id != raise_continue_circuit_id()
        || transition.manifest_digest != manifest_digest
        || transition.table_id != witness.transition.pre_global.table_id
        || transition.hand_id != witness.transition.pre_global.hand_id
        || transition.pre_call_seq != witness.transition.pre_global.call_seq
        || transition.post_call_seq != post.call_seq
        || transition.pre_state_root != pre_state
        || transition.post_state_root != post_state
        || transition.pre_lifecycle_root != pre_lifecycle
        || transition.post_lifecycle_root != post_lifecycle_root
        || transition.pre_overlay_root != transition.post_overlay_root
        || transition.timeout_blocks != witness.transition.rules.betting_timeout_blocks
    {
        return Err("proof-bound transition differs from raise openings".into());
    }
    let mut public = RaiseContinuePublicInputs {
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
        post_lifecycle_root,
        rules_root: witness.transition.pre_global.rules_root,
        fee_config_hash,
        actor_seat: witness.transition.pre_global.current_turn,
        actor: witness.transition.actor_pre.address_commitment,
        target_total_bet: witness.target_total_bet,
        stack_debit: debit,
        next_turn: post.current_turn,
        pre_overlay_root: transition.pre_overlay_root,
        post_overlay_root: transition.post_overlay_root,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    public.nullifier = nullifier(&public)?;
    Ok(public)
}

pub fn validate_raise_continue_native(
    public: &RaiseContinuePublicInputs,
    witness: &RaiseContinueWitness,
) -> Result<(), String> {
    if public.protocol_version != PROTOCOL_VERSION
        || public.circuit_id != raise_continue_circuit_id()
        || public.manifest_digest == NativeField::from_u64(0)
        || public.fee_config_hash == NativeField::from_u64(0)
        || public.nullifier == NativeField::from_u64(0)
    {
        return Err("raise relation identity is not canonical".into());
    }
    let expected = derive_raise_continue_public_inputs(
        witness,
        public.manifest_digest,
        public.fee_config_hash,
    )?;
    if &expected != public {
        return Err("raise public statement differs from its openings".into());
    }
    Ok(())
}

fn update_masks(
    pre: &CircuitBettingGlobal,
    actor: &U8<E>,
    actor_all_in: &Boolean<E>,
    full_raise: &Boolean<E>,
) -> (U16<E>, U16<E>, U16<E>) {
    let pre_acted = pre.acted_mask.to_bits_le();
    let pre_active = pre.active_mask.to_bits_le();
    let mut acted = pre_acted.clone();
    let mut active = pre_active.clone();
    let mut matched = pre.matched_mask.to_bits_le();
    for seat in 0..MAX_SEATS {
        let selected = actor.is_equal(&u8_constant(seat as u8));
        let full_acted = (&pre_acted[seat] & &pre_active[seat].clone().not()) | &selected;
        let short_acted = &pre_acted[seat] | &selected;
        acted[seat] = Boolean::ternary(full_raise, &full_acted, &short_acted);
        let selected_all_in = &selected & actor_all_in;
        active[seat] = &pre_active[seat] & &selected_all_in.not();
        matched[seat] = &selected & &actor_all_in.clone().not();
    }
    (
        U16::from_bits_le(&acted),
        U16::from_bits_le(&active),
        U16::from_bits_le(&matched),
    )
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
const PI_ACTOR_SEAT: usize = 13;
const PI_ACTOR: usize = 14;
const PI_TARGET: usize = 15;
const PI_DEBIT: usize = 16;
const PI_NEXT: usize = 17;
const PI_PRE_OVERLAY: usize = 18;
const PI_POST_OVERLAY: usize = 19;
const PI_TIMEOUT: usize = 20;
const PI_TRANSITION: usize = 21;
const PI_NULLIFIER: usize = 22;

fn emit_constraints(public: &[CircuitField], witness: &RaiseContinueWitness) {
    assert_eq(
        public[PI_PROTOCOL].clone(),
        constant(u64::from(PROTOCOL_VERSION)),
    );
    assert_eq(
        public[PI_CIRCUIT].clone(),
        domain(RAISE_CONTINUE_CIRCUIT_ID_DOMAIN),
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
        PI_ACTOR,
        PI_TARGET,
        PI_DEBIT,
        PI_PRE_OVERLAY,
        PI_POST_OVERLAY,
        PI_TRANSITION,
        PI_NULLIFIER,
    ] {
        assert_true(&public[index].is_not_equal(&CircuitField::zero()));
    }
    let pre = inject_global(&witness.transition.pre_global);
    constrain_global(&pre);
    let actor = pre.current_turn.clone();
    let next = U8::<E>::from_field(public[PI_NEXT].clone());
    let pre_seat = inject_seat(&witness.transition.actor_pre);
    assert_true(&pre_seat.occupied);
    assert_true(&pre_seat.folded.clone().not());
    assert_true(&pre_seat.all_in.clone().not());
    assert_eq(pre_seat.status.to_field(), constant(2));
    assert_eq(
        pre_seat.address_commitment.clone(),
        public[PI_ACTOR].clone(),
    );
    assert_true(&select_mask_bit(&pre.active_mask, &actor));
    assert_true(&select_mask_bit(&pre.acted_mask, &actor).not());

    let target = U64::<E>::from_field(public[PI_TARGET].clone());
    let debit = U64::<E>::from_field(public[PI_DEBIT].clone());
    assert_true(&target.is_greater_than(&pre.current_bet));
    assert_true(&target.is_greater_than(&pre_seat.bet));
    assert_eq(debit.to_field(), (&target - &pre_seat.bet).to_field());
    assert_true(&debit.is_less_than_or_equal(&pre_seat.stack));
    let raise_delta = &target - &pre.current_bet;
    let full_raise = raise_delta.is_greater_than_or_equal(&pre.min_raise);
    let post_stack = &pre_seat.stack - &debit;
    let all_in = post_stack.is_equal(&U64::zero());
    assert_true(&(&full_raise | &all_in));
    let post_seat = CircuitSeat {
        address_commitment: pre_seat.address_commitment.clone(),
        key_commitment: pre_seat.key_commitment.clone(),
        stack: post_stack,
        bet: target.clone(),
        total_bet: &pre_seat.total_bet + &debit,
        pending_addon: pre_seat.pending_addon.clone(),
        status: U8::ternary(&all_in, &u8_constant(4), &u8_constant(2)),
        folded: pre_seat.folded.clone(),
        all_in: all_in.clone(),
        occupied: pre_seat.occupied.clone(),
    };
    let (acted_mask, active_mask, matched_mask) = update_masks(&pre, &actor, &all_in, &full_raise);
    let post = CircuitBettingGlobal {
        table_id: pre.table_id.clone(),
        rules_root: pre.rules_root.clone(),
        hand_id: pre.hand_id.clone(),
        call_seq: &pre.call_seq + U32::constant(snarkvm_console::types::U32::new(1)),
        street: pre.street.clone(),
        current_turn: next.clone(),
        seat_capacity: pre.seat_capacity.clone(),
        button: pre.button.clone(),
        acted_mask,
        occupied_mask: pre.occupied_mask.clone(),
        live_mask: pre.live_mask.clone(),
        active_mask,
        matched_mask,
        dealt_mask: pre.dealt_mask.clone(),
        deck_contributor_mask: pre.deck_contributor_mask.clone(),
        current_bet: target,
        min_raise: U64::ternary(&full_raise, &raise_delta, &pre.min_raise),
        pot: pre.pot.clone(),
        chip_pool: pre.chip_pool.clone(),
        reveal_phase: pre.reveal_phase.clone(),
        community_cards_count: pre.community_cards_count.clone(),
        cards_dealt: pre.cards_dealt.clone(),
        runout_count: pre.runout_count.clone(),
        shared_prefix_len: pre.shared_prefix_len.clone(),
        second_board_cards_count: pre.second_board_cards_count.clone(),
        other_global_root: pre.other_global_root.clone(),
    };
    constrain_next_turn(&post, &actor, &next);
    assert_eq(pre.table_id.clone(), public[PI_TABLE].clone());
    assert_eq(pre.hand_id.to_field(), public[PI_HAND].clone());
    assert_eq(pre.call_seq.to_field(), public[PI_PRE_SEQ].clone());
    assert_eq(post.call_seq.to_field(), public[PI_POST_SEQ].clone());
    assert_eq(actor.to_field(), public[PI_ACTOR_SEAT].clone());

    let pre_bets = inject_and_bind_bets(
        &witness.transition.seat_bets,
        &pre.seat_capacity,
        &actor,
        &pre_seat.bet,
    );
    let post_bets = replace_actor_bet(&pre_bets, &actor, &post_seat.bet);
    assert_eq(
        compose_state_root(
            hash_global(&pre),
            compute_seat_root(
                &hash_seat(&actor, &pre_seat),
                &witness.transition.actor_path,
                &actor,
            ),
            hash_bet_vector(&pre.seat_capacity, &pre_bets),
        ),
        public[PI_PRE_STATE].clone(),
    );
    assert_eq(
        compose_state_root(
            hash_global(&post),
            compute_seat_root(
                &hash_seat(&actor, &post_seat),
                &witness.transition.actor_path,
                &actor,
            ),
            hash_bet_vector(&post.seat_capacity, &post_bets),
        ),
        public[PI_POST_STATE].clone(),
    );

    let rules = inject_rules(&witness.transition.rules);
    constrain_rules(&rules);
    assert_eq(hash_rules(&rules), public[PI_RULES].clone());
    assert_eq(rules.table_id.clone(), pre.table_id.clone());
    assert_eq(rules.max_players.to_field(), pre.seat_capacity.to_field());
    assert_eq(
        rules.betting_timeout_blocks.to_field(),
        public[PI_TIMEOUT].clone(),
    );
    let pre_lifecycle = inject_lifecycle(&witness.transition.pre_lifecycle);
    let post_lifecycle = CircuitLifecycle {
        table_id: pre_lifecycle.table_id.clone(),
        hand_id: pre_lifecycle.hand_id.clone(),
        call_seq: post.call_seq.clone(),
        street: pre_lifecycle.street.clone(),
        current_turn: next.clone(),
        deadline_subject: next.clone(),
        timeout_blocks: rules.betting_timeout_blocks.clone(),
        time_bank_root: pre_lifecycle.time_bank_root.clone(),
    };
    assert_eq(
        hash_lifecycle(&pre_lifecycle),
        public[PI_PRE_LIFECYCLE].clone(),
    );
    assert_eq(
        hash_lifecycle(&post_lifecycle),
        public[PI_POST_LIFECYCLE].clone(),
    );
    for (economic, lifecycle) in [(&pre, &pre_lifecycle), (&post, &post_lifecycle)] {
        assert_eq(economic.table_id.clone(), lifecycle.table_id.clone());
        assert_eq(economic.hand_id.to_field(), lifecycle.hand_id.to_field());
        assert_eq(economic.call_seq.to_field(), lifecycle.call_seq.to_field());
        assert_eq(economic.street.to_field(), lifecycle.street.to_field());
        assert_eq(
            economic.current_turn.to_field(),
            lifecycle.current_turn.to_field(),
        );
        assert_eq(
            lifecycle.current_turn.to_field(),
            lifecycle.deadline_subject.to_field(),
        );
    }
    assert_eq(
        pre_lifecycle.timeout_blocks.to_field(),
        rules.betting_timeout_blocks.to_field(),
    );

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
        public[PI_PRE_OVERLAY].clone(),
        public[PI_POST_OVERLAY].clone(),
    );
    assert_eq(
        hash_async_transition_circuit(&transition),
        public[PI_TRANSITION].clone(),
    );
    let mut fields = vec![domain(RAISE_CONTINUE_NULLIFIER_DOMAIN)];
    fields.extend(public[PI_CIRCUIT..PI_NULLIFIER].iter().cloned());
    assert_eq(E::hash_psd8(&fields), public[PI_NULLIFIER].clone());
}

pub fn evaluate_raise_continue_assignment(
    inputs: &RaiseContinuePublicInputs,
    witness: &RaiseContinueWitness,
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
    use crate::incremental_state::{BettingRules, StatePath};

    fn fixture(short_all_in: bool) -> (RaiseContinuePublicInputs, RaiseContinueWitness) {
        let table = NativeField::from_u64(300);
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(301),
        };
        let global = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 9,
            call_seq: 12,
            street: 2,
            current_turn: 0,
            seat_capacity: 3,
            button: 2,
            acted_mask: 0b010,
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask: 0b111,
            matched_mask: 0b010,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 100,
            min_raise: 50,
            pot: 300,
            chip_pool: 1_000,
            reveal_phase: 0,
            community_cards_count: 0,
            cards_dealt: 6,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(302),
        };
        let seat = SeatOpening {
            address_commitment: NativeField::from_u64(303),
            key_commitment: NativeField::from_u64(304),
            stack: if short_all_in { 30 } else { 500 },
            bet: 100,
            total_bet: 150,
            pending_addon: 0,
            status: 2,
            folded: false,
            all_in: false,
            occupied: true,
        };
        let inner = IncrementalContinueWitness {
            pre_global: global,
            actor_pre: seat,
            actor_path: StatePath {
                leaf_index: 0,
                siblings: [
                    NativeField::from_u64(401),
                    NativeField::from_u64(402),
                    NativeField::from_u64(403),
                    NativeField::from_u64(404),
                ],
            },
            seat_bets: [100, 100, 100, 0, 0, 0, 0, 0, 0],
            pre_lifecycle: BettingLifecycle {
                table_id: table,
                hand_id: 9,
                call_seq: 12,
                street: 2,
                current_turn: 0,
                deadline_subject: 0,
                timeout_blocks: 10,
                time_bank_root: NativeField::from_u64(305),
            },
            rules,
        };
        let target = if short_all_in { 130 } else { 200 };
        let (_, post, actor_post, lifecycle) = apply_raise_continue_native(&inner, target).unwrap();
        let (pre_state, post_state, pre_lifecycle, post_lifecycle) =
            roots(&inner, &post, &actor_post, &lifecycle).unwrap();
        let manifest = NativeField::from_u64(306);
        let witness = RaiseContinueWitness {
            transition: inner,
            async_transition: AsyncTransition {
                table_id: table,
                hand_id: 9,
                pre_call_seq: 12,
                post_call_seq: 13,
                pre_state_root: pre_state,
                post_state_root: post_state,
                pre_lifecycle_root: pre_lifecycle,
                post_lifecycle_root: post_lifecycle,
                pre_overlay_root: NativeField::from_u64(307),
                post_overlay_root: NativeField::from_u64(307),
                timeout_blocks: 10,
                circuit_id: raise_continue_circuit_id(),
                manifest_digest: manifest,
            },
            target_total_bet: target,
        };
        let public =
            derive_raise_continue_public_inputs(&witness, manifest, NativeField::from_u64(308))
                .unwrap();
        (public, witness)
    }

    #[test]
    fn full_raise_reopens_action_and_updates_minimum() {
        let (public, witness) = fixture(false);
        assert_eq!(public.target_total_bet, 200);
        assert_eq!(public.stack_debit, 100);
        let (_, post, _, _) =
            apply_raise_continue_native(&witness.transition, witness.target_total_bet).unwrap();
        assert_eq!(post.min_raise, 100);
        assert_eq!(post.acted_mask, 0b001);
        validate_raise_continue_native(&public, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_raise_continue_assignment(&public, &witness).0);
    }

    #[test]
    fn short_all_in_does_not_reopen_raise_rights() {
        let (public, witness) = fixture(true);
        let (_, post, _, _) =
            apply_raise_continue_native(&witness.transition, witness.target_total_bet).unwrap();
        assert_eq!(post.min_raise, 50);
        assert_eq!(post.acted_mask, 0b011);
        assert_eq!(post.matched_mask, 0);
        validate_raise_continue_native(&public, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_raise_continue_assignment(&public, &witness).0);
    }

    #[test]
    fn amount_and_action_right_are_not_malleable() {
        let (mut public, witness) = fixture(false);
        public.stack_debit += 1;
        assert!(validate_raise_continue_native(&public, &witness).is_err());
        let (public, mut witness) = fixture(false);
        witness.transition.pre_global.acted_mask |= 1;
        assert!(validate_raise_continue_native(&public, &witness).is_err());
    }
}
