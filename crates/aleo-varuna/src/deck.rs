use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::{Field as ConsoleField, U8 as ConsoleU8},
};

use crate::{
    incremental_state::{CircuitField, E, assert_eq, assert_true, domain, u8_constant},
    transition::NativeField,
};

pub const DECK_SIZE: usize = 52;
pub const DECK_OPENING_DOMAIN: &str = "zgame.aleo.poker.deck-opening.permutation.v1";

pub fn validate_deck_permutation(deck: &[u8; DECK_SIZE]) -> Result<(), String> {
    let mut seen = [false; DECK_SIZE];
    for card in deck {
        let index = usize::from(*card);
        if index >= DECK_SIZE || seen[index] {
            return Err("deck opening is not a permutation of 0..51".into());
        }
        seen[index] = true;
    }
    Ok(())
}

pub fn deck_opening_root_native(
    table_id: NativeField,
    hand_id: u32,
    participant_mask: u16,
    deck_lineage_root: NativeField,
    deck: &[u8; DECK_SIZE],
) -> Result<NativeField, String> {
    if table_id == NativeField::from_u64(0)
        || participant_mask.count_ones() < 2
        || deck_lineage_root == NativeField::from_u64(0)
    {
        return Err("deck opening identity is not canonical".into());
    }
    validate_deck_permutation(deck)?;
    let mut fields = vec![
        ConsoleField::new_domain_separator(DECK_OPENING_DOMAIN),
        table_id,
        NativeField::from_u32(hand_id),
        NativeField::from_u16(participant_mask),
        deck_lineage_root,
    ];
    fields.extend(deck.iter().copied().map(NativeField::from_u8));
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

pub(crate) fn inject_and_constrain_deck(deck: &[u8; DECK_SIZE]) -> [U8<E>; DECK_SIZE] {
    let injected = deck.map(|card| U8::new(Mode::Private, ConsoleU8::new(card)));
    for card in &injected {
        assert_true(&card.is_less_than(&u8_constant(DECK_SIZE as u8)));
    }
    for left in 0..DECK_SIZE {
        for right in left + 1..DECK_SIZE {
            assert_true(&injected[left].is_not_equal(&injected[right]));
        }
    }
    injected
}

pub(crate) fn constrain_deck_opening_root(
    expected_root: CircuitField,
    table_id: CircuitField,
    hand_id: CircuitField,
    participant_mask: CircuitField,
    deck_lineage_root: CircuitField,
    deck: &[U8<E>; DECK_SIZE],
) {
    let mut fields = vec![
        domain(DECK_OPENING_DOMAIN),
        table_id,
        hand_id,
        participant_mask,
        deck_lineage_root,
    ];
    fields.extend(deck.iter().map(U8::to_field));
    assert_eq(E::hash_psd8(&fields), expected_root);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_binds_a_complete_permutation_and_identity() {
        let deck = std::array::from_fn(|index| index as u8);
        let root = deck_opening_root_native(
            NativeField::from_u64(1),
            2,
            0b111,
            NativeField::from_u64(3),
            &deck,
        )
        .unwrap();
        let mut duplicate = deck;
        duplicate[51] = 0;
        assert!(validate_deck_permutation(&duplicate).is_err());
        assert_ne!(
            root,
            deck_opening_root_native(
                NativeField::from_u64(1),
                3,
                0b111,
                NativeField::from_u64(3),
                &deck,
            )
            .unwrap()
        );
    }
}
