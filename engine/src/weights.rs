use balatro_exact::{Card, ConsumableKind, Edition, Enhancement, JokerKind, Seal, VoucherKind};

/// No weight has this name.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UnknownWeight(pub String);

impl std::fmt::Display for UnknownWeight {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "unknown weight {}", self.0)
    }
}

impl std::error::Error for UnknownWeight {}

macro_rules! weights {
    ($($(#[$doc:meta])* $name:ident = $value:expr,)*) => {
        /// All numbers that decide what the engine does. Values are in dollars unless something else is said, estimated
        /// for one purchase in the middle of a run.
        #[derive(Clone, PartialEq, Debug)]
        pub struct Weights {
            $($(#[$doc])* pub $name: f64,)*
            /// Value of effects of jokers that the scorer cannot see; `flat.j_egg` for [`Weights::set`].
            pub flat: [f64; JokerKind::ALL.len()],
            /// Dollars per round that jokers earn; `income.j_egg`.
            pub joker_income: [f64; JokerKind::ALL.len()],
            /// How far a growing or shrinking joker will have moved over the next rounds: mult, X mult or chips;
            /// `project.j_ramen`.
            pub project: [f64; JokerKind::ALL.len()],
            /// `voucher.v_hone`.
            pub voucher: [f64; VoucherKind::ALL.len()],
            /// `consumable.c_fool`. Planets, The Hermit, Temperance and the ones with a weight of their own are not used.
            pub consumable: [f64; ConsumableKind::ALL.len()],
        }

        impl Weights {
            /// The names of all weights outside of the tables.
            pub const NAMES: &[&str] = &[$(stringify!($name)),*];

            fn number(&mut self, name: &str) -> Option<&mut f64> {
                match name {
                    $(stringify!($name) => Some(&mut self.$name),)*
                    _ => None,
                }
            }
        }

        impl Default for Weights {
            /// The numbers of the Lua engine.
            fn default() -> Self {
                Weights {
                    $($name: $value,)*
                    flat: table(JokerKind::ALL, JokerKind::from_key, FLAT),
                    joker_income: table(JokerKind::ALL, JokerKind::from_key, INCOME),
                    project: table(JokerKind::ALL, JokerKind::from_key, PROJECT),
                    voucher: table(VoucherKind::ALL, VoucherKind::from_key, VOUCHERS),
                    consumable: table(ConsumableKind::ALL, ConsumableKind::from_key, CONSUMABLES),
                }
            }
        }
    };
}

weights! {
    /// Multiplying the score by e, when the build is weaker than the next boss.
    weak = 40.0,
    /// The same for a build that is good enough.
    fair = 32.0,
    /// The same for a strong build.
    strong = 26.0,
    /// Strength from which a build is not weak: how many times over an average round would beat the next boss.
    fair_from = 1.0,
    /// Strength from which a build is strong.
    strong_from = 3.0,
    /// How much more a stronger build is worth with every ante, as a part of its worth in ante 1.
    log_ante = 0.6,
    /// Value of any joker that multiplies mult, now or once it has grown.
    x_mult = 0.0,
    /// Share of the income of money jokers that counts.
    income = 0.6,
    /// For how many rounds it counts.
    income_rounds = 5.0,
    /// How much better a joker must be to replace another.
    replace = 4.0,
    /// Mult added to all hands per ante: later hands are bigger, so multipliers matter more.
    base_mult = 3.0,
    /// Chips added to all hands per ante.
    base_chips = 12.0,
    buffoon = 9.0,
    arcana = 5.0,
    celestial = 5.5,
    spectral = 5.0,
    standard = 1.5,
    /// Money left after a reroll with a weak build.
    keep_weak = 8.0,
    keep_fair = 28.8,
    keep_strong = 26.0,
    /// Strength from which `keep_strong` counts.
    keep_strong_from = 2.0,
    /// Part of the average hand that counts for the strength of a build.
    hand_share = 0.75,
    /// What a dollar of lost interest costs.
    interest = 0.57,
    /// Hands per round that earn dollars.
    paid_hands = 3.0,
    /// A joker that brings its own slot.
    negative = 8.0,
    /// Factor for the effects of perishable jokers.
    perishable = 0.5,
    /// Part of the rent that counts.
    rental = 0.6,
    /// Filling one of the first three slots.
    early_slot = 2.0,
    /// Factor for the levels of planets, which stay for the whole run.
    planet = 1.5,
    /// Any planet.
    planet_flat = 0.2,
    /// Any planet with Constellation.
    constellation = 3.0,
    /// Selling a joker to make room.
    make_room = 1.0,
    /// Part of the dollars from The Hermit and Temperance that counts.
    money = 0.9,
    /// The Hermit waits for this many dollars.
    hermit_from = 10.0,
    /// The Fool when it copies something.
    fool = 3.0,
    /// Wraith without any dollars.
    wraith = 9.0,
    /// Wraith: what a lost dollar costs.
    wraith_dollar = 0.8,
    /// Hex and Ankh with a single joker.
    lone_joker = 8.0,
    /// Immolate with less than $25.
    immolate_poor = 7.0,
    immolate_rich = 4.0,
    /// Factor for vouchers from ante 7 on.
    late_voucher = 0.4,
    /// Factor for vouchers with a build below `weak_voucher_below`.
    weak_voucher = 0.6,
    weak_voucher_below = 0.9,
    /// Factor for packs with a weak build, except for Standard Packs.
    weak_pack = 1.25,
    /// Factor for Buffoon Packs without a free slot.
    buffoon_full = 0.55,
    /// Buffoon Packs while there are less than three jokers.
    buffoon_early = 3.0,
    /// Celestial Packs with Telescope.
    telescope = 3.0,
    jumbo = 1.35,
    mega = 1.8,
    /// Any playing card.
    card = -1.0,
    /// A ten, face card or ace.
    card_high = 0.7,
    card_foil = 2.0,
    card_holo = 3.0,
    card_polychrome = 6.0,
    card_gold_seal = 3.0,
    card_red_seal = 4.0,
    card_blue_seal = 3.0,
    card_purple_seal = 3.0,
    card_bonus = 1.5,
    card_mult = 2.0,
    card_wild = 1.5,
    card_glass = 3.5,
    card_steel = 3.5,
    card_stone = 0.0,
    card_gold = 2.0,
    card_lucky = 2.5,
    /// Cards that Death copies must be this much better, in chips.
    death = 4.0,
    /// Cards of another suit that a deck may have more before suits are not changed any more.
    suit_lead = 3.0,
    /// With a model: how much the logarithm of the odds must improve for a purchase.
    margin = 0.0,
    /// Whether a joker is sold to end the Verdant Leaf's debuff.
    sell_for_leaf = 1.0,
    /// Playing: how sharply the chance to win depends on the points still needed.
    chance_slope = 4.5,
    /// Needed part of the expected points at which the chance to win is one half.
    chance_center = 0.9,
    /// Whether the state after every play and discard is known exactly when the next hand is judged.
    foresight = 0.0,
    /// Part of the chance to win that comes from sampled sums of future hands instead of their average.
    sampled_future = 0.0,
    /// Part of the gain from discards beyond the first one per hand.
    more_discards = 0.4,
    /// A Gold Card that stays in hand.
    held_gold = 3.0,
    /// A Blue Seal that stays in hand.
    held_blue_seal = 3.0,
    /// Risk for a Glass Card.
    played_glass = -0.75,
    /// Mult that a joker gains for good by a play.
    gained_mult = 0.0,
    /// The same for X1 mult.
    gained_x_mult = 0.0,
    /// The same for 10 chips, also of cards.
    gained_chips = 0.0,
    /// A consumable that a play creates.
    gained_card = 0.0,
    /// Chance to win a blind that is given up for a dollar.
    chance_dollar = 0.0,
}

fn table<K: Copy + PartialEq, const N: usize>(
    kinds: [K; N],
    from_key: fn(&str) -> Option<K>,
    entries: &[(&str, f64)],
) -> [f64; N] {
    let mut values = [0.0; N];
    for (key, value) in entries {
        let kind = from_key(key).expect("a key of the game");
        let at = kinds.iter().position(|k| *k == kind);
        values[at.expect("one of all kinds")] = *value;
    }
    values
}

impl Weights {
    /// Sets a weight by its name, or `table.key` with a key of the game for one in a table.
    pub fn set(&mut self, name: &str, value: f64) -> Result<(), UnknownWeight> {
        let joker = |key| JokerKind::from_key(key).map(|k| k as usize);
        let entry = match name.split_once('.') {
            None => self.number(name),
            Some(("flat", key)) => joker(key).map(|i| &mut self.flat[i]),
            Some(("income", key)) => joker(key).map(|i| &mut self.joker_income[i]),
            Some(("project", key)) => joker(key)
                .filter(|&i| growth(JokerKind::ALL[i]).is_some())
                .map(|i| &mut self.project[i]),
            Some(("voucher", key)) => {
                VoucherKind::from_key(key).map(|k| &mut self.voucher[k as usize])
            }
            Some(("consumable", key)) => {
                ConsumableKind::from_key(key).map(|k| &mut self.consumable[k as usize])
            }
            Some(_) => None,
        };
        *entry.ok_or_else(|| UnknownWeight(name.to_string()))? = value;
        Ok(())
    }

    /// Value of a playing card for the deck.
    pub(crate) fn playing_card(&self, card: &Card) -> f64 {
        let edition = match card.edition {
            Edition::None | Edition::Negative => 0.0,
            Edition::Foil => self.card_foil,
            Edition::Holographic => self.card_holo,
            Edition::Polychrome => self.card_polychrome,
        };
        let seal = match card.seal {
            Seal::None => 0.0,
            Seal::Gold => self.card_gold_seal,
            Seal::Red => self.card_red_seal,
            Seal::Blue => self.card_blue_seal,
            Seal::Purple => self.card_purple_seal,
        };
        let enhancement = match card.enhancement {
            Enhancement::None => 0.0,
            Enhancement::Bonus => self.card_bonus,
            Enhancement::Mult => self.card_mult,
            Enhancement::Wild => self.card_wild,
            Enhancement::Glass => self.card_glass,
            Enhancement::Steel => self.card_steel,
            Enhancement::Stone => self.card_stone,
            Enhancement::Gold => self.card_gold,
            Enhancement::Lucky => self.card_lucky,
        };
        let high = if card.rank >= 10 { self.card_high } else { 0.0 };
        self.card + edition + seal + enhancement + high
    }
}

/// The number of a joker that `project` changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Growth {
    Mult,
    XMult,
    Chips,
}

pub(crate) fn growth(kind: JokerKind) -> Option<Growth> {
    use JokerKind::*;
    Some(match kind {
        GreenJoker | RideTheBus | SpareTrousers | RedCard | FlashCard | CeremonialDagger
        | Popcorn => Growth::Mult,
        Constellation | Hologram | Vampire | Campfire | LuckyCat | Obelisk | GlassJoker
        | HitTheRoad | Ramen | Yorick | Caino => Growth::XMult,
        Runner | SquareJoker | Castle | WeeJoker | IceCream => Growth::Chips,
        _ => return None,
    })
}

const FLAT: &[(&str, f64)] = &[
    ("j_8_ball", 2.0),
    ("j_astronomer", 5.0),
    ("j_burglar", 5.0),
    ("j_burnt", 9.0),
    ("j_cartomancer", 6.0),
    ("j_certificate", 5.0),
    ("j_chaos", 3.0),
    ("j_chicot", 15.0),
    ("j_credit_card", 1.0),
    ("j_diet_cola", 4.0),
    ("j_dna", 6.0),
    ("j_drunkard", 4.0),
    ("j_hallucination", 3.0),
    ("j_hiker", 4.0),
    ("j_invisible", 5.0),
    ("j_juggler", 6.0),
    ("j_luchador", 3.0),
    ("j_marble", 0.0),
    ("j_merry_andy", 3.0),
    ("j_midas_mask", 3.0),
    ("j_mr_bones", 5.0),
    ("j_perkeo", 15.0),
    ("j_riff_raff", 5.0),
    ("j_seance", 1.0),
    ("j_sixth_sense", 3.0),
    ("j_space", 6.0),
    ("j_superposition", 2.0),
    ("j_trading", 4.0),
    ("j_troubadour", 5.0),
    ("j_turtle_bean", 4.0),
    ("j_vagabond", 4.0),
    ("j_oops", 1.0),
    ("j_ring_master", 0.0),
    ("j_madness", -8.0),
    ("j_stuntman", -5.0),
];

const INCOME: &[(&str, f64)] = &[
    ("j_golden", 4.0),
    ("j_rocket", 3.0),
    ("j_cloud_9", 4.0),
    ("j_satellite", 2.0),
    ("j_to_the_moon", 3.0),
    ("j_delayed_grat", 1.5),
    ("j_egg", 2.0),
    ("j_faceless", 2.0),
    ("j_mail", 3.0),
    ("j_gift", 2.0),
    ("j_reserved_parking", 2.0),
];

const PROJECT: &[(&str, f64)] = &[
    ("j_green_joker", 6.0),
    ("j_ride_the_bus", 4.0),
    ("j_trousers", 6.0),
    ("j_red_card", 3.0),
    ("j_flash", 4.0),
    ("j_ceremonial", 6.0),
    ("j_popcorn", -8.0),
    ("j_constellation", 0.2),
    ("j_hologram", 0.15),
    ("j_vampire", 0.1),
    ("j_campfire", 0.4),
    ("j_lucky_cat", 0.2),
    ("j_obelisk", 0.1),
    ("j_glass", 0.2),
    ("j_hit_the_road", 0.25),
    ("j_ramen", -0.25),
    ("j_yorick", 0.5),
    ("j_caino", 0.5),
    ("j_runner", 40.0),
    ("j_square", 20.0),
    ("j_castle", 25.0),
    ("j_wee", 30.0),
    ("j_ice_cream", -40.0),
];

const VOUCHERS: &[(&str, f64)] = &[
    ("v_overstock_norm", 11.0),
    ("v_clearance_sale", 12.0),
    ("v_hone", 7.0),
    ("v_reroll_surplus", 8.0),
    ("v_crystal_ball", 6.0),
    ("v_telescope", 11.0),
    ("v_grabber", 15.0),
    ("v_wasteful", 9.0),
    ("v_tarot_merchant", 7.0),
    ("v_planet_merchant", 9.0),
    ("v_seed_money", 11.0),
    ("v_blank", 2.0),
    ("v_magic_trick", 2.0),
    ("v_hieroglyph", 12.0),
    ("v_directors_cut", 3.0),
    ("v_paint_brush", 13.0),
    ("v_overstock_plus", 11.0),
    ("v_liquidation", 14.0),
    ("v_glow_up", 8.0),
    ("v_reroll_glut", 8.0),
    ("v_omen_globe", 5.0),
    ("v_observatory", 12.0),
    ("v_nacho_tong", 15.0),
    ("v_recyclomancy", 8.0),
    ("v_tarot_tycoon", 6.0),
    ("v_planet_tycoon", 8.0),
    ("v_money_tree", 10.0),
    ("v_antimatter", 25.0),
    ("v_illusion", 2.0),
    ("v_petroglyph", 9.0),
    ("v_retcon", 3.0),
    ("v_palette", 13.0),
];

const CONSUMABLES: &[(&str, f64)] = &[
    ("c_magician", 3.0),
    ("c_high_priestess", 5.0),
    ("c_empress", 3.0),
    ("c_emperor", 5.0),
    ("c_heirophant", 2.5),
    ("c_lovers", 2.5),
    ("c_chariot", 3.0),
    ("c_justice", 4.0),
    ("c_wheel_of_fortune", 3.5),
    ("c_strength", 2.5),
    ("c_hanged_man", 4.0),
    ("c_death", 5.0),
    ("c_devil", 3.5),
    ("c_tower", 0.5),
    ("c_star", 2.5),
    ("c_moon", 2.5),
    ("c_sun", 2.5),
    ("c_world", 2.5),
    ("c_judgement", 6.0),
    ("c_familiar", 1.0),
    ("c_grim", 3.0),
    ("c_incantation", 1.0),
    ("c_talisman", 4.0),
    ("c_aura", 5.0),
    ("c_sigil", 2.0),
    ("c_ouija", 0.5),
    ("c_ectoplasm", 5.0),
    ("c_deja_vu", 5.0),
    ("c_trance", 3.0),
    ("c_medium", 3.0),
    ("c_cryptid", 6.0),
    ("c_soul", 40.0),
    ("c_black_hole", 25.0),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_name() {
        let mut weights = Weights::default();
        for name in Weights::NAMES {
            weights.set(name, 1.0).expect("a number");
        }
        weights.set("flat.j_egg", 7.0).expect("in the table");
        assert_eq!(weights.flat[JokerKind::Egg as usize], 7.0);
        weights.set("project.j_ramen", 7.0).expect("in the table");
        assert_eq!(weights.project[JokerKind::Ramen as usize], 7.0);
        for name in ["flat", "flat.egg", "project.j_egg", "other.j_egg", "j_egg"] {
            assert!(weights.set(name, 1.0).is_err(), "{name}");
        }
    }

    #[test]
    fn only_growing_jokers_are_projected() {
        for kind in JokerKind::ALL {
            let amount = Weights::default().project[kind as usize];
            assert_eq!(growth(kind).is_some(), amount != 0.0, "{kind:?}");
        }
    }
}
