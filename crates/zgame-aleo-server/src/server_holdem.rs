//! Lightweight server-side Texas Hold'em state machine.
//!
//! This module is deliberately independent from `aleo-game` and Varuna.  It
//! is used only by `GameplayMode::Server`; table creation and settlement still
//! cross the Aleo boundary, while every intermediate action stays in memory.

use aleo_varuna::evaluate_seven_cards;
use borsh::{BorshDeserialize, BorshSerialize};
use rand::{RngCore, rngs::OsRng};

pub const SEATS: usize = 3;
pub const DECK_SIZE: usize = 52;
pub const NO_CARD: u8 = u8::MAX;
pub const NO_SEAT: u8 = u8::MAX;
pub const SMALL_BLIND: u64 = 5;
pub const BIG_BLIND: u64 = 10;
pub const DEFAULT_BUY_IN: u64 = 100;

/// Validate the table buy-in using the same minimum-chip rule as the
/// reference texas_poker contract.  The server keeps the value in the local
/// state; only the table genesis and final settlement cross the Aleo boundary.
pub fn validate_buy_in(amount: u64) -> Result<(), String> {
    if amount < BIG_BLIND {
        return Err(format!(
            "buy-in must be at least the big blind ({BIG_BLIND})"
        ));
    }
    if amount > u64::MAX / SEATS as u64 {
        return Err("buy-in exceeds the table chip-pool limit".into());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ServerSeat {
    pub stack: u64,
    pub bet: u64,
    pub total_bet: u64,
    pub folded: bool,
    pub all_in: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerAction {
    Check,
    Call,
    Fold,
    Bet { amount: u64 },
    Raise { target_total_bet: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ServerHoldemState {
    pub hand_id: u32,
    pub call_seq: u32,
    /// 2 = preflop, 3 = flop, 4 = turn, 5 = river, 6 = table complete.
    pub street: u8,
    pub button: u8,
    pub current_turn: u8,
    pub current_bet: u64,
    pub min_raise: u64,
    pub pot: u64,
    pub acted_mask: u16,
    pub seats: [ServerSeat; SEATS],
    pub community: [u8; 5],
    pub hole_cards: [[u8; 2]; SEATS],
    pub deck: [u8; DECK_SIZE],
    pub deck_pos: u8,
    pub finished: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerTransition {
    pub state: ServerHoldemState,
    pub settlement: Option<ServerSettlement>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSettlement {
    pub hand_id: u32,
    pub winner_mask: u16,
    pub gross_pot: u64,
    pub payouts: [u64; SEATS],
}

impl ServerHoldemState {
    pub fn new(
        deck: [u8; DECK_SIZE],
        stacks: [u64; SEATS],
        hand_id: u32,
        button: u8,
    ) -> Result<Self, String> {
        if stacks.iter().filter(|stack| **stack > 0).count() < 2 {
            return Err("at least two players must have chips".into());
        }
        let mut state = Self {
            hand_id,
            call_seq: 0,
            street: 2,
            button: button % SEATS as u8,
            current_turn: NO_SEAT,
            current_bet: BIG_BLIND,
            min_raise: BIG_BLIND,
            pot: 0,
            acted_mask: 0,
            seats: std::array::from_fn(|index| ServerSeat {
                stack: stacks[index],
                bet: 0,
                total_bet: 0,
                folded: stacks[index] == 0,
                all_in: false,
            }),
            community: [NO_CARD; 5],
            hole_cards: [[NO_CARD; 2]; SEATS],
            deck,
            deck_pos: 0,
            finished: false,
        };
        state.validate_full()?;
        state.deal_holes()?;
        state.post_blinds()?;
        state.current_turn = state
            .next_actionable(state.big_blind_seat()?)
            .ok_or_else(|| "no player can act after blinds".to_owned())?;
        state.validate()?;
        Ok(state)
    }

    /// Convert a legacy server table that was persisted as Aleo-native
    /// `BettingTableState`. The old snapshot had no public hole-card opening;
    /// starting a fresh local deck is safer than invoking the native machine.
    pub fn from_legacy(
        deck: [u8; DECK_SIZE],
        hand_id: u32,
        call_seq: u32,
        street: u8,
        button: u8,
        current_turn: u8,
        current_bet: u64,
        min_raise: u64,
        pot: u64,
        acted_mask: u16,
        seats: [ServerSeat; SEATS],
    ) -> Result<Self, String> {
        let mut state = Self {
            hand_id,
            call_seq,
            street,
            button: button % SEATS as u8,
            current_turn,
            current_bet,
            min_raise: min_raise.max(1),
            pot,
            acted_mask,
            seats,
            community: [NO_CARD; 5],
            hole_cards: [[NO_CARD; 2]; SEATS],
            deck,
            deck_pos: 0,
            finished: false,
        };
        state.validate_full()?;
        state.deal_holes()?;
        let board_cards = match street {
            2 => 0,
            3 => 3,
            4 => 4,
            5 => 5,
            _ => 0,
        };
        if board_cards > 0 {
            state.deal_board_to(board_cards)?;
        }
        state.validate()?;
        Ok(state)
    }

    pub fn available_actions(&self) -> Vec<&'static str> {
        if self.finished || self.current_turn == NO_SEAT {
            return Vec::new();
        }
        let seat = self.seats[usize::from(self.current_turn)];
        if seat.folded || seat.all_in || seat.stack == 0 {
            return Vec::new();
        }
        let mut actions = vec!["fold"];
        if self.current_bet == seat.bet {
            actions.push("check");
        } else if seat.stack > 0 {
            actions.push("call");
        }
        if self.current_bet == 0 && seat.stack > 0 {
            actions.push("bet");
        }
        if self.current_bet > 0 {
            let all_in_target = seat.bet.saturating_add(seat.stack);
            if all_in_target > self.current_bet
                && (all_in_target >= self.current_bet.saturating_add(self.min_raise)
                    || all_in_target == self.current_bet.saturating_add(seat.stack))
            {
                actions.push("raise");
            }
        }
        actions
    }

    pub fn apply(&self, action: ServerAction) -> Result<ServerTransition, String> {
        self.validate()?;
        if self.finished {
            return Err("table has completed".into());
        }
        let actor = self.current_turn;
        if actor == NO_SEAT || usize::from(actor) >= SEATS {
            return Err("table has no actionable turn".into());
        }
        let mut next = self.clone();
        let index = usize::from(actor);
        let before = next.seats[index];
        if before.folded || before.all_in || before.stack == 0 {
            return Err("current player cannot act".into());
        }
        let bit = 1u16 << actor;
        let mut reopens_action = false;
        match action {
            ServerAction::Check => {
                if before.bet != next.current_bet {
                    return Err("check is not available facing a bet".into());
                }
            }
            ServerAction::Call => {
                let to_call = next.current_bet.saturating_sub(before.bet);
                if to_call == 0 {
                    return Err("call is not available when already matched".into());
                }
                let debit = to_call.min(before.stack);
                next.commit(index, debit)?;
                if next.seats[index].stack == 0 {
                    next.seats[index].all_in = true;
                }
            }
            ServerAction::Fold => {
                next.seats[index].folded = true;
                next.acted_mask |= bit;
            }
            ServerAction::Bet { amount } => {
                if next.current_bet != 0 || before.bet != 0 || amount == 0 {
                    return Err("opening bet is not available".into());
                }
                if amount > before.stack {
                    return Err("bet exceeds stack".into());
                }
                if amount < next.min_raise && amount != before.stack {
                    return Err("short bet must be all-in".into());
                }
                next.commit(index, amount)?;
                next.current_bet = amount;
                if amount >= next.min_raise {
                    next.min_raise = amount;
                    reopens_action = true;
                }
                if next.seats[index].stack == 0 {
                    next.seats[index].all_in = true;
                }
            }
            ServerAction::Raise { target_total_bet } => {
                if target_total_bet <= next.current_bet || target_total_bet <= before.bet {
                    return Err("raise target is not above the current bet".into());
                }
                let debit = target_total_bet
                    .checked_sub(before.bet)
                    .ok_or_else(|| "raise debit underflow".to_owned())?;
                if debit > before.stack {
                    return Err("raise exceeds stack".into());
                }
                let raise_delta = target_total_bet - next.current_bet;
                let all_in = debit == before.stack;
                if raise_delta < next.min_raise && !all_in {
                    return Err("short raise must be all-in".into());
                }
                next.commit(index, debit)?;
                next.current_bet = target_total_bet;
                if raise_delta >= next.min_raise {
                    next.min_raise = raise_delta;
                    reopens_action = true;
                }
                if next.seats[index].stack == 0 {
                    next.seats[index].all_in = true;
                }
            }
        }
        next.call_seq = next
            .call_seq
            .checked_add(1)
            .ok_or("action sequence overflow")?;
        if !matches!(action, ServerAction::Fold) {
            next.acted_mask |= bit;
        }
        if reopens_action {
            next.acted_mask = next.inactive_mask() | bit;
        }
        next.current_turn = next.next_actionable(actor).unwrap_or(NO_SEAT);

        if next.non_folded_count() <= 1 {
            return next.finish_hand();
        }
        if next.round_closed() {
            return next.close_round();
        }
        next.validate()?;
        Ok(ServerTransition {
            state: next,
            settlement: None,
        })
    }

    fn commit(&mut self, index: usize, amount: u64) -> Result<(), String> {
        if amount > self.seats[index].stack {
            return Err("chip debit exceeds stack".into());
        }
        self.seats[index].stack -= amount;
        self.seats[index].bet = self.seats[index]
            .bet
            .checked_add(amount)
            .ok_or("street bet overflow")?;
        self.seats[index].total_bet = self.seats[index]
            .total_bet
            .checked_add(amount)
            .ok_or("total bet overflow")?;
        self.pot = self.pot.checked_add(amount).ok_or("pot overflow")?;
        Ok(())
    }

    fn close_round(mut self) -> Result<ServerTransition, String> {
        if self.street == 5 {
            return self.finish_hand();
        }
        let next_street = self.street + 1;
        match self.street {
            2 => self.deal_flop()?,
            3 | 4 => self.deal_one_board_card()?,
            _ => return Err("invalid betting street".into()),
        }
        self.street = next_street;
        for seat in &mut self.seats {
            seat.bet = 0;
        }
        self.current_bet = 0;
        self.min_raise = BIG_BLIND;
        self.acted_mask = self.inactive_mask();
        self.current_turn = self.next_actionable(self.button).unwrap_or(NO_SEAT);
        if self.non_folded_count() <= 1 {
            return self.finish_hand();
        }
        if self.current_turn == NO_SEAT {
            if self.street < 5 {
                return self.close_round();
            }
            return self.finish_hand();
        }
        self.validate()?;
        Ok(ServerTransition {
            state: self,
            settlement: None,
        })
    }

    fn finish_hand(mut self) -> Result<ServerTransition, String> {
        if self.street < 5 {
            while self.street < 5 {
                match self.street {
                    2 => self.deal_flop()?,
                    3 | 4 => self.deal_one_board_card()?,
                    _ => return Err("invalid showdown street".into()),
                }
                self.street += 1;
            }
        }
        let non_folded = self.non_folded_mask();
        if non_folded == 0 {
            return Err("hand has no live player".into());
        }
        let mut payouts = [0u64; SEATS];
        let mut winner_mask = 0u16;
        if non_folded.count_ones() == 1 {
            let winner = non_folded.trailing_zeros() as usize;
            payouts[winner] = self.pot;
            winner_mask = 1u16 << winner;
        } else {
            let mut scores = [0u64; SEATS];
            for seat in 0..SEATS {
                if non_folded & (1u16 << seat) != 0 {
                    let cards = [
                        self.hole_cards[seat][0],
                        self.hole_cards[seat][1],
                        self.community[0],
                        self.community[1],
                        self.community[2],
                        self.community[3],
                        self.community[4],
                    ];
                    scores[seat] = evaluate_seven_cards(cards)?;
                }
            }
            self.distribute_side_pots(non_folded, &scores, &mut payouts, &mut winner_mask)?;
        }
        let settlement = ServerSettlement {
            hand_id: self.hand_id,
            winner_mask,
            gross_pot: self.pot,
            payouts,
        };
        let mut next_stacks = [0u64; SEATS];
        for seat in 0..SEATS {
            next_stacks[seat] = self.seats[seat]
                .stack
                .checked_add(payouts[seat])
                .ok_or("payout stack overflow")?;
        }
        if next_stacks.iter().filter(|stack| **stack > 0).count() < 2 {
            for seat in 0..SEATS {
                self.seats[seat].stack = next_stacks[seat];
            }
            self.finished = true;
            self.street = 6;
            self.current_turn = NO_SEAT;
            self.validate_finished()?;
            return Ok(ServerTransition {
                state: self,
                settlement: Some(settlement),
            });
        }
        let next_button = self.next_occupied(self.button)?;
        let mut bytes = [0u8; 8];
        OsRng.fill_bytes(&mut bytes);
        let mut new_deck = [0u8; DECK_SIZE];
        for (index, card) in new_deck.iter_mut().enumerate() {
            *card = index as u8;
        }
        for index in (1..DECK_SIZE).rev() {
            let random = u64::from_le_bytes(bytes) ^ u64::from(self.hand_id) ^ index as u64;
            let swap = (random as usize) % (index + 1);
            new_deck.swap(index, swap);
            bytes.rotate_left(1);
        }
        let next = Self::new(new_deck, next_stacks, self.hand_id + 1, next_button)?;
        Ok(ServerTransition {
            state: next,
            settlement: Some(settlement),
        })
    }

    fn distribute_side_pots(
        &self,
        non_folded: u16,
        scores: &[u64; SEATS],
        payouts: &mut [u64; SEATS],
        winner_mask: &mut u16,
    ) -> Result<(), String> {
        let mut levels: Vec<u64> = self.seats.iter().map(|seat| seat.total_bet).collect();
        levels.sort_unstable();
        levels.dedup();
        let mut previous = 0u64;
        for level in levels {
            if level <= previous {
                continue;
            }
            let contributors = self
                .seats
                .iter()
                .filter(|seat| seat.total_bet >= level)
                .count() as u64;
            let amount = (level - previous)
                .checked_mul(contributors)
                .ok_or("side pot overflow")?;
            if amount == 0 {
                previous = level;
                continue;
            }
            let mut eligible = 0u16;
            for seat in 0..SEATS {
                if non_folded & (1u16 << seat) != 0 && self.seats[seat].total_bet >= level {
                    eligible |= 1u16 << seat;
                }
            }
            if eligible == 0 {
                eligible = non_folded;
            }
            let best = (0..SEATS)
                .filter(|seat| eligible & (1u16 << seat) != 0)
                .map(|seat| scores[seat])
                .max()
                .ok_or("side pot has no winner")?;
            let mut winners = [false; SEATS];
            let mut count = 0u64;
            for seat in 0..SEATS {
                winners[seat] = eligible & (1u16 << seat) != 0 && scores[seat] == best;
                if winners[seat] {
                    count += 1;
                    *winner_mask |= 1u16 << seat;
                }
            }
            let share = amount / count;
            let remainder = amount % count;
            // Match the Texas Poker settlement rule: when a pot cannot be
            // split evenly, the first odd chip goes to the seat immediately
            // clockwise from the button, then continues around the table.
            let mut ordinal = 0u64;
            for offset in 1..=SEATS {
                let seat = (usize::from(self.button) + offset) % SEATS;
                if winners[seat] {
                    payouts[seat] = payouts[seat]
                        .checked_add(share + u64::from(ordinal < remainder))
                        .ok_or("payout overflow")?;
                    ordinal += 1;
                }
            }
            previous = level;
        }
        Ok(())
    }

    fn post_blinds(&mut self) -> Result<(), String> {
        let small = self.next_occupied(self.button)?;
        let big = self.next_occupied(small)?;
        self.commit(
            small as usize,
            SMALL_BLIND.min(self.seats[small as usize].stack),
        )?;
        self.commit(big as usize, BIG_BLIND.min(self.seats[big as usize].stack))?;
        if self.seats[small as usize].stack == 0 {
            self.seats[small as usize].all_in = true;
        }
        if self.seats[big as usize].stack == 0 {
            self.seats[big as usize].all_in = true;
        }
        Ok(())
    }

    fn big_blind_seat(&self) -> Result<u8, String> {
        let small = self.next_occupied(self.button)?;
        self.next_occupied(small)
    }

    fn deal_holes(&mut self) -> Result<(), String> {
        for round in 0..2 {
            for seat in 0..SEATS {
                if self.seats[seat].folded {
                    continue;
                }
                self.hole_cards[seat][round] = self.draw_card()?;
            }
        }
        Ok(())
    }

    fn deal_flop(&mut self) -> Result<(), String> {
        let _ = self.draw_card()?;
        for index in 0..3 {
            self.community[index] = self.draw_card()?;
        }
        Ok(())
    }

    fn deal_one_board_card(&mut self) -> Result<(), String> {
        let _ = self.draw_card()?;
        let index = match self.street {
            3 => 3,
            4 => 4,
            _ => return Err("invalid board street".into()),
        };
        self.community[index] = self.draw_card()?;
        Ok(())
    }

    fn deal_board_to(&mut self, count: usize) -> Result<(), String> {
        if count >= 3 {
            self.deal_flop()?;
        }
        if count >= 4 {
            self.street = 3;
            self.deal_one_board_card()?;
        }
        if count >= 5 {
            self.street = 4;
            self.deal_one_board_card()?;
        }
        Ok(())
    }

    fn draw_card(&mut self) -> Result<u8, String> {
        let index = usize::from(self.deck_pos);
        if index >= DECK_SIZE {
            return Err("deck exhausted".into());
        }
        self.deck_pos += 1;
        Ok(self.deck[index])
    }

    fn next_actionable(&self, after: u8) -> Option<u8> {
        (1..=SEATS)
            .map(|offset| (usize::from(after) + offset) % SEATS)
            .map(|seat| seat as u8)
            .find(|seat| {
                let value = self.seats[usize::from(*seat)];
                !value.folded && !value.all_in && value.stack > 0
            })
    }

    fn next_occupied(&self, after: u8) -> Result<u8, String> {
        (1..=SEATS)
            .map(|offset| (usize::from(after) + offset) % SEATS)
            .map(|seat| seat as u8)
            .find(|seat| self.seats[usize::from(*seat)].stack > 0)
            .ok_or_else(|| "fewer than two funded seats remain".to_owned())
    }

    fn inactive_mask(&self) -> u16 {
        let mut mask = 0u16;
        for seat in 0..SEATS {
            if self.seats[seat].folded || self.seats[seat].all_in {
                mask |= 1u16 << seat;
            }
        }
        mask
    }

    fn non_folded_mask(&self) -> u16 {
        let mut mask = 0u16;
        for seat in 0..SEATS {
            if !self.seats[seat].folded {
                mask |= 1u16 << seat;
            }
        }
        mask
    }

    fn non_folded_count(&self) -> u32 {
        self.non_folded_mask().count_ones()
    }

    fn round_closed(&self) -> bool {
        let actionable = self
            .seats
            .iter()
            .enumerate()
            .filter(|(_, seat)| !seat.folded && !seat.all_in);
        actionable.clone().all(|(index, seat)| {
            self.acted_mask & (1u16 << index) != 0 && seat.bet == self.current_bet
        })
    }

    fn validate_deck(&self) -> Result<(), String> {
        let mut sorted = self.deck;
        sorted.sort_unstable();
        if sorted != std::array::from_fn(|index| index as u8) {
            return Err("server deck is not a permutation".into());
        }
        Ok(())
    }

    /// Validate the parts of the mutable betting state that can change after
    /// an action. The immutable deck permutation is checked at construction
    /// and snapshot load, not sorted again on every check/call/fold.
    fn validate(&self) -> Result<(), String> {
        if self.street < 2 || self.street > 5 || self.current_bet > 10_000_000 {
            return Err("server table has an invalid betting state".into());
        }
        if usize::from(self.deck_pos) > DECK_SIZE {
            return Err("server deck cursor is out of range".into());
        }
        let total = self
            .seats
            .iter()
            .try_fold(0u64, |sum, seat| sum.checked_add(seat.total_bet))
            .ok_or("server total bet overflow")?;
        if total != self.pot {
            return Err("server pot differs from seat contributions".into());
        }
        Ok(())
    }

    fn validate_full(&self) -> Result<(), String> {
        self.validate_deck()?;
        self.validate()
    }

    /// Validate a state decoded from durable storage before it becomes live.
    pub fn validate_persisted(&self) -> Result<(), String> {
        if self.finished {
            self.validate_finished()
        } else {
            self.validate_full()
        }
    }

    fn validate_finished(&self) -> Result<(), String> {
        self.validate_deck()?;
        if !self.finished || self.street != 6 || self.current_turn != NO_SEAT {
            return Err("finished server table has an invalid marker".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_odd_chips_starts_clockwise_after_button() {
        let deck = std::array::from_fn(|index| index as u8);
        let mut state = ServerHoldemState::new(deck, [100; SEATS], 1, 0).unwrap();
        state.seats = [
            ServerSeat {
                stack: 97,
                bet: 0,
                total_bet: 3,
                folded: false,
                all_in: false,
            },
            ServerSeat {
                stack: 97,
                bet: 0,
                total_bet: 3,
                folded: false,
                all_in: false,
            },
            ServerSeat {
                stack: 99,
                bet: 0,
                total_bet: 1,
                folded: true,
                all_in: false,
            },
        ];
        state.pot = 7;
        state.button = 0;

        let mut payouts = [0; SEATS];
        let mut winner_mask = 0;
        state
            .distribute_side_pots(0b011, &[42, 42, 0], &mut payouts, &mut winner_mask)
            .unwrap();

        // The odd chip from the 3-chip bottom layer goes to seat 1,
        // immediately clockwise from button 0. The folded contributor is
        // never eligible.
        assert_eq!(payouts, [3, 4, 0]);
        assert_eq!(winner_mask, 0b011);
        assert_eq!(payouts.iter().sum::<u64>(), state.pot);
    }
}
