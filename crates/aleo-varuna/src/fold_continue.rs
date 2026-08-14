use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::Field as ConsoleField,
};

use crate::{
    incremental_state::{
        BettingGlobal, BettingLifecycle, CircuitBettingGlobal, CircuitField, CircuitLifecycle, E,
        IncrementalContinueWitness, assert_eq, assert_true, compose_state_root,
        compose_state_root_native, compute_seat_root, compute_seat_root_native, constant,
        constrain_global, constrain_next_turn, constrain_rules, domain, expected_next_turn,
        hash_bet_vector, hash_bet_vector_native, hash_global, hash_global_native, hash_lifecycle,
        hash_lifecycle_native, hash_rules, hash_rules_native, hash_seat, hash_seat_native,
        inject_and_bind_bets, inject_global, inject_lifecycle, inject_rules, inject_seat,
        select_mask_bit, set_mask_bit, u8_constant,
    },
    transition::{
        AsyncTransition, NativeField, hash_async_transition_circuit, inject_async_transition,
    },
};

pub const PROTOCOL_VERSION: u8 = 1;
pub const FOLD_CONTINUE_PUBLIC_INPUT_COUNT: usize = 21;
pub const FOLD_CONTINUE_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.fold-continue.incremental.async.v1";
pub const FOLD_CONTINUE_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.fold-continue.incremental.async.v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldContinuePublicInputs {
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
    pub next_turn: u8,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl FoldContinuePublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; FOLD_CONTINUE_PUBLIC_INPUT_COUNT] {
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
pub struct FoldContinueWitness {
    pub transition: IncrementalContinueWitness,
    pub async_transition: AsyncTransition,
}

pub fn fold_continue_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(FOLD_CONTINUE_CIRCUIT_ID_DOMAIN)
}

fn nullifier(
    public: &FoldContinuePublicInputs,
    nullifier_domain: &str,
) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(nullifier_domain)];
    fields.extend(public.to_console_fields()[1..20].iter().copied());
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

pub fn apply_fold_continue_native(
    witness: &IncrementalContinueWitness,
) -> Result<
    (
        BettingGlobal,
        crate::incremental_state::SeatOpening,
        BettingLifecycle,
    ),
    String,
> {
    witness.pre_global.validate()?;
    witness.actor_pre.validate_active_actor()?;
    witness
        .pre_lifecycle
        .validate(witness.pre_global.seat_capacity)?;
    witness.rules.validate()?;
    let actor = witness.pre_global.current_turn;
    let bit = 1u16 << actor;
    if witness.actor_path.leaf_index != actor
        || witness.pre_global.active_mask & bit == 0
        || witness.pre_global.live_mask & bit == 0
        || witness.seat_bets[usize::from(actor)] != witness.actor_pre.bet
    {
        return Err("fold actor opening is not canonical".into());
    }
    let rules_root = hash_rules_native(&witness.rules)?;
    if rules_root != witness.pre_global.rules_root
        || witness.rules.table_id != witness.pre_global.table_id
        || witness.rules.max_players != witness.pre_global.seat_capacity
    {
        return Err("fold rules opening is spliced".into());
    }
    let actor_post = crate::incremental_state::SeatOpening {
        status: 3,
        folded: true,
        ..witness.actor_pre
    };
    let mut post = witness.pre_global;
    post.call_seq = post
        .call_seq
        .checked_add(1)
        .ok_or("call sequence overflow")?;
    post.acted_mask |= bit;
    post.live_mask &= !bit;
    post.active_mask &= !bit;
    post.matched_mask &= !bit;
    if post.live_mask.count_ones() < 2 {
        return Err("fold continue cannot encode uncontested terminal".into());
    }
    post.current_turn = expected_next_turn(&post, actor)?;
    post.validate()?;
    let post_lifecycle = BettingLifecycle {
        table_id: post.table_id,
        hand_id: post.hand_id,
        call_seq: post.call_seq,
        street: post.street,
        current_turn: post.current_turn,
        deadline_subject: post.current_turn,
        timeout_blocks: witness.rules.betting_timeout_blocks,
        time_bank_root: witness.pre_lifecycle.time_bank_root,
    };
    post_lifecycle.validate(post.seat_capacity)?;
    if witness.pre_lifecycle.table_id != witness.pre_global.table_id
        || witness.pre_lifecycle.hand_id != witness.pre_global.hand_id
        || witness.pre_lifecycle.call_seq != witness.pre_global.call_seq
        || witness.pre_lifecycle.street != witness.pre_global.street
        || witness.pre_lifecycle.current_turn != witness.pre_global.current_turn
        || witness.pre_lifecycle.timeout_blocks != witness.rules.betting_timeout_blocks
    {
        return Err("fold lifecycle opening is spliced".into());
    }
    Ok((post, actor_post, post_lifecycle))
}

pub(crate) fn roots(
    witness: &IncrementalContinueWitness,
    post: &BettingGlobal,
    actor_post: &crate::incremental_state::SeatOpening,
    post_lifecycle: &BettingLifecycle,
) -> Result<(NativeField, NativeField, NativeField, NativeField), String> {
    let actor = usize::from(witness.pre_global.current_turn);
    let pre_seats_root = compute_seat_root_native(
        hash_seat_native(actor, &witness.actor_pre)?,
        &witness.actor_path,
    )?;
    let post_seats_root =
        compute_seat_root_native(hash_seat_native(actor, actor_post)?, &witness.actor_path)?;
    let bets_root = hash_bet_vector_native(witness.pre_global.seat_capacity, &witness.seat_bets)?;
    Ok((
        compose_state_root_native(
            hash_global_native(&witness.pre_global)?,
            pre_seats_root,
            bets_root,
        )?,
        compose_state_root_native(hash_global_native(post)?, post_seats_root, bets_root)?,
        hash_lifecycle_native(&witness.pre_lifecycle, witness.pre_global.seat_capacity)?,
        hash_lifecycle_native(post_lifecycle, post.seat_capacity)?,
    ))
}

pub fn derive_fold_continue_public_inputs(
    witness: &FoldContinueWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<FoldContinuePublicInputs, String> {
    derive_fold_like_public_inputs(
        witness,
        manifest_digest,
        fee_config_hash,
        FOLD_CONTINUE_CIRCUIT_ID_DOMAIN,
        FOLD_CONTINUE_NULLIFIER_DOMAIN,
    )
}

pub(crate) fn derive_fold_like_public_inputs(
    witness: &FoldContinueWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
    circuit_id_domain: &str,
    nullifier_domain: &str,
) -> Result<FoldContinuePublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0) || fee_config_hash == NativeField::from_u64(0) {
        return Err("deployment identity is zero".into());
    }
    let (post, actor_post, post_lifecycle) = apply_fold_continue_native(&witness.transition)?;
    let (pre_state, post_state, pre_lifecycle, post_lifecycle_root) =
        roots(&witness.transition, &post, &actor_post, &post_lifecycle)?;
    let transition = &witness.async_transition;
    transition.validate()?;
    if transition.circuit_id != ConsoleField::new_domain_separator(circuit_id_domain)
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
        return Err("proof-bound transition differs from fold openings".into());
    }
    let mut public = FoldContinuePublicInputs {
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
        next_turn: post.current_turn,
        pre_overlay_root: transition.pre_overlay_root,
        post_overlay_root: transition.post_overlay_root,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    public.nullifier = nullifier(&public, nullifier_domain)?;
    Ok(public)
}

pub fn validate_fold_continue_native(
    public: &FoldContinuePublicInputs,
    witness: &FoldContinueWitness,
) -> Result<(), String> {
    validate_fold_like_native(
        public,
        witness,
        FOLD_CONTINUE_CIRCUIT_ID_DOMAIN,
        FOLD_CONTINUE_NULLIFIER_DOMAIN,
    )
}

pub(crate) fn validate_fold_like_native(
    public: &FoldContinuePublicInputs,
    witness: &FoldContinueWitness,
    circuit_id_domain: &str,
    nullifier_domain: &str,
) -> Result<(), String> {
    if public.protocol_version != PROTOCOL_VERSION
        || public.circuit_id != ConsoleField::new_domain_separator(circuit_id_domain)
        || public.manifest_digest == NativeField::from_u64(0)
        || public.fee_config_hash == NativeField::from_u64(0)
        || public.nullifier == NativeField::from_u64(0)
    {
        return Err("fold relation identity is not canonical".into());
    }
    let expected = derive_fold_like_public_inputs(
        witness,
        public.manifest_digest,
        public.fee_config_hash,
        circuit_id_domain,
        nullifier_domain,
    )?;
    if &expected != public {
        return Err("fold public statement differs from its openings".into());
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
const PI_ACTOR_SEAT: usize = 13;
const PI_ACTOR: usize = 14;
const PI_NEXT: usize = 15;
const PI_PRE_OVERLAY: usize = 16;
const PI_POST_OVERLAY: usize = 17;
const PI_TIMEOUT: usize = 18;
const PI_TRANSITION: usize = 19;
const PI_NULLIFIER: usize = 20;

fn clear_mask_bit(mask: &U16<E>, index: &U8<E>) -> U16<E> {
    let mut bits = mask.to_bits_le();
    for seat in 0..crate::incremental_state::MAX_SEATS {
        bits[seat] &= index.is_equal(&u8_constant(seat as u8)).not();
    }
    U16::from_bits_le(&bits)
}

fn at_least_two_bits(mask: &U16<E>) -> Boolean<E> {
    let bits = mask.to_bits_le();
    let mut pair = Boolean::constant(false);
    for left in 0..crate::incremental_state::MAX_SEATS {
        for right in (left + 1)..crate::incremental_state::MAX_SEATS {
            pair |= &bits[left] & &bits[right];
        }
    }
    pair
}

fn emit_constraints(
    public: &[CircuitField],
    witness: &FoldContinueWitness,
    circuit_id_domain: &str,
    nullifier_domain: &str,
) {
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
    let actor_active = select_mask_bit(&pre.active_mask, &actor);
    let actor_live = select_mask_bit(&pre.live_mask, &actor);
    assert_true(&actor_active);
    assert_true(&actor_live);

    let post = CircuitBettingGlobal {
        table_id: pre.table_id.clone(),
        rules_root: pre.rules_root.clone(),
        hand_id: pre.hand_id.clone(),
        call_seq: &pre.call_seq + U32::constant(snarkvm_console::types::U32::new(1)),
        street: pre.street.clone(),
        current_turn: next.clone(),
        seat_capacity: pre.seat_capacity.clone(),
        button: pre.button.clone(),
        acted_mask: set_mask_bit(&pre.acted_mask, &actor),
        occupied_mask: pre.occupied_mask.clone(),
        live_mask: clear_mask_bit(&pre.live_mask, &actor),
        active_mask: clear_mask_bit(&pre.active_mask, &actor),
        matched_mask: clear_mask_bit(&pre.matched_mask, &actor),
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
    assert_true(&at_least_two_bits(&post.live_mask));
    constrain_next_turn(&post, &actor, &next);
    assert_eq(pre.table_id.clone(), public[PI_TABLE].clone());
    assert_eq(pre.hand_id.to_field(), public[PI_HAND].clone());
    assert_eq(pre.call_seq.to_field(), public[PI_PRE_SEQ].clone());
    assert_eq(post.call_seq.to_field(), public[PI_POST_SEQ].clone());
    assert_eq(actor.to_field(), public[PI_ACTOR_SEAT].clone());

    let seat = inject_seat(&witness.transition.actor_pre);
    assert_true(&seat.occupied);
    assert_true(&seat.folded.clone().not());
    assert_true(&seat.all_in.clone().not());
    assert_eq(seat.status.to_field(), constant(u64::from(STATUS_ACTIVE)));
    assert_eq(seat.address_commitment.clone(), public[PI_ACTOR].clone());
    let post_seat = crate::incremental_state::CircuitSeat {
        address_commitment: seat.address_commitment.clone(),
        key_commitment: seat.key_commitment.clone(),
        stack: seat.stack.clone(),
        bet: seat.bet.clone(),
        total_bet: seat.total_bet.clone(),
        pending_addon: seat.pending_addon.clone(),
        status: u8_constant(3),
        folded: Boolean::constant(true),
        all_in: seat.all_in.clone(),
        occupied: seat.occupied.clone(),
    };
    let pre_seats_root = compute_seat_root(
        &hash_seat(&actor, &seat),
        &witness.transition.actor_path,
        &actor,
    );
    let post_seats_root = compute_seat_root(
        &hash_seat(&actor, &post_seat),
        &witness.transition.actor_path,
        &actor,
    );
    let bets = inject_and_bind_bets(
        &witness.transition.seat_bets,
        &pre.seat_capacity,
        &actor,
        &seat.bet,
    );
    let bets_root = hash_bet_vector(&pre.seat_capacity, &bets);
    assert_eq(
        compose_state_root(hash_global(&pre), pre_seats_root, bets_root.clone()),
        public[PI_PRE_STATE].clone(),
    );
    assert_eq(
        compose_state_root(hash_global(&post), post_seats_root, bets_root),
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
    assert_eq(
        pre_lifecycle.time_bank_root.clone(),
        post_lifecycle.time_bank_root.clone(),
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
    let mut fields = vec![domain(nullifier_domain)];
    fields.extend(public[PI_CIRCUIT..PI_NULLIFIER].iter().cloned());
    assert_eq(E::hash_psd8(&fields), public[PI_NULLIFIER].clone());
}

const STATUS_ACTIVE: u8 = 2;

pub fn evaluate_fold_continue_assignment(
    inputs: &FoldContinuePublicInputs,
    witness: &FoldContinueWitness,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    evaluate_fold_like_assignment(
        inputs,
        witness,
        FOLD_CONTINUE_CIRCUIT_ID_DOMAIN,
        FOLD_CONTINUE_NULLIFIER_DOMAIN,
    )
}

pub(crate) fn evaluate_fold_like_assignment(
    inputs: &FoldContinuePublicInputs,
    witness: &FoldContinueWitness,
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
mod tests {
    use super::*;
    use crate::incremental_state::{BettingRules, SeatOpening, StatePath, hash_rules_native};

    fn fixture() -> (FoldContinuePublicInputs, FoldContinueWitness) {
        let table = NativeField::from_u64(700);
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(701),
        };
        let global = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 11,
            call_seq: 30,
            street: 3,
            current_turn: 1,
            seat_capacity: 3,
            button: 0,
            acted_mask: 0b011,
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask: 0b111,
            matched_mask: 0b101,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 100,
            min_raise: 50,
            pot: 300,
            chip_pool: 1_000,
            reveal_phase: 0,
            community_cards_count: 3,
            cards_dealt: 9,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(702),
        };
        let seat = SeatOpening {
            address_commitment: NativeField::from_u64(703),
            key_commitment: NativeField::from_u64(704),
            stack: 500,
            bet: 50,
            total_bet: 150,
            pending_addon: 0,
            status: STATUS_ACTIVE,
            folded: false,
            all_in: false,
            occupied: true,
        };
        let witness_inner = IncrementalContinueWitness {
            pre_global: global,
            actor_pre: seat,
            actor_path: StatePath {
                leaf_index: 1,
                siblings: [
                    NativeField::from_u64(801),
                    NativeField::from_u64(802),
                    NativeField::from_u64(803),
                    NativeField::from_u64(804),
                ],
            },
            seat_bets: [100, 50, 100, 0, 0, 0, 0, 0, 0],
            pre_lifecycle: BettingLifecycle {
                table_id: table,
                hand_id: 11,
                call_seq: 30,
                street: 3,
                current_turn: 1,
                deadline_subject: 1,
                timeout_blocks: 10,
                time_bank_root: NativeField::from_u64(705),
            },
            rules,
        };
        let (post, actor_post, post_lifecycle) =
            apply_fold_continue_native(&witness_inner).unwrap();
        let (pre_state, post_state, pre_lifecycle, post_lifecycle_root) =
            roots(&witness_inner, &post, &actor_post, &post_lifecycle).unwrap();
        let manifest = NativeField::from_u64(706);
        let async_transition = AsyncTransition {
            table_id: table,
            hand_id: 11,
            pre_call_seq: 30,
            post_call_seq: 31,
            pre_state_root: pre_state,
            post_state_root: post_state,
            pre_lifecycle_root: pre_lifecycle,
            post_lifecycle_root,
            pre_overlay_root: NativeField::from_u64(707),
            post_overlay_root: NativeField::from_u64(707),
            timeout_blocks: 10,
            circuit_id: fold_continue_circuit_id(),
            manifest_digest: manifest,
        };
        let witness = FoldContinueWitness {
            transition: witness_inner,
            async_transition,
        };
        let public =
            derive_fold_continue_public_inputs(&witness, manifest, NativeField::from_u64(708))
                .unwrap();
        (public, witness)
    }

    #[test]
    fn fold_continue_native_and_r1cs_bind_complete_transition() {
        let (public, witness) = fixture();
        let (post, actor_post, _) = apply_fold_continue_native(&witness.transition).unwrap();
        assert!(actor_post.folded);
        assert_eq!(actor_post.status, 3);
        assert_eq!(post.live_mask, 0b101);
        assert_eq!(post.active_mask, 0b101);
        validate_fold_continue_native(&public, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_fold_continue_assignment(&public, &witness).0);
    }

    #[test]
    fn terminal_mask_and_timeout_are_not_malleable() {
        let (public, witness) = fixture();
        let mut changed = witness.clone();
        changed.transition.actor_pre.bet += 1;
        assert!(validate_fold_continue_native(&public, &changed).is_err());
        let mut changed = witness.clone();
        changed.transition.pre_global.live_mask = 0b011;
        changed.transition.pre_global.active_mask = 0b011;
        assert!(validate_fold_continue_native(&public, &changed).is_err());
        let mut changed = witness;
        changed.async_transition.timeout_blocks += 1;
        assert!(validate_fold_continue_native(&public, &changed).is_err());
    }
}
