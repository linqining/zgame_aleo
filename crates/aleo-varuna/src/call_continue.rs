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
pub const CALL_CONTINUE_PUBLIC_INPUT_COUNT: usize = 22;
pub const CALL_CONTINUE_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.call-continue.incremental.async.v1";
pub const CALL_CONTINUE_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.call-continue.incremental.async.v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallContinuePublicInputs {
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
    pub call_amount: u64,
    pub next_turn: u8,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl CallContinuePublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; CALL_CONTINUE_PUBLIC_INPUT_COUNT] {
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
            NativeField::from_u64(self.call_amount),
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
pub struct CallContinueWitness {
    pub transition: IncrementalContinueWitness,
    pub async_transition: AsyncTransition,
}

pub fn call_continue_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(CALL_CONTINUE_CIRCUIT_ID_DOMAIN)
}

fn nullifier(public: &CallContinuePublicInputs) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(
        CALL_CONTINUE_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..21].iter().copied());
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

pub fn apply_call_continue_native(
    witness: &IncrementalContinueWitness,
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
        || before.bet >= pre.current_bet
        || pre.active_mask & bit == 0
        || pre.matched_mask & bit != 0
    {
        return Err("call actor opening is not canonical".into());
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
        return Err("call rules or lifecycle opening is spliced".into());
    }
    let owed = pre.current_bet - before.bet;
    let amount = owed.min(before.stack);
    if amount == 0 {
        return Err("call amount must be positive".into());
    }
    let post_stack = before
        .stack
        .checked_sub(amount)
        .ok_or("call stack underflow")?;
    let post_bet = before.bet.checked_add(amount).ok_or("call bet overflow")?;
    let post_total_bet = before
        .total_bet
        .checked_add(amount)
        .ok_or("call total bet overflow")?;
    let all_in = post_stack == 0;
    let actor_post = SeatOpening {
        stack: post_stack,
        bet: post_bet,
        total_bet: post_total_bet,
        all_in,
        status: if all_in { 4 } else { 2 },
        ..before
    };
    let mut post = pre;
    post.call_seq = post
        .call_seq
        .checked_add(1)
        .ok_or("call sequence overflow")?;
    post.acted_mask |= bit;
    if all_in {
        post.active_mask &= !bit;
        post.matched_mask &= !bit;
    } else if post_bet == post.current_bet {
        post.matched_mask |= bit;
    } else {
        post.matched_mask &= !bit;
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
    Ok((amount, post, actor_post, lifecycle))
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

pub fn derive_call_continue_public_inputs(
    witness: &CallContinueWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<CallContinuePublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0) || fee_config_hash == NativeField::from_u64(0) {
        return Err("deployment identity is zero".into());
    }
    let (amount, post, actor_post, post_lifecycle) =
        apply_call_continue_native(&witness.transition)?;
    let (pre_state, post_state, pre_lifecycle, post_lifecycle_root) =
        roots(&witness.transition, &post, &actor_post, &post_lifecycle)?;
    let transition = &witness.async_transition;
    transition.validate()?;
    if transition.circuit_id != call_continue_circuit_id()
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
        return Err("proof-bound transition differs from call openings".into());
    }
    let mut public = CallContinuePublicInputs {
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
        call_amount: amount,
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

pub fn validate_call_continue_native(
    public: &CallContinuePublicInputs,
    witness: &CallContinueWitness,
) -> Result<(), String> {
    if public.protocol_version != PROTOCOL_VERSION
        || public.circuit_id != call_continue_circuit_id()
        || public.manifest_digest == NativeField::from_u64(0)
        || public.fee_config_hash == NativeField::from_u64(0)
        || public.nullifier == NativeField::from_u64(0)
    {
        return Err("call relation identity is not canonical".into());
    }
    let expected = derive_call_continue_public_inputs(
        witness,
        public.manifest_digest,
        public.fee_config_hash,
    )?;
    if &expected != public {
        return Err("call public statement differs from its openings".into());
    }
    Ok(())
}

fn update_masks(
    pre: &CircuitBettingGlobal,
    actor: &U8<E>,
    actor_all_in: &Boolean<E>,
) -> (U16<E>, U16<E>, U16<E>) {
    let mut acted = pre.acted_mask.to_bits_le();
    let mut active = pre.active_mask.to_bits_le();
    let mut matched = pre.matched_mask.to_bits_le();
    for seat in 0..MAX_SEATS {
        let selected = actor.is_equal(&u8_constant(seat as u8));
        acted[seat] |= &selected;
        let selected_all_in = &selected & actor_all_in;
        active[seat] &= selected_all_in.not();
        matched[seat] = Boolean::ternary(&selected, &actor_all_in.clone().not(), &matched[seat]);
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
const PI_AMOUNT: usize = 15;
const PI_NEXT: usize = 16;
const PI_PRE_OVERLAY: usize = 17;
const PI_POST_OVERLAY: usize = 18;
const PI_TIMEOUT: usize = 19;
const PI_TRANSITION: usize = 20;
const PI_NULLIFIER: usize = 21;

fn emit_constraints(public: &[CircuitField], witness: &CallContinueWitness) {
    assert_eq(
        public[PI_PROTOCOL].clone(),
        constant(u64::from(PROTOCOL_VERSION)),
    );
    assert_eq(
        public[PI_CIRCUIT].clone(),
        domain(CALL_CONTINUE_CIRCUIT_ID_DOMAIN),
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
        PI_AMOUNT,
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
    assert_true(&pre_seat.bet.is_less_than(&pre.current_bet));
    assert_eq(
        pre_seat.address_commitment.clone(),
        public[PI_ACTOR].clone(),
    );
    assert_true(&select_mask_bit(&pre.active_mask, &actor));
    assert_true(&select_mask_bit(&pre.matched_mask, &actor).not());

    let amount = U64::<E>::from_field(public[PI_AMOUNT].clone());
    assert_true(&amount.is_greater_than(&U64::zero()));
    let owed = &pre.current_bet - &pre_seat.bet;
    let expected = U64::ternary(&pre_seat.stack.is_less_than(&owed), &pre_seat.stack, &owed);
    assert_eq(amount.to_field(), expected.to_field());
    let post_stack = &pre_seat.stack - &amount;
    let post_bet = &pre_seat.bet + &amount;
    let post_total_bet = &pre_seat.total_bet + &amount;
    let all_in = post_stack.is_equal(&U64::zero());
    let post_seat = CircuitSeat {
        address_commitment: pre_seat.address_commitment.clone(),
        key_commitment: pre_seat.key_commitment.clone(),
        stack: post_stack,
        bet: post_bet,
        total_bet: post_total_bet,
        pending_addon: pre_seat.pending_addon.clone(),
        status: U8::ternary(&all_in, &u8_constant(4), &u8_constant(2)),
        folded: pre_seat.folded.clone(),
        all_in: all_in.clone(),
        occupied: pre_seat.occupied.clone(),
    };
    let (acted_mask, active_mask, matched_mask) = update_masks(&pre, &actor, &all_in);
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
        current_bet: pre.current_bet.clone(),
        min_raise: pre.min_raise.clone(),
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
    let mut fields = vec![domain(CALL_CONTINUE_NULLIFIER_DOMAIN)];
    fields.extend(public[PI_CIRCUIT..PI_NULLIFIER].iter().cloned());
    assert_eq(E::hash_psd8(&fields), public[PI_NULLIFIER].clone());
}

pub fn evaluate_call_continue_assignment(
    inputs: &CallContinuePublicInputs,
    witness: &CallContinueWitness,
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

    fn fixture(stack: u64) -> (CallContinuePublicInputs, CallContinueWitness) {
        let table = NativeField::from_u64(200);
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(201),
        };
        let global = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 8,
            call_seq: 9,
            street: 2,
            current_turn: 0,
            seat_capacity: 3,
            button: 2,
            acted_mask: 0,
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask: 0b111,
            matched_mask: 0b110,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 15,
            min_raise: 5,
            pot: 25,
            chip_pool: 300,
            reveal_phase: 0,
            community_cards_count: 0,
            cards_dealt: 6,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(202),
        };
        let seat = SeatOpening {
            address_commitment: NativeField::from_u64(203),
            key_commitment: NativeField::from_u64(204),
            stack,
            bet: 5,
            total_bet: 5,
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
                    NativeField::from_u64(211),
                    NativeField::from_u64(212),
                    NativeField::from_u64(213),
                    NativeField::from_u64(214),
                ],
            },
            seat_bets: [5, 15, 15, 0, 0, 0, 0, 0, 0],
            pre_lifecycle: BettingLifecycle {
                table_id: table,
                hand_id: 8,
                call_seq: 9,
                street: 2,
                current_turn: 0,
                deadline_subject: 0,
                timeout_blocks: 10,
                time_bank_root: NativeField::from_u64(205),
            },
            rules,
        };
        let (_, post, actor_post, lifecycle) = apply_call_continue_native(&inner).unwrap();
        let (pre_state, post_state, pre_lifecycle, post_lifecycle) =
            roots(&inner, &post, &actor_post, &lifecycle).unwrap();
        let manifest = NativeField::from_u64(206);
        let witness = CallContinueWitness {
            transition: inner,
            async_transition: AsyncTransition {
                table_id: table,
                hand_id: 8,
                pre_call_seq: 9,
                post_call_seq: 10,
                pre_state_root: pre_state,
                post_state_root: post_state,
                pre_lifecycle_root: pre_lifecycle,
                post_lifecycle_root: post_lifecycle,
                pre_overlay_root: NativeField::from_u64(207),
                post_overlay_root: NativeField::from_u64(207),
                timeout_blocks: 10,
                circuit_id: call_continue_circuit_id(),
                manifest_digest: manifest,
            },
        };
        let public =
            derive_call_continue_public_inputs(&witness, manifest, NativeField::from_u64(208))
                .unwrap();
        (public, witness)
    }

    #[test]
    fn call_continue_binds_stack_bet_total_and_next_turn() {
        let (public, witness) = fixture(100);
        assert_eq!(public.call_amount, 10);
        validate_call_continue_native(&public, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_call_continue_assignment(&public, &witness).0);
    }

    #[test]
    fn short_call_binds_all_in_mask_transition() {
        let (public, witness) = fixture(6);
        assert_eq!(public.call_amount, 6);
        validate_call_continue_native(&public, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_call_continue_assignment(&public, &witness).0);
    }

    #[test]
    fn call_amount_is_not_malleable() {
        let (mut public, witness) = fixture(100);
        public.call_amount += 1;
        assert!(validate_call_continue_native(&public, &witness).is_err());
    }

    #[test]
    fn previously_acted_player_can_call_a_short_all_in_but_not_become_unacted() {
        let (public, mut witness) = fixture(100);
        witness.transition.pre_global.acted_mask = 0b001;
        let (post, _, _) = {
            let (_, post, seat, lifecycle) =
                apply_call_continue_native(&witness.transition).unwrap();
            (post, seat, lifecycle)
        };
        assert_eq!(post.acted_mask & 1, 1);
        let (post, actor_post, post_lifecycle) = {
            let (_, post, seat, lifecycle) =
                apply_call_continue_native(&witness.transition).unwrap();
            (post, seat, lifecycle)
        };
        let (pre_state, post_state, pre_lifecycle, post_lifecycle_root) =
            roots(&witness.transition, &post, &actor_post, &post_lifecycle).unwrap();
        witness.async_transition.pre_state_root = pre_state;
        witness.async_transition.post_state_root = post_state;
        witness.async_transition.pre_lifecycle_root = pre_lifecycle;
        witness.async_transition.post_lifecycle_root = post_lifecycle_root;
        let rebound = derive_call_continue_public_inputs(
            &witness,
            public.manifest_digest,
            public.fee_config_hash,
        )
        .unwrap();
        validate_call_continue_native(&rebound, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_call_continue_assignment(&rebound, &witness).0);
    }
}
