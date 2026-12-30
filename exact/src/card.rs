use crate::data::JokerKind;
use crate::state::RunState;

/// Suits in the order in which the game looks for flushes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
#[repr(u8)]
pub enum Suit {
    Spades,
    Hearts,
    Clubs,
    Diamonds,
}

impl Suit {
    pub const ALL: [Suit; 4] = [Suit::Spades, Suit::Hearts, Suit::Clubs, Suit::Diamonds];

    pub const fn bit(self) -> u8 {
        1 << self as u8
    }

    const fn is_red(self) -> bool {
        matches!(self, Suit::Hearts | Suit::Diamonds)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Enhancement {
    #[default]
    None,
    Bonus,
    Mult,
    Wild,
    Glass,
    Steel,
    Stone,
    Gold,
    Lucky,
}

impl Enhancement {
    pub const ALL: [Enhancement; 9] = [
        Enhancement::None,
        Enhancement::Bonus,
        Enhancement::Mult,
        Enhancement::Wild,
        Enhancement::Glass,
        Enhancement::Steel,
        Enhancement::Stone,
        Enhancement::Gold,
        Enhancement::Lucky,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Enhancement::None => "c_base",
            Enhancement::Bonus => "m_bonus",
            Enhancement::Mult => "m_mult",
            Enhancement::Wild => "m_wild",
            Enhancement::Glass => "m_glass",
            Enhancement::Steel => "m_steel",
            Enhancement::Stone => "m_stone",
            Enhancement::Gold => "m_gold",
            Enhancement::Lucky => "m_lucky",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Edition {
    #[default]
    None,
    Foil,
    Holographic,
    Polychrome,
    Negative,
}

impl Edition {
    pub(crate) const FOIL_CHIPS: f64 = 50.0;
    pub(crate) const HOLO_MULT: f64 = 10.0;
    pub(crate) const POLY_X_MULT: f64 = 1.5;

    /// What the edition adds to the price.
    pub const fn cost(self) -> i32 {
        match self {
            Edition::None => 0,
            Edition::Foil => 2,
            Edition::Holographic => 3,
            Edition::Polychrome | Edition::Negative => 5,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Seal {
    #[default]
    None,
    Gold,
    Red,
    Blue,
    Purple,
}

/// Jokers that change how cards are read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rules {
    pub four_fingers: bool,
    pub shortcut: bool,
    pub smeared: bool,
    pub pareidolia: bool,
    pub splash: bool,
}

impl Rules {
    pub fn new(state: &RunState) -> Self {
        let mut rules = Rules::default();
        for joker in state.jokers.iter().filter(|j| !j.debuff) {
            match joker.kind {
                JokerKind::FourFingers => rules.four_fingers = true,
                JokerKind::Shortcut => rules.shortcut = true,
                JokerKind::SmearedJoker => rules.smeared = true,
                JokerKind::Pareidolia => rules.pareidolia = true,
                JokerKind::Splash => rules.splash = true,
                _ => {}
            }
        }
        rules
    }
}

/// A playing card.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Card {
    /// Unique within the run and increasing in order of creation.
    pub id: u32,
    /// Chips added for good by Hiker.
    pub perma_bonus: u32,
    /// 2 to 14, Jack is 11 and Ace is 14.
    pub rank: u8,
    pub suit: Suit,
    /// The first suit of the card, which breaks ties when the hand is sorted.
    pub original_suit: Suit,
    pub enhancement: Enhancement,
    pub edition: Edition,
    pub seal: Seal,
    pub debuff: bool,
    /// Debuffed until the card gets a new enhancement (challenge rule `debuff_played_cards`).
    pub perma_debuff: bool,
    pub played_this_ante: bool,
    pub face_down: bool,
    /// Selected by Cerulean Bell.
    pub forced_selection: bool,
    /// The game's `added_to_deck`: bought or copied cards make the blind check all debuffs again when they are
    /// destroyed.
    pub in_deck: bool,
}

impl Card {
    pub const fn new(id: u32, rank: u8, suit: Suit) -> Self {
        Card {
            id,
            perma_bonus: 0,
            rank,
            suit,
            original_suit: suit,
            enhancement: Enhancement::None,
            edition: Edition::None,
            seal: Seal::None,
            debuff: false,
            perma_debuff: false,
            played_this_ante: false,
            face_down: false,
            forced_selection: false,
            in_deck: false,
        }
    }

    /// Chips printed on the card.
    pub const fn nominal(&self) -> u8 {
        match self.rank {
            14 => 11,
            11..=13 => 10,
            rank => rank,
        }
    }

    /// `Card:get_id`. Stone cards get a random negative id in the game, which never matches; here it is 0.
    pub fn rank_id(&self) -> u8 {
        if self.enhancement == Enhancement::Stone {
            0
        } else {
            self.rank
        }
    }

    /// `Card:is_face(true)`: ignores a debuff.
    pub fn is_face_base(&self, rules: Rules) -> bool {
        rules.pareidolia || matches!(self.rank_id(), 11..=13)
    }

    pub fn is_face(&self, rules: Rules) -> bool {
        !self.debuff && self.is_face_base(rules)
    }

    fn printed_suits(&self, rules: Rules) -> u8 {
        if !rules.smeared {
            self.suit.bit()
        } else if self.suit.is_red() {
            Suit::Hearts.bit() | Suit::Diamonds.bit()
        } else {
            Suit::Spades.bit() | Suit::Clubs.bit()
        }
    }

    /// The suits for which `Card:is_suit(suit, true)` holds, as [`Suit`] bits.
    pub(crate) fn suits_base(&self, rules: Rules) -> u8 {
        match self.enhancement {
            Enhancement::Stone => 0,
            Enhancement::Wild => 0b1111,
            _ => self.printed_suits(rules),
        }
    }

    /// The suits for which `Card:is_suit(suit)` holds.
    pub(crate) fn suits(&self, rules: Rules) -> u8 {
        if self.debuff {
            0
        } else {
            self.suits_base(rules)
        }
    }

    /// The suits for which `Card:is_suit(suit, nil, true)` holds, as [`Suit::bit`]s: a debuffed card keeps its printed
    /// suit.
    pub fn flush_suits(&self, rules: Rules) -> u8 {
        match self.enhancement {
            Enhancement::Stone => 0,
            Enhancement::Wild if !self.debuff => 0b1111,
            _ => self.printed_suits(rules),
        }
    }

    pub fn is_suit(&self, suit: Suit, rules: Rules) -> bool {
        self.suits(rules) & suit.bit() != 0
    }

    /// `Card:get_chip_bonus` of a card that is not debuffed.
    pub fn chips(&self) -> f64 {
        let bonus = match self.enhancement {
            Enhancement::Stone => 50,
            Enhancement::Bonus => 30 + u32::from(self.nominal()),
            _ => u32::from(self.nominal()),
        };
        f64::from(bonus + self.perma_bonus)
    }
}
