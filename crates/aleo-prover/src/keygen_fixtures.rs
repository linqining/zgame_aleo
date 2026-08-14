use aleo_coordinator::{
    ActorAuthorization, AuthenticatedRelationDeployment, ProvingPayload, RelationBinding,
    RelationKind,
};
use aleo_game::{BettingAction, BettingTableState, PreparedBettingAction, RevealTableState};
use aleo_service::{
    betting_action_statement, build_betting_action_admission, build_next_hand_admission,
    build_reveal_complete_admission, build_showdown_ready_admission,
    build_showdown_terminal_admission,
};
use aleo_varuna::{
    BettingGlobal, BettingLifecycle, BettingRules, FeeConfig, MAX_SEATS, NativeField,
    RevealLifecycle, RoundOverlayState, SeatOpening,
    incremental_state::{
        compose_state_root_native, compute_full_seat_root_native, hash_bet_vector_native,
        hash_reveal_global_native, hash_rules_native,
    },
};
use snarkvm_console::prelude::ToBytes;

use crate::{ProverError, Result};

/// Build one deterministic, native, satisfied payload per online worker
/// relation. These are deployment fixtures only: their public values select a
/// valid assignment, while the fixed circuit shape determines PK/VK setup.
pub fn canonical_keygen_payloads() -> Result<Vec<ProvingPayload>> {
    let mut payloads = Vec::with_capacity(aleo_deployment::PRODUCT_RELATIONS.len());
    let mut job = 1u64;

    for action in [
        BettingAction::Check,
        BettingAction::Call,
        BettingAction::Raise {
            target_total_bet: 15,
        },
        BettingAction::Bet { amount: 10 },
        BettingAction::Fold,
    ] {
        let relation = action.relation();
        let manifest = manifest_field(relation);
        let state = continue_fixture(action)?;
        let prepared = state
            .prepare_action(action, manifest)
            .map_err(|error| ProverError::Invalid(error.to_string()))?;
        let deployment = fixture_deployment(relation, manifest)?;
        let authorization = actor_authorization(&prepared)?;
        payloads.push(
            build_betting_action_admission(
                &prepared,
                &deployment,
                authorization,
                digest_field(90_000 + job)?,
                job,
            )
            .map_err(|error| ProverError::Invalid(error.to_string()))?
            .payload,
        );
        job += 1;
    }

    let check_round_manifest = manifest_field(RelationKind::CheckRoundAdvance);
    let PreparedBettingAction::CheckRoundAdvance(check_round) = checked_round_fixture()?
        .prepare_action(BettingAction::Check, check_round_manifest)
        .map_err(|error| ProverError::Invalid(error.to_string()))?
    else {
        return Err(ProverError::Invalid(
            "canonical check fixture did not close the round".into(),
        ));
    };
    let check_round_action = PreparedBettingAction::CheckRoundAdvance(check_round.clone());
    payloads.push(
        build_betting_action_admission(
            &check_round_action,
            &fixture_deployment(RelationKind::CheckRoundAdvance, check_round_manifest)?,
            actor_authorization(&check_round_action)?,
            digest_field(90_000 + job)?,
            job,
        )
        .map_err(|error| ProverError::Invalid(error.to_string()))?
        .payload,
    );
    job += 1;

    let call_round_manifest = manifest_field(RelationKind::CallRoundAdvance);
    let PreparedBettingAction::CallRoundAdvance(call_round) = call_round_fixture()?
        .prepare_action(BettingAction::Call, call_round_manifest)
        .map_err(|error| ProverError::Invalid(error.to_string()))?
    else {
        return Err(ProverError::Invalid(
            "canonical call fixture did not close the round".into(),
        ));
    };
    let call_round_action = PreparedBettingAction::CallRoundAdvance(call_round.clone());
    payloads.push(
        build_betting_action_admission(
            &call_round_action,
            &fixture_deployment(RelationKind::CallRoundAdvance, call_round_manifest)?,
            actor_authorization(&call_round_action)?,
            digest_field(90_000 + job)?,
            job,
        )
        .map_err(|error| ProverError::Invalid(error.to_string()))?
        .payload,
    );
    job += 1;

    let reveal_manifest = manifest_field(RelationKind::RevealComplete);
    let reveal = call_round
        .post_state
        .prepare_reveal_complete(identity_deck(), reveal_manifest)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    payloads.push(
        build_reveal_complete_admission(
            &reveal,
            &fixture_deployment(RelationKind::RevealComplete, reveal_manifest)?,
            digest_field(90_000 + job)?,
            job,
        )
        .map_err(|error| ProverError::Invalid(error.to_string()))?
        .payload,
    );
    job += 1;

    let fold_manifest = manifest_field(RelationKind::FoldUncontestedTerminal);
    let mut fold_state = base_betting_fixture()?;
    fold_state.global.live_mask = 0b011;
    fold_state.global.active_mask = 0b011;
    fold_state.global.matched_mask = 0b011;
    fold_state.global.pot = 0;
    fold_state.seats[2].folded = true;
    let fold = fold_state
        .prepare_action(BettingAction::Fold, fold_manifest)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    payloads.push(
        build_betting_action_admission(
            &fold,
            &fixture_deployment(RelationKind::FoldUncontestedTerminal, fold_manifest)?,
            actor_authorization(&fold)?,
            digest_field(90_000 + job)?,
            job,
        )
        .map_err(|error| ProverError::Invalid(error.to_string()))?
        .payload,
    );
    job += 1;

    let mut single_terminal = None;
    for rit in [false, true] {
        let ready_relation = if rit {
            RelationKind::ShowdownReadyRit
        } else {
            RelationKind::ShowdownReady
        };
        let ready_manifest = manifest_field(ready_relation);
        let ready = river_fixture(rit)?
            .prepare_showdown_ready(identity_deck(), ready_manifest)
            .map_err(|error| ProverError::Invalid(error.to_string()))?;
        payloads.push(
            build_showdown_ready_admission(
                &ready,
                &fixture_deployment(ready_relation, ready_manifest)?,
                digest_field(90_000 + job)?,
                job,
            )
            .map_err(|error| ProverError::Invalid(error.to_string()))?
            .payload,
        );
        job += 1;

        let terminal_relation = if rit {
            RelationKind::ShowdownTerminalRit
        } else {
            RelationKind::ShowdownTerminal
        };
        let terminal_manifest = manifest_field(terminal_relation);
        let terminal = ready
            .post_state
            .prepare_showdown_terminal(terminal_manifest)
            .map_err(|error| ProverError::Invalid(error.to_string()))?;
        payloads.push(
            build_showdown_terminal_admission(
                &terminal,
                &fixture_deployment(terminal_relation, terminal_manifest)?,
                digest_field(90_000 + job)?,
                job,
            )
            .map_err(|error| ProverError::Invalid(error.to_string()))?
            .payload,
        );
        job += 1;
        if !rit {
            single_terminal = Some(terminal);
        }
    }

    let terminal = single_terminal.ok_or_else(|| {
        ProverError::Invalid("canonical single-runout terminal fixture is missing".into())
    })?;
    let next_manifest = manifest_field(RelationKind::NextHand);
    let next = terminal
        .post_state
        .prepare_next_hand(NativeField::from_u64(77_777), reverse_deck(), next_manifest)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    payloads.push(
        build_next_hand_admission(
            &next,
            &fixture_deployment(RelationKind::NextHand, next_manifest)?,
            digest_field(90_000 + job)?,
            job,
        )
        .map_err(|error| ProverError::Invalid(error.to_string()))?
        .payload,
    );

    payloads.sort_by_key(|payload| payload.relation);
    let mut expected = aleo_deployment::PRODUCT_RELATIONS.to_vec();
    expected.sort();
    if payloads
        .iter()
        .map(|payload| payload.relation)
        .collect::<Vec<_>>()
        != expected
    {
        return Err(ProverError::Invalid(
            "canonical key-generation relation set is incomplete".into(),
        ));
    }
    Ok(payloads)
}

fn actor_authorization(prepared: &PreparedBettingAction) -> Result<ActorAuthorization> {
    let relation = match prepared {
        PreparedBettingAction::Continue(value) => value.relation,
        PreparedBettingAction::CheckRoundAdvance(value) => value.relation,
        PreparedBettingAction::CallRoundAdvance(value) => value.relation,
        PreparedBettingAction::FoldUncontestedTerminal(value) => value.relation,
    };
    let statement = betting_action_statement(prepared)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    let index = relation.actor_statement_index().ok_or_else(|| {
        ProverError::Invalid(format!("{relation:?} has no actor statement index"))
    })?;
    Ok(ActorAuthorization {
        address: "aleo1keygenfixture".into(),
        address_field: statement.fields[usize::from(index)],
        signature: "sign1keygenfixturesignature".into(),
    })
}

fn fixture_deployment(
    relation: RelationKind,
    manifest: NativeField,
) -> Result<AuthenticatedRelationDeployment> {
    let spec = aleo_deployment::relation_specs()
        .iter()
        .find(|spec| spec.relation == relation)
        .ok_or(ProverError::Unsupported(relation))?;
    let manifest_digest = field_digest(manifest)?;
    Ok(AuthenticatedRelationDeployment {
        relation,
        parent: RelationBinding {
            circuit_id: field_digest((spec.circuit_id)())?,
            manifest_digest,
            public_input_count: spec.public_input_count,
        },
        overlay: spec.overlay.map(|overlay| RelationBinding {
            circuit_id: field_digest((overlay.circuit_id)()).expect("canonical circuit field"),
            manifest_digest,
            public_input_count: overlay.public_input_count,
        }),
        leo_program: spec.leo_program.into(),
        leo_function: spec.leo_function.into(),
        effect_kind: spec.effect_kind,
        authority_policy: spec.authority_policy,
        finality_policy: spec.finality_policy,
        actor_statement_index: spec.actor_statement_index,
        execution_argument_kinds: relation.execution_argument_kinds().to_vec(),
        artifact_digest: digest_field(88_888)?,
    })
}

fn manifest_field(relation: RelationKind) -> NativeField {
    NativeField::from_u64(50_000 + relation as u64)
}

fn digest_field(value: u64) -> Result<[u8; 32]> {
    field_digest(NativeField::from_u64(value))
}

fn field_digest(field: NativeField) -> Result<[u8; 32]> {
    field
        .to_bytes_le()
        .map_err(|error| ProverError::Invalid(format!("encode fixture field: {error}")))?
        .try_into()
        .map_err(|_| ProverError::Invalid("fixture field encoding is not 32 bytes".into()))
}

fn identity_deck() -> [u8; 52] {
    std::array::from_fn(|index| index as u8)
}

fn reverse_deck() -> [u8; 52] {
    std::array::from_fn(|index| (51 - index) as u8)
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

fn base_betting_fixture() -> Result<BettingTableState> {
    let table = NativeField::from_u64(40_000);
    let deck = identity_deck();
    let lineage = NativeField::from_u64(40_009);
    let opening = aleo_varuna::deck_opening_root_native(table, 7, 0b111, lineage, &deck)
        .map_err(ProverError::Invalid)?;
    let rules = BettingRules {
        table_id: table,
        max_players: 3,
        small_blind: 5,
        big_blind: 10,
        betting_timeout_blocks: 10,
        reveal_timeout_blocks: 20,
        rit_mode: 0,
        other_rules_root: NativeField::from_u64(40_001),
    };
    let mut seats = [empty_seat(); MAX_SEATS];
    for (index, seat) in seats.iter_mut().take(3).enumerate() {
        *seat = SeatOpening {
            address_commitment: NativeField::from_u64(40_100 + index as u64),
            key_commitment: NativeField::from_u64(40_200 + index as u64),
            stack: 95,
            bet: 5,
            total_bet: 5,
            pending_addon: 0,
            status: 2,
            folded: false,
            all_in: false,
            occupied: true,
        };
    }
    let global = BettingGlobal {
        table_id: table,
        rules_root: hash_rules_native(&rules).map_err(ProverError::Invalid)?,
        hand_id: 7,
        call_seq: 4,
        street: 2,
        current_turn: 0,
        seat_capacity: 3,
        button: 2,
        acted_mask: 0,
        occupied_mask: 0b111,
        live_mask: 0b111,
        active_mask: 0b111,
        matched_mask: 0b111,
        dealt_mask: 0b111,
        deck_contributor_mask: 0b111,
        current_bet: 5,
        min_raise: 5,
        pot: 15,
        chip_pool: 300,
        reveal_phase: 0,
        community_cards_count: 0,
        cards_dealt: 6,
        runout_count: 1,
        shared_prefix_len: 0,
        second_board_cards_count: 0,
        other_global_root: NativeField::from_u64(40_002),
    };
    let mut state = BettingTableState {
        rules,
        global,
        seats,
        bets: [5, 5, 5, 0, 0, 0, 0, 0, 0],
        lifecycle: BettingLifecycle {
            table_id: table,
            hand_id: 7,
            call_seq: 4,
            street: 2,
            current_turn: 0,
            deadline_subject: 0,
            timeout_blocks: 10,
            time_bank_root: NativeField::from_u64(40_003),
        },
        fee_config: FeeConfig {
            rake_bps: 0,
            rake_cap: 100,
            operator_share_bps: 0,
            operator_recipient: NativeField::from_u64(40_004),
            protocol_recipient: NativeField::from_u64(40_005),
        },
        overlay: RoundOverlayState {
            opening_root: opening,
            economic_state_root: NativeField::from_u64(40_008),
            table_id: table,
            hand_id: 7,
            action_index: 1,
            phase: 1,
            participant_mask: 0b111,
            shuffle_mask: 0b111,
            deck_lineage_root: lineage,
            reveal_schedule_root: aleo_varuna::round_deal_schedule_root_native(
                table, 7, 0b111, opening, lineage,
            )
            .map_err(ProverError::Invalid)?,
        },
        transition_commitment: NativeField::from_u64(40_007),
    };
    state.overlay.economic_state_root = state
        .state_root()
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    state
        .validate()
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    Ok(state)
}

fn continue_fixture(action: BettingAction) -> Result<BettingTableState> {
    let mut state = base_betting_fixture()?;
    match action {
        BettingAction::Check | BettingAction::Fold => {}
        BettingAction::Call | BettingAction::Raise { .. } => {
            state.seats[0].stack = 100;
            state.seats[0].bet = 0;
            state.seats[0].total_bet = 0;
            state.bets[0] = 0;
            state.global.pot = 10;
            state.global.matched_mask = 0b110;
        }
        BettingAction::Bet { .. } => {
            for index in 0..3 {
                state.seats[index].stack = 100;
                state.seats[index].bet = 0;
                state.seats[index].total_bet = 0;
                state.bets[index] = 0;
            }
            state.global.current_bet = 0;
            state.global.pot = 0;
            state.global.matched_mask = 0b111;
            state.global.street = 3;
            state.global.community_cards_count = 3;
            state.global.cards_dealt = 9;
            state.lifecycle.street = 3;
        }
    }
    state
        .validate()
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    Ok(state)
}

fn checked_round_fixture() -> Result<BettingTableState> {
    let mut state = base_betting_fixture()?;
    for index in 0..3 {
        state.seats[index].stack = 100;
        state.seats[index].bet = 20;
        state.seats[index].total_bet = 20;
        state.bets[index] = 20;
    }
    state.global.current_turn = 0;
    state.global.acted_mask = 0b110;
    state.global.matched_mask = 0b111;
    state.global.current_bet = 20;
    state.global.min_raise = 20;
    state.global.pot = 100;
    state.global.chip_pool = 1_000;
    state.lifecycle.current_turn = 0;
    state.lifecycle.deadline_subject = 0;
    state.overlay.economic_state_root = state
        .state_root()
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    state
        .validate()
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    Ok(state)
}

fn call_round_fixture() -> Result<BettingTableState> {
    let mut state = base_betting_fixture()?;
    for index in 0..2 {
        state.seats[index].stack = 90;
        state.seats[index].bet = 10;
        state.seats[index].total_bet = 10;
        state.bets[index] = 10;
    }
    state.global.current_turn = 2;
    state.global.acted_mask = 0b011;
    state.global.matched_mask = 0b011;
    state.global.current_bet = 10;
    state.global.min_raise = 10;
    state.global.pot = 0;
    state.global.button = 1;
    state.seats[2].stack = 95;
    state.seats[2].bet = 5;
    state.seats[2].total_bet = 5;
    state.bets[2] = 5;
    state.lifecycle.current_turn = 2;
    state.lifecycle.deadline_subject = 2;
    state.overlay.economic_state_root = state
        .state_root()
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    state
        .validate()
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    Ok(state)
}

fn river_fixture(rit: bool) -> Result<RevealTableState> {
    let table = NativeField::from_u64(if rit { 42_000 } else { 41_000 });
    let deck = identity_deck();
    let lineage = NativeField::from_u64(if rit { 42_009 } else { 41_009 });
    let opening = aleo_varuna::deck_opening_root_native(table, 12, 0b111, lineage, &deck)
        .map_err(ProverError::Invalid)?;
    let rules = BettingRules {
        table_id: table,
        max_players: 3,
        small_blind: 5,
        big_blind: 10,
        betting_timeout_blocks: 10,
        reveal_timeout_blocks: 20,
        rit_mode: u8::from(rit),
        other_rules_root: NativeField::from_u64(if rit { 42_001 } else { 41_001 }),
    };
    let mut seats = [empty_seat(); MAX_SEATS];
    for (index, seat) in seats.iter_mut().take(3).enumerate() {
        *seat = SeatOpening {
            address_commitment: NativeField::from_u64(43_000 + index as u64),
            key_commitment: NativeField::from_u64(43_100 + index as u64),
            stack: 95,
            bet: 0,
            total_bet: 5,
            pending_addon: 0,
            status: 2,
            folded: false,
            all_in: false,
            occupied: true,
        };
    }
    let global = BettingGlobal {
        table_id: table,
        rules_root: hash_rules_native(&rules).map_err(ProverError::Invalid)?,
        hand_id: 12,
        call_seq: 30,
        street: 5,
        current_turn: u8::MAX,
        seat_capacity: 3,
        button: 2,
        acted_mask: 0b111,
        occupied_mask: 0b111,
        live_mask: 0b111,
        active_mask: 0b111,
        matched_mask: 0,
        dealt_mask: 0b111,
        deck_contributor_mask: 0b111,
        current_bet: 0,
        min_raise: 0,
        pot: 15,
        chip_pool: 300,
        reveal_phase: 5,
        community_cards_count: 5,
        cards_dealt: if rit { 13 } else { 11 },
        runout_count: if rit { 2 } else { 1 },
        shared_prefix_len: if rit { 3 } else { 0 },
        second_board_cards_count: if rit { 5 } else { 0 },
        other_global_root: NativeField::from_u64(if rit { 42_002 } else { 41_002 }),
    };
    let state_root = compose_state_root_native(
        hash_reveal_global_native(&global).map_err(ProverError::Invalid)?,
        compute_full_seat_root_native(&seats, 3).map_err(ProverError::Invalid)?,
        hash_bet_vector_native(3, &[0; MAX_SEATS]).map_err(ProverError::Invalid)?,
    )
    .map_err(ProverError::Invalid)?;
    let overlay = RoundOverlayState {
        opening_root: opening,
        economic_state_root: state_root,
        table_id: table,
        hand_id: 12,
        action_index: 10,
        phase: 2,
        participant_mask: 0b111,
        shuffle_mask: 0b111,
        deck_lineage_root: lineage,
        reveal_schedule_root: aleo_varuna::round_deal_schedule_root_native(
            table, 12, 0b111, opening, lineage,
        )
        .map_err(ProverError::Invalid)?,
    };
    let state = RevealTableState {
        rules,
        global,
        seats,
        lifecycle: RevealLifecycle {
            table_id: table,
            hand_id: 12,
            call_seq: 30,
            phase: 5,
            action_index: 10,
            timeout_blocks: 20,
            overlay_root: overlay.digest(3).map_err(ProverError::Invalid)?,
        },
        fee_config: FeeConfig {
            rake_bps: 0,
            rake_cap: 100,
            operator_share_bps: 0,
            operator_recipient: NativeField::from_u64(43_200),
            protocol_recipient: NativeField::from_u64(43_201),
        },
        overlay,
        transition_commitment: NativeField::from_u64(43_202),
    };
    state
        .validate()
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    Ok(state)
}
