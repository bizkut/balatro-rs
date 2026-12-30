//! Data tables of `game.lua`. `tests/game_lua.rs` compares them with the original.

use crate::card::{Enhancement, Suit};
use Cfg::{Bool, Num, Str};

/// A value of a `config` table.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cfg {
    Num(f64),
    Str(&'static str),
    Bool(bool),
}

/// A `config` table; nested tables are flattened, `extra = {chips = 0}` is `extra.chips`.
pub type Config = &'static [(&'static str, Cfg)];

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    i == a.len() && i == b.len()
}

/// Looks up a config value.
pub(crate) const fn config(table: Config, key: &str) -> Option<Cfg> {
    let mut i = 0;
    while i < table.len() {
        if same(table[i].0, key) {
            return Some(table[i].1);
        }
        i += 1;
    }
    None
}

/// Looks up a config number, `default` when it is absent.
pub(crate) const fn number(table: Config, key: &str, default: f64) -> f64 {
    match config(table, key) {
        Some(Num(n)) => n,
        _ => default,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct JokerInfo {
    pub key: &'static str,
    pub name: &'static str,
    /// 1 common, 2 uncommon, 3 rare, 4 legendary.
    pub rarity: u8,
    pub cost: i32,
    pub blueprint_compat: bool,
    pub perishable_compat: bool,
    pub eternal_compat: bool,
    /// Only offered when the deck has a card with this enhancement.
    pub enhancement_gate: Option<Enhancement>,
    pub config: Config,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConsumableSet {
    Tarot,
    Planet,
    Spectral,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ConsumableInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub set: ConsumableSet,
    pub cost: i32,
    /// The poker hand a planet levels up.
    pub hand: Option<Hand>,
    pub config: Config,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VoucherInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub cost: i32,
    pub requires: Option<VoucherKind>,
    pub config: Config,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BackInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub config: Config,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Boss {
    pub min_ante: u8,
    pub max_ante: u8,
    pub showdown: bool,
}

/// The `debuff` table of a blind.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Debuff {
    None,
    Suit(Suit),
    Face,
    /// Hands with fewer cards do not score.
    MinCards(u8),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BlindInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub dollars: i32,
    /// Multiplier on the base amount of the ante.
    pub mult: f64,
    pub boss: Option<Boss>,
    pub debuff: Debuff,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HandInfo {
    pub key: &'static str,
    pub chips: f64,
    pub mult: f64,
    pub level_chips: f64,
    pub level_mult: f64,
    pub visible: bool,
}

/// A skip tag.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TagInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub min_ante: i32,
    /// Only offered once this joker or edition has been discovered.
    pub requires: Option<&'static str>,
    pub config: Config,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PackSet {
    Arcana,
    Celestial,
    Standard,
    Buffoon,
    Spectral,
}

/// A booster pack.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PackInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub set: PackSet,
    pub cost: i32,
    pub weight: f64,
    /// Number of cards in the pack.
    pub size: u8,
    /// Number of cards to choose.
    pub choose: u8,
}

const fn tag(
    key: &'static str,
    name: &'static str,
    min_ante: i32,
    requires: Option<&'static str>,
    config: Config,
) -> TagInfo {
    TagInfo {
        key,
        name,
        min_ante,
        requires,
        config,
    }
}

const fn pack(
    key: &'static str,
    name: &'static str,
    set: PackSet,
    cost: i32,
    weight: f64,
    size: u8,
    choose: u8,
) -> PackInfo {
    PackInfo {
        key,
        name,
        set,
        cost,
        weight,
        size,
        choose,
    }
}

const fn joker(
    key: &'static str,
    name: &'static str,
    rarity: u8,
    cost: i32,
    compat: &str,
    enhancement_gate: Option<Enhancement>,
    config: Config,
) -> JokerInfo {
    let c = compat.as_bytes();
    JokerInfo {
        key,
        name,
        rarity,
        cost,
        blueprint_compat: c[0] == b'B',
        perishable_compat: c[1] == b'P',
        eternal_compat: c[2] == b'E',
        enhancement_gate,
        config,
    }
}

const fn consumable(
    key: &'static str,
    name: &'static str,
    set: ConsumableSet,
    cost: i32,
    config: Config,
) -> ConsumableInfo {
    let hand = hand_named(config, "hand_type");
    ConsumableInfo {
        key,
        name,
        set,
        cost,
        hand,
        config,
    }
}

const fn voucher(
    key: &'static str,
    name: &'static str,
    cost: i32,
    requires: Option<VoucherKind>,
    config: Config,
) -> VoucherInfo {
    VoucherInfo {
        key,
        name,
        cost,
        requires,
        config,
    }
}

const fn back(key: &'static str, name: &'static str, config: Config) -> BackInfo {
    BackInfo { key, name, config }
}

const fn blind(
    key: &'static str,
    name: &'static str,
    dollars: i32,
    mult: f64,
    boss: Option<Boss>,
    debuff: Debuff,
) -> BlindInfo {
    BlindInfo {
        key,
        name,
        dollars,
        mult,
        boss,
        debuff,
    }
}

const fn hand(
    key: &'static str,
    chips: f64,
    mult: f64,
    level_chips: f64,
    level_mult: f64,
    visible: bool,
) -> HandInfo {
    HandInfo {
        key,
        chips,
        mult,
        level_chips,
        level_mult,
        visible,
    }
}

/// The poker hand named by a config value.
pub(crate) const fn hand_named(table: Config, key: &str) -> Option<Hand> {
    if let Some(Str(name)) = config(table, key) {
        let mut i = 0;
        while i < HANDS.len() {
            if same(HANDS[i].key, name) {
                return Some(Hand::ALL[i]);
            }
            i += 1;
        }
    }
    None
}

macro_rules! table {
    ($(#[$doc:meta])* pub enum $Kind:ident, $TABLE:ident: [$Info:ty; $n:literal];
     $($Variant:ident = $info:expr,)*) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        #[repr(u8)]
        pub enum $Kind { $($Variant),* }

        pub const $TABLE: &[$Info; $n] = &[$($info),*];

        impl $Kind {
            pub const ALL: [$Kind; $n] = [$($Kind::$Variant),*];

            pub const fn info(self) -> &'static $Info {
                &$TABLE[self as usize]
            }

            /// Finds an entry by the game's key.
            pub fn from_key(key: &str) -> Option<Self> {
                Self::ALL.into_iter().find(|k| k.info().key == key)
            }
        }
    };
}

table! {
    /// The 150 jokers in collection order.
    pub enum JokerKind, JOKERS: [JokerInfo; 150];
    Joker = joker("j_joker", "Joker", 1, 2, "BPE", None, &[("mult", Num(4.0))]),
    GreedyJoker = joker("j_greedy_joker", "Greedy Joker", 1, 5, "BPE", None, &[("extra.s_mult", Num(3.0)), ("extra.suit", Str("Diamonds"))]),
    LustyJoker = joker("j_lusty_joker", "Lusty Joker", 1, 5, "BPE", None, &[("extra.s_mult", Num(3.0)), ("extra.suit", Str("Hearts"))]),
    WrathfulJoker = joker("j_wrathful_joker", "Wrathful Joker", 1, 5, "BPE", None, &[("extra.s_mult", Num(3.0)), ("extra.suit", Str("Spades"))]),
    GluttonousJoker = joker("j_gluttenous_joker", "Gluttonous Joker", 1, 5, "BPE", None, &[("extra.s_mult", Num(3.0)), ("extra.suit", Str("Clubs"))]),
    JollyJoker = joker("j_jolly", "Jolly Joker", 1, 3, "BPE", None, &[("t_mult", Num(8.0)), ("type", Str("Pair"))]),
    ZanyJoker = joker("j_zany", "Zany Joker", 1, 4, "BPE", None, &[("t_mult", Num(12.0)), ("type", Str("Three of a Kind"))]),
    MadJoker = joker("j_mad", "Mad Joker", 1, 4, "BPE", None, &[("t_mult", Num(10.0)), ("type", Str("Two Pair"))]),
    CrazyJoker = joker("j_crazy", "Crazy Joker", 1, 4, "BPE", None, &[("t_mult", Num(12.0)), ("type", Str("Straight"))]),
    DrollJoker = joker("j_droll", "Droll Joker", 1, 4, "BPE", None, &[("t_mult", Num(10.0)), ("type", Str("Flush"))]),
    SlyJoker = joker("j_sly", "Sly Joker", 1, 3, "BPE", None, &[("t_chips", Num(50.0)), ("type", Str("Pair"))]),
    WilyJoker = joker("j_wily", "Wily Joker", 1, 4, "BPE", None, &[("t_chips", Num(100.0)), ("type", Str("Three of a Kind"))]),
    CleverJoker = joker("j_clever", "Clever Joker", 1, 4, "BPE", None, &[("t_chips", Num(80.0)), ("type", Str("Two Pair"))]),
    DeviousJoker = joker("j_devious", "Devious Joker", 1, 4, "BPE", None, &[("t_chips", Num(100.0)), ("type", Str("Straight"))]),
    CraftyJoker = joker("j_crafty", "Crafty Joker", 1, 4, "BPE", None, &[("t_chips", Num(80.0)), ("type", Str("Flush"))]),
    HalfJoker = joker("j_half", "Half Joker", 1, 5, "BPE", None, &[("extra.mult", Num(20.0)), ("extra.size", Num(3.0))]),
    JokerStencil = joker("j_stencil", "Joker Stencil", 2, 8, "BPE", None, &[]),
    FourFingers = joker("j_four_fingers", "Four Fingers", 2, 7, "-PE", None, &[]),
    Mime = joker("j_mime", "Mime", 2, 5, "BPE", None, &[("extra", Num(1.0))]),
    CreditCard = joker("j_credit_card", "Credit Card", 1, 1, "-PE", None, &[("extra", Num(20.0))]),
    CeremonialDagger = joker("j_ceremonial", "Ceremonial Dagger", 2, 6, "B-E", None, &[("mult", Num(0.0))]),
    Banner = joker("j_banner", "Banner", 1, 5, "BPE", None, &[("extra", Num(30.0))]),
    MysticSummit = joker("j_mystic_summit", "Mystic Summit", 1, 5, "BPE", None, &[("extra.mult", Num(15.0)), ("extra.d_remaining", Num(0.0))]),
    MarbleJoker = joker("j_marble", "Marble Joker", 2, 6, "BPE", None, &[("extra", Num(1.0))]),
    LoyaltyCard = joker("j_loyalty_card", "Loyalty Card", 2, 5, "BPE", None, &[("extra.Xmult", Num(4.0)), ("extra.every", Num(5.0)), ("extra.remaining", Str("5 remaining"))]),
    EightBall = joker("j_8_ball", "8 Ball", 1, 5, "BPE", None, &[("extra", Num(4.0))]),
    Misprint = joker("j_misprint", "Misprint", 1, 4, "BPE", None, &[("extra.max", Num(23.0)), ("extra.min", Num(0.0))]),
    Dusk = joker("j_dusk", "Dusk", 2, 5, "BPE", None, &[("extra", Num(1.0))]),
    RaisedFist = joker("j_raised_fist", "Raised Fist", 1, 5, "BPE", None, &[]),
    ChaosTheClown = joker("j_chaos", "Chaos the Clown", 1, 4, "-PE", None, &[("extra", Num(1.0))]),
    Fibonacci = joker("j_fibonacci", "Fibonacci", 2, 8, "BPE", None, &[("extra", Num(8.0))]),
    SteelJoker = joker("j_steel_joker", "Steel Joker", 2, 7, "BPE", Some(Enhancement::Steel), &[("extra", Num(0.2))]),
    ScaryFace = joker("j_scary_face", "Scary Face", 1, 4, "BPE", None, &[("extra", Num(30.0))]),
    AbstractJoker = joker("j_abstract", "Abstract Joker", 1, 4, "BPE", None, &[("extra", Num(3.0))]),
    DelayedGratification = joker("j_delayed_grat", "Delayed Gratification", 1, 4, "-PE", None, &[("extra", Num(2.0))]),
    Hack = joker("j_hack", "Hack", 2, 6, "BPE", None, &[("extra", Num(1.0))]),
    Pareidolia = joker("j_pareidolia", "Pareidolia", 2, 5, "-PE", None, &[]),
    GrosMichel = joker("j_gros_michel", "Gros Michel", 1, 5, "BP-", None, &[("extra.odds", Num(6.0)), ("extra.mult", Num(15.0))]),
    EvenSteven = joker("j_even_steven", "Even Steven", 1, 4, "BPE", None, &[("extra", Num(4.0))]),
    OddTodd = joker("j_odd_todd", "Odd Todd", 1, 4, "BPE", None, &[("extra", Num(31.0))]),
    Scholar = joker("j_scholar", "Scholar", 1, 4, "BPE", None, &[("extra.mult", Num(4.0)), ("extra.chips", Num(20.0))]),
    BusinessCard = joker("j_business", "Business Card", 1, 4, "BPE", None, &[("extra", Num(2.0))]),
    Supernova = joker("j_supernova", "Supernova", 1, 5, "BPE", None, &[("extra", Num(1.0))]),
    RideTheBus = joker("j_ride_the_bus", "Ride the Bus", 1, 6, "B-E", None, &[("extra", Num(1.0))]),
    SpaceJoker = joker("j_space", "Space Joker", 2, 5, "BPE", None, &[("extra", Num(4.0))]),
    Egg = joker("j_egg", "Egg", 1, 4, "-PE", None, &[("extra", Num(3.0))]),
    Burglar = joker("j_burglar", "Burglar", 2, 6, "BPE", None, &[("extra", Num(3.0))]),
    Blackboard = joker("j_blackboard", "Blackboard", 2, 6, "BPE", None, &[("extra", Num(3.0))]),
    Runner = joker("j_runner", "Runner", 1, 5, "B-E", None, &[("extra.chips", Num(0.0)), ("extra.chip_mod", Num(15.0))]),
    IceCream = joker("j_ice_cream", "Ice Cream", 1, 5, "BP-", None, &[("extra.chips", Num(100.0)), ("extra.chip_mod", Num(5.0))]),
    DNA = joker("j_dna", "DNA", 3, 8, "BPE", None, &[]),
    Splash = joker("j_splash", "Splash", 1, 3, "-PE", None, &[]),
    BlueJoker = joker("j_blue_joker", "Blue Joker", 1, 5, "BPE", None, &[("extra", Num(2.0))]),
    SixthSense = joker("j_sixth_sense", "Sixth Sense", 2, 6, "-PE", None, &[]),
    Constellation = joker("j_constellation", "Constellation", 2, 6, "B-E", None, &[("extra", Num(0.1)), ("Xmult", Num(1.0))]),
    Hiker = joker("j_hiker", "Hiker", 2, 5, "BPE", None, &[("extra", Num(5.0))]),
    FacelessJoker = joker("j_faceless", "Faceless Joker", 1, 4, "BPE", None, &[("extra.dollars", Num(5.0)), ("extra.faces", Num(3.0))]),
    GreenJoker = joker("j_green_joker", "Green Joker", 1, 4, "B-E", None, &[("extra.hand_add", Num(1.0)), ("extra.discard_sub", Num(1.0))]),
    Superposition = joker("j_superposition", "Superposition", 1, 4, "BPE", None, &[]),
    ToDoList = joker("j_todo_list", "To Do List", 1, 4, "BPE", None, &[("extra.dollars", Num(4.0)), ("extra.poker_hand", Str("High Card"))]),
    Cavendish = joker("j_cavendish", "Cavendish", 1, 4, "BP-", None, &[("extra.odds", Num(1000.0)), ("extra.Xmult", Num(3.0))]),
    CardSharp = joker("j_card_sharp", "Card Sharp", 2, 6, "BPE", None, &[("extra.Xmult", Num(3.0))]),
    RedCard = joker("j_red_card", "Red Card", 1, 5, "B-E", None, &[("extra", Num(3.0))]),
    Madness = joker("j_madness", "Madness", 2, 7, "B-E", None, &[("extra", Num(0.5))]),
    SquareJoker = joker("j_square", "Square Joker", 1, 4, "B-E", None, &[("extra.chips", Num(0.0)), ("extra.chip_mod", Num(4.0))]),
    Seance = joker("j_seance", "Seance", 2, 6, "BPE", None, &[("extra.poker_hand", Str("Straight Flush"))]),
    RiffRaff = joker("j_riff_raff", "Riff-raff", 1, 6, "BPE", None, &[("extra", Num(2.0))]),
    Vampire = joker("j_vampire", "Vampire", 2, 7, "B-E", None, &[("extra", Num(0.1)), ("Xmult", Num(1.0))]),
    Shortcut = joker("j_shortcut", "Shortcut", 2, 7, "-PE", None, &[]),
    Hologram = joker("j_hologram", "Hologram", 2, 7, "B-E", None, &[("extra", Num(0.25)), ("Xmult", Num(1.0))]),
    Vagabond = joker("j_vagabond", "Vagabond", 3, 8, "BPE", None, &[("extra", Num(4.0))]),
    Baron = joker("j_baron", "Baron", 3, 8, "BPE", None, &[("extra", Num(1.5))]),
    Cloud9 = joker("j_cloud_9", "Cloud 9", 2, 7, "-PE", None, &[("extra", Num(1.0))]),
    Rocket = joker("j_rocket", "Rocket", 2, 6, "--E", None, &[("extra.dollars", Num(1.0)), ("extra.increase", Num(2.0))]),
    Obelisk = joker("j_obelisk", "Obelisk", 3, 8, "B-E", None, &[("extra", Num(0.2)), ("Xmult", Num(1.0))]),
    MidasMask = joker("j_midas_mask", "Midas Mask", 2, 7, "-PE", None, &[]),
    Luchador = joker("j_luchador", "Luchador", 2, 5, "BP-", None, &[]),
    Photograph = joker("j_photograph", "Photograph", 1, 5, "BPE", None, &[("extra", Num(2.0))]),
    GiftCard = joker("j_gift", "Gift Card", 2, 6, "-PE", None, &[("extra", Num(1.0))]),
    TurtleBean = joker("j_turtle_bean", "Turtle Bean", 2, 6, "-P-", None, &[("extra.h_size", Num(5.0)), ("extra.h_mod", Num(1.0))]),
    Erosion = joker("j_erosion", "Erosion", 2, 6, "BPE", None, &[("extra", Num(4.0))]),
    ReservedParking = joker("j_reserved_parking", "Reserved Parking", 1, 6, "BPE", None, &[("extra.odds", Num(2.0)), ("extra.dollars", Num(1.0))]),
    MailInRebate = joker("j_mail", "Mail-In Rebate", 1, 4, "BPE", None, &[("extra", Num(5.0))]),
    ToTheMoon = joker("j_to_the_moon", "To the Moon", 2, 5, "-PE", None, &[("extra", Num(1.0))]),
    Hallucination = joker("j_hallucination", "Hallucination", 1, 4, "BPE", None, &[("extra", Num(2.0))]),
    FortuneTeller = joker("j_fortune_teller", "Fortune Teller", 1, 6, "BPE", None, &[("extra", Num(1.0))]),
    Juggler = joker("j_juggler", "Juggler", 1, 4, "-PE", None, &[("h_size", Num(1.0))]),
    Drunkard = joker("j_drunkard", "Drunkard", 1, 4, "-PE", None, &[("d_size", Num(1.0))]),
    StoneJoker = joker("j_stone", "Stone Joker", 2, 6, "BPE", Some(Enhancement::Stone), &[("extra", Num(25.0))]),
    GoldenJoker = joker("j_golden", "Golden Joker", 1, 6, "-PE", None, &[("extra", Num(4.0))]),
    LuckyCat = joker("j_lucky_cat", "Lucky Cat", 2, 6, "B-E", Some(Enhancement::Lucky), &[("Xmult", Num(1.0)), ("extra", Num(0.25))]),
    BaseballCard = joker("j_baseball", "Baseball Card", 3, 8, "BPE", None, &[("extra", Num(1.5))]),
    Bull = joker("j_bull", "Bull", 2, 6, "BPE", None, &[("extra", Num(2.0))]),
    DietCola = joker("j_diet_cola", "Diet Cola", 2, 6, "BP-", None, &[]),
    TradingCard = joker("j_trading", "Trading Card", 2, 6, "-PE", None, &[("extra", Num(3.0))]),
    FlashCard = joker("j_flash", "Flash Card", 2, 5, "B-E", None, &[("extra", Num(2.0)), ("mult", Num(0.0))]),
    Popcorn = joker("j_popcorn", "Popcorn", 1, 5, "BP-", None, &[("mult", Num(20.0)), ("extra", Num(4.0))]),
    SpareTrousers = joker("j_trousers", "Spare Trousers", 2, 6, "B-E", None, &[("extra", Num(2.0))]),
    AncientJoker = joker("j_ancient", "Ancient Joker", 3, 8, "BPE", None, &[("extra", Num(1.5))]),
    Ramen = joker("j_ramen", "Ramen", 2, 6, "BP-", None, &[("Xmult", Num(2.0)), ("extra", Num(0.01))]),
    WalkieTalkie = joker("j_walkie_talkie", "Walkie Talkie", 1, 4, "BPE", None, &[("extra.chips", Num(10.0)), ("extra.mult", Num(4.0))]),
    Seltzer = joker("j_selzer", "Seltzer", 2, 6, "BP-", None, &[("extra", Num(10.0))]),
    Castle = joker("j_castle", "Castle", 2, 6, "B-E", None, &[("extra.chips", Num(0.0)), ("extra.chip_mod", Num(3.0))]),
    SmileyFace = joker("j_smiley", "Smiley Face", 1, 4, "BPE", None, &[("extra", Num(5.0))]),
    Campfire = joker("j_campfire", "Campfire", 3, 9, "BPE", None, &[("extra", Num(0.25))]),
    GoldenTicket = joker("j_ticket", "Golden Ticket", 1, 5, "BPE", Some(Enhancement::Gold), &[("extra", Num(4.0))]),
    MrBones = joker("j_mr_bones", "Mr. Bones", 2, 5, "-P-", None, &[]),
    Acrobat = joker("j_acrobat", "Acrobat", 2, 6, "BPE", None, &[("extra", Num(3.0))]),
    SockAndBuskin = joker("j_sock_and_buskin", "Sock and Buskin", 2, 6, "BPE", None, &[("extra", Num(1.0))]),
    Swashbuckler = joker("j_swashbuckler", "Swashbuckler", 1, 4, "BPE", None, &[("mult", Num(1.0))]),
    Troubadour = joker("j_troubadour", "Troubadour", 2, 6, "-PE", None, &[("extra.h_size", Num(2.0)), ("extra.h_plays", Num(-1.0))]),
    Certificate = joker("j_certificate", "Certificate", 2, 6, "BPE", None, &[]),
    SmearedJoker = joker("j_smeared", "Smeared Joker", 2, 7, "-PE", None, &[]),
    Throwback = joker("j_throwback", "Throwback", 2, 6, "BPE", None, &[("extra", Num(0.25))]),
    HangingChad = joker("j_hanging_chad", "Hanging Chad", 1, 4, "BPE", None, &[("extra", Num(2.0))]),
    RoughGem = joker("j_rough_gem", "Rough Gem", 2, 7, "BPE", None, &[("extra", Num(1.0))]),
    Bloodstone = joker("j_bloodstone", "Bloodstone", 2, 7, "BPE", None, &[("extra.odds", Num(2.0)), ("extra.Xmult", Num(1.5))]),
    Arrowhead = joker("j_arrowhead", "Arrowhead", 2, 7, "BPE", None, &[("extra", Num(50.0))]),
    OnyxAgate = joker("j_onyx_agate", "Onyx Agate", 2, 7, "BPE", None, &[("extra", Num(7.0))]),
    GlassJoker = joker("j_glass", "Glass Joker", 2, 6, "B-E", Some(Enhancement::Glass), &[("extra", Num(0.75)), ("Xmult", Num(1.0))]),
    Showman = joker("j_ring_master", "Showman", 2, 5, "-PE", None, &[]),
    FlowerPot = joker("j_flower_pot", "Flower Pot", 2, 6, "BPE", None, &[("extra", Num(3.0))]),
    Blueprint = joker("j_blueprint", "Blueprint", 3, 10, "BPE", None, &[]),
    WeeJoker = joker("j_wee", "Wee Joker", 3, 8, "B-E", None, &[("extra.chips", Num(0.0)), ("extra.chip_mod", Num(8.0))]),
    MerryAndy = joker("j_merry_andy", "Merry Andy", 2, 7, "-PE", None, &[("d_size", Num(3.0)), ("h_size", Num(-1.0))]),
    OopsAllSixes = joker("j_oops", "Oops! All 6s", 2, 4, "-PE", None, &[]),
    TheIdol = joker("j_idol", "The Idol", 2, 6, "BPE", None, &[("extra", Num(2.0))]),
    SeeingDouble = joker("j_seeing_double", "Seeing Double", 2, 6, "BPE", None, &[("extra", Num(2.0))]),
    Matador = joker("j_matador", "Matador", 2, 7, "BPE", None, &[("extra", Num(8.0))]),
    HitTheRoad = joker("j_hit_the_road", "Hit the Road", 3, 8, "BPE", None, &[("extra", Num(0.5))]),
    TheDuo = joker("j_duo", "The Duo", 3, 8, "BPE", None, &[("Xmult", Num(2.0)), ("type", Str("Pair"))]),
    TheTrio = joker("j_trio", "The Trio", 3, 8, "BPE", None, &[("Xmult", Num(3.0)), ("type", Str("Three of a Kind"))]),
    TheFamily = joker("j_family", "The Family", 3, 8, "BPE", None, &[("Xmult", Num(4.0)), ("type", Str("Four of a Kind"))]),
    TheOrder = joker("j_order", "The Order", 3, 8, "BPE", None, &[("Xmult", Num(3.0)), ("type", Str("Straight"))]),
    TheTribe = joker("j_tribe", "The Tribe", 3, 8, "BPE", None, &[("Xmult", Num(2.0)), ("type", Str("Flush"))]),
    Stuntman = joker("j_stuntman", "Stuntman", 3, 7, "BPE", None, &[("extra.h_size", Num(2.0)), ("extra.chip_mod", Num(250.0))]),
    InvisibleJoker = joker("j_invisible", "Invisible Joker", 3, 8, "-P-", None, &[("extra", Num(2.0))]),
    Brainstorm = joker("j_brainstorm", "Brainstorm", 3, 10, "BPE", None, &[]),
    Satellite = joker("j_satellite", "Satellite", 2, 6, "-PE", None, &[("extra", Num(1.0))]),
    ShootTheMoon = joker("j_shoot_the_moon", "Shoot the Moon", 1, 5, "BPE", None, &[("extra", Num(13.0))]),
    DriversLicense = joker("j_drivers_license", "Driver's License", 3, 7, "BPE", None, &[("extra", Num(3.0))]),
    Cartomancer = joker("j_cartomancer", "Cartomancer", 2, 6, "BPE", None, &[]),
    Astronomer = joker("j_astronomer", "Astronomer", 2, 8, "-PE", None, &[]),
    BurntJoker = joker("j_burnt", "Burnt Joker", 3, 8, "BPE", None, &[("h_size", Num(0.0)), ("extra", Num(4.0))]),
    Bootstraps = joker("j_bootstraps", "Bootstraps", 2, 7, "BPE", None, &[("extra.mult", Num(2.0)), ("extra.dollars", Num(5.0))]),
    Caino = joker("j_caino", "Caino", 4, 20, "BPE", None, &[("extra", Num(1.0))]),
    Triboulet = joker("j_triboulet", "Triboulet", 4, 20, "BPE", None, &[("extra", Num(2.0))]),
    Yorick = joker("j_yorick", "Yorick", 4, 20, "BPE", None, &[("extra.xmult", Num(1.0)), ("extra.discards", Num(23.0))]),
    Chicot = joker("j_chicot", "Chicot", 4, 20, "-PE", None, &[]),
    Perkeo = joker("j_perkeo", "Perkeo", 4, 20, "BPE", None, &[]),
}

table! {
    /// Tarots, planets and spectral cards, each set in collection order.
    pub enum ConsumableKind, CONSUMABLES: [ConsumableInfo; 52];
    TheFool = consumable("c_fool", "The Fool", ConsumableSet::Tarot, 3, &[]),
    TheMagician = consumable("c_magician", "The Magician", ConsumableSet::Tarot, 3, &[("mod_conv", Str("m_lucky")), ("max_highlighted", Num(2.0))]),
    TheHighPriestess = consumable("c_high_priestess", "The High Priestess", ConsumableSet::Tarot, 3, &[("planets", Num(2.0))]),
    TheEmpress = consumable("c_empress", "The Empress", ConsumableSet::Tarot, 3, &[("mod_conv", Str("m_mult")), ("max_highlighted", Num(2.0))]),
    TheEmperor = consumable("c_emperor", "The Emperor", ConsumableSet::Tarot, 3, &[("tarots", Num(2.0))]),
    TheHierophant = consumable("c_heirophant", "The Hierophant", ConsumableSet::Tarot, 3, &[("mod_conv", Str("m_bonus")), ("max_highlighted", Num(2.0))]),
    TheLovers = consumable("c_lovers", "The Lovers", ConsumableSet::Tarot, 3, &[("mod_conv", Str("m_wild")), ("max_highlighted", Num(1.0))]),
    TheChariot = consumable("c_chariot", "The Chariot", ConsumableSet::Tarot, 3, &[("mod_conv", Str("m_steel")), ("max_highlighted", Num(1.0))]),
    Justice = consumable("c_justice", "Justice", ConsumableSet::Tarot, 3, &[("mod_conv", Str("m_glass")), ("max_highlighted", Num(1.0))]),
    TheHermit = consumable("c_hermit", "The Hermit", ConsumableSet::Tarot, 3, &[("extra", Num(20.0))]),
    TheWheelOfFortune = consumable("c_wheel_of_fortune", "The Wheel of Fortune", ConsumableSet::Tarot, 3, &[("extra", Num(4.0))]),
    Strength = consumable("c_strength", "Strength", ConsumableSet::Tarot, 3, &[("mod_conv", Str("up_rank")), ("max_highlighted", Num(2.0))]),
    TheHangedMan = consumable("c_hanged_man", "The Hanged Man", ConsumableSet::Tarot, 3, &[("remove_card", Bool(true)), ("max_highlighted", Num(2.0))]),
    Death = consumable("c_death", "Death", ConsumableSet::Tarot, 3, &[("mod_conv", Str("card")), ("max_highlighted", Num(2.0)), ("min_highlighted", Num(2.0))]),
    Temperance = consumable("c_temperance", "Temperance", ConsumableSet::Tarot, 3, &[("extra", Num(50.0))]),
    TheDevil = consumable("c_devil", "The Devil", ConsumableSet::Tarot, 3, &[("mod_conv", Str("m_gold")), ("max_highlighted", Num(1.0))]),
    TheTower = consumable("c_tower", "The Tower", ConsumableSet::Tarot, 3, &[("mod_conv", Str("m_stone")), ("max_highlighted", Num(1.0))]),
    TheStar = consumable("c_star", "The Star", ConsumableSet::Tarot, 3, &[("suit_conv", Str("Diamonds")), ("max_highlighted", Num(3.0))]),
    TheMoon = consumable("c_moon", "The Moon", ConsumableSet::Tarot, 3, &[("suit_conv", Str("Clubs")), ("max_highlighted", Num(3.0))]),
    TheSun = consumable("c_sun", "The Sun", ConsumableSet::Tarot, 3, &[("suit_conv", Str("Hearts")), ("max_highlighted", Num(3.0))]),
    Judgement = consumable("c_judgement", "Judgement", ConsumableSet::Tarot, 3, &[]),
    TheWorld = consumable("c_world", "The World", ConsumableSet::Tarot, 3, &[("suit_conv", Str("Spades")), ("max_highlighted", Num(3.0))]),
    Mercury = consumable("c_mercury", "Mercury", ConsumableSet::Planet, 3, &[("hand_type", Str("Pair"))]),
    Venus = consumable("c_venus", "Venus", ConsumableSet::Planet, 3, &[("hand_type", Str("Three of a Kind"))]),
    Earth = consumable("c_earth", "Earth", ConsumableSet::Planet, 3, &[("hand_type", Str("Full House"))]),
    Mars = consumable("c_mars", "Mars", ConsumableSet::Planet, 3, &[("hand_type", Str("Four of a Kind"))]),
    Jupiter = consumable("c_jupiter", "Jupiter", ConsumableSet::Planet, 3, &[("hand_type", Str("Flush"))]),
    Saturn = consumable("c_saturn", "Saturn", ConsumableSet::Planet, 3, &[("hand_type", Str("Straight"))]),
    Uranus = consumable("c_uranus", "Uranus", ConsumableSet::Planet, 3, &[("hand_type", Str("Two Pair"))]),
    Neptune = consumable("c_neptune", "Neptune", ConsumableSet::Planet, 3, &[("hand_type", Str("Straight Flush"))]),
    Pluto = consumable("c_pluto", "Pluto", ConsumableSet::Planet, 3, &[("hand_type", Str("High Card"))]),
    PlanetX = consumable("c_planet_x", "Planet X", ConsumableSet::Planet, 3, &[("hand_type", Str("Five of a Kind")), ("softlock", Bool(true))]),
    Ceres = consumable("c_ceres", "Ceres", ConsumableSet::Planet, 3, &[("hand_type", Str("Flush House")), ("softlock", Bool(true))]),
    Eris = consumable("c_eris", "Eris", ConsumableSet::Planet, 3, &[("hand_type", Str("Flush Five")), ("softlock", Bool(true))]),
    Familiar = consumable("c_familiar", "Familiar", ConsumableSet::Spectral, 4, &[("remove_card", Bool(true)), ("extra", Num(3.0))]),
    Grim = consumable("c_grim", "Grim", ConsumableSet::Spectral, 4, &[("remove_card", Bool(true)), ("extra", Num(2.0))]),
    Incantation = consumable("c_incantation", "Incantation", ConsumableSet::Spectral, 4, &[("remove_card", Bool(true)), ("extra", Num(4.0))]),
    Talisman = consumable("c_talisman", "Talisman", ConsumableSet::Spectral, 4, &[("extra", Str("Gold")), ("max_highlighted", Num(1.0))]),
    Aura = consumable("c_aura", "Aura", ConsumableSet::Spectral, 4, &[]),
    Wraith = consumable("c_wraith", "Wraith", ConsumableSet::Spectral, 4, &[]),
    Sigil = consumable("c_sigil", "Sigil", ConsumableSet::Spectral, 4, &[]),
    Ouija = consumable("c_ouija", "Ouija", ConsumableSet::Spectral, 4, &[]),
    Ectoplasm = consumable("c_ectoplasm", "Ectoplasm", ConsumableSet::Spectral, 4, &[]),
    Immolate = consumable("c_immolate", "Immolate", ConsumableSet::Spectral, 4, &[("remove_card", Bool(true)), ("extra.destroy", Num(5.0)), ("extra.dollars", Num(20.0))]),
    Ankh = consumable("c_ankh", "Ankh", ConsumableSet::Spectral, 4, &[("extra", Num(2.0))]),
    DejaVu = consumable("c_deja_vu", "Deja Vu", ConsumableSet::Spectral, 4, &[("extra", Str("Red")), ("max_highlighted", Num(1.0))]),
    Hex = consumable("c_hex", "Hex", ConsumableSet::Spectral, 4, &[("extra", Num(2.0))]),
    Trance = consumable("c_trance", "Trance", ConsumableSet::Spectral, 4, &[("extra", Str("Blue")), ("max_highlighted", Num(1.0))]),
    Medium = consumable("c_medium", "Medium", ConsumableSet::Spectral, 4, &[("extra", Str("Purple")), ("max_highlighted", Num(1.0))]),
    Cryptid = consumable("c_cryptid", "Cryptid", ConsumableSet::Spectral, 4, &[("extra", Num(2.0)), ("max_highlighted", Num(1.0))]),
    TheSoul = consumable("c_soul", "The Soul", ConsumableSet::Spectral, 4, &[]),
    BlackHole = consumable("c_black_hole", "Black Hole", ConsumableSet::Spectral, 4, &[]),
}

table! {
    /// Vouchers in collection order: every base voucher is followed by its upgrade.
    pub enum VoucherKind, VOUCHERS: [VoucherInfo; 32];
    Overstock = voucher("v_overstock_norm", "Overstock", 10, None, &[]),
    OverstockPlus = voucher("v_overstock_plus", "Overstock Plus", 10, Some(VoucherKind::Overstock), &[]),
    ClearanceSale = voucher("v_clearance_sale", "Clearance Sale", 10, None, &[("extra", Num(25.0))]),
    Liquidation = voucher("v_liquidation", "Liquidation", 10, Some(VoucherKind::ClearanceSale), &[("extra", Num(50.0))]),
    Hone = voucher("v_hone", "Hone", 10, None, &[("extra", Num(2.0))]),
    GlowUp = voucher("v_glow_up", "Glow Up", 10, Some(VoucherKind::Hone), &[("extra", Num(4.0))]),
    RerollSurplus = voucher("v_reroll_surplus", "Reroll Surplus", 10, None, &[("extra", Num(2.0))]),
    RerollGlut = voucher("v_reroll_glut", "Reroll Glut", 10, Some(VoucherKind::RerollSurplus), &[("extra", Num(2.0))]),
    CrystalBall = voucher("v_crystal_ball", "Crystal Ball", 10, None, &[("extra", Num(3.0))]),
    OmenGlobe = voucher("v_omen_globe", "Omen Globe", 10, Some(VoucherKind::CrystalBall), &[("extra", Num(4.0))]),
    Telescope = voucher("v_telescope", "Telescope", 10, None, &[("extra", Num(3.0))]),
    Observatory = voucher("v_observatory", "Observatory", 10, Some(VoucherKind::Telescope), &[("extra", Num(1.5))]),
    Grabber = voucher("v_grabber", "Grabber", 10, None, &[("extra", Num(1.0))]),
    NachoTong = voucher("v_nacho_tong", "Nacho Tong", 10, Some(VoucherKind::Grabber), &[("extra", Num(1.0))]),
    Wasteful = voucher("v_wasteful", "Wasteful", 10, None, &[("extra", Num(1.0))]),
    Recyclomancy = voucher("v_recyclomancy", "Recyclomancy", 10, Some(VoucherKind::Wasteful), &[("extra", Num(1.0))]),
    TarotMerchant = voucher("v_tarot_merchant", "Tarot Merchant", 10, None, &[("extra", Num(2.4)), ("extra_disp", Num(2.0))]),
    TarotTycoon = voucher("v_tarot_tycoon", "Tarot Tycoon", 10, Some(VoucherKind::TarotMerchant), &[("extra", Num(8.0)), ("extra_disp", Num(4.0))]),
    PlanetMerchant = voucher("v_planet_merchant", "Planet Merchant", 10, None, &[("extra", Num(2.4)), ("extra_disp", Num(2.0))]),
    PlanetTycoon = voucher("v_planet_tycoon", "Planet Tycoon", 10, Some(VoucherKind::PlanetMerchant), &[("extra", Num(8.0)), ("extra_disp", Num(4.0))]),
    SeedMoney = voucher("v_seed_money", "Seed Money", 10, None, &[("extra", Num(50.0))]),
    MoneyTree = voucher("v_money_tree", "Money Tree", 10, Some(VoucherKind::SeedMoney), &[("extra", Num(100.0))]),
    Blank = voucher("v_blank", "Blank", 10, None, &[("extra", Num(5.0))]),
    Antimatter = voucher("v_antimatter", "Antimatter", 10, Some(VoucherKind::Blank), &[("extra", Num(15.0))]),
    MagicTrick = voucher("v_magic_trick", "Magic Trick", 10, None, &[("extra", Num(4.0))]),
    Illusion = voucher("v_illusion", "Illusion", 10, Some(VoucherKind::MagicTrick), &[("extra", Num(4.0))]),
    Hieroglyph = voucher("v_hieroglyph", "Hieroglyph", 10, None, &[("extra", Num(1.0))]),
    Petroglyph = voucher("v_petroglyph", "Petroglyph", 10, Some(VoucherKind::Hieroglyph), &[("extra", Num(1.0))]),
    DirectorsCut = voucher("v_directors_cut", "Director's Cut", 10, None, &[("extra", Num(10.0))]),
    Retcon = voucher("v_retcon", "Retcon", 10, Some(VoucherKind::DirectorsCut), &[("extra", Num(10.0))]),
    PaintBrush = voucher("v_paint_brush", "Paint Brush", 10, None, &[("extra", Num(1.0))]),
    Palette = voucher("v_palette", "Palette", 10, Some(VoucherKind::PaintBrush), &[("extra", Num(1.0))]),
}

table! {
    /// Decks in collection order.
    pub enum BackKind, BACKS: [BackInfo; 16];
    Red = back("b_red", "Red Deck", &[("discards", Num(1.0))]),
    Blue = back("b_blue", "Blue Deck", &[("hands", Num(1.0))]),
    Yellow = back("b_yellow", "Yellow Deck", &[("dollars", Num(10.0))]),
    Green = back("b_green", "Green Deck", &[("extra_hand_bonus", Num(2.0)), ("extra_discard_bonus", Num(1.0)), ("no_interest", Bool(true))]),
    Black = back("b_black", "Black Deck", &[("hands", Num(-1.0)), ("joker_slot", Num(1.0))]),
    Magic = back("b_magic", "Magic Deck", &[("voucher", Str("v_crystal_ball")), ("consumables.1", Str("c_fool")), ("consumables.2", Str("c_fool"))]),
    Nebula = back("b_nebula", "Nebula Deck", &[("voucher", Str("v_telescope")), ("consumable_slot", Num(-1.0))]),
    Ghost = back("b_ghost", "Ghost Deck", &[("spectral_rate", Num(2.0)), ("consumables.1", Str("c_hex"))]),
    Abandoned = back("b_abandoned", "Abandoned Deck", &[("remove_faces", Bool(true))]),
    Checkered = back("b_checkered", "Checkered Deck", &[]),
    Zodiac = back("b_zodiac", "Zodiac Deck", &[("vouchers.1", Str("v_tarot_merchant")), ("vouchers.2", Str("v_planet_merchant")), ("vouchers.3", Str("v_overstock_norm"))]),
    Painted = back("b_painted", "Painted Deck", &[("hand_size", Num(2.0)), ("joker_slot", Num(-1.0))]),
    Anaglyph = back("b_anaglyph", "Anaglyph Deck", &[]),
    Plasma = back("b_plasma", "Plasma Deck", &[("ante_scaling", Num(2.0))]),
    Erratic = back("b_erratic", "Erratic Deck", &[("randomize_rank_suit", Bool(true))]),
    Challenge = back("b_challenge", "Challenge Deck", &[]),
}

table! {
    /// Blinds in the order of the collection.
    pub enum BlindKind, BLINDS: [BlindInfo; 30];
    SmallBlind = blind("bl_small", "Small Blind", 3, 1.0, None, Debuff::None),
    BigBlind = blind("bl_big", "Big Blind", 4, 1.5, None, Debuff::None),
    TheHook = blind("bl_hook", "The Hook", 5, 2.0, Some(Boss { min_ante: 1, max_ante: 10, showdown: false }), Debuff::None),
    TheOx = blind("bl_ox", "The Ox", 5, 2.0, Some(Boss { min_ante: 6, max_ante: 10, showdown: false }), Debuff::None),
    TheHouse = blind("bl_house", "The House", 5, 2.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    TheWall = blind("bl_wall", "The Wall", 5, 4.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    TheWheel = blind("bl_wheel", "The Wheel", 5, 2.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    TheArm = blind("bl_arm", "The Arm", 5, 2.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    TheClub = blind("bl_club", "The Club", 5, 2.0, Some(Boss { min_ante: 1, max_ante: 10, showdown: false }), Debuff::Suit(Suit::Clubs)),
    TheFish = blind("bl_fish", "The Fish", 5, 2.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    ThePsychic = blind("bl_psychic", "The Psychic", 5, 2.0, Some(Boss { min_ante: 1, max_ante: 10, showdown: false }), Debuff::MinCards(5)),
    TheGoad = blind("bl_goad", "The Goad", 5, 2.0, Some(Boss { min_ante: 1, max_ante: 10, showdown: false }), Debuff::Suit(Suit::Spades)),
    TheWater = blind("bl_water", "The Water", 5, 2.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    TheWindow = blind("bl_window", "The Window", 5, 2.0, Some(Boss { min_ante: 1, max_ante: 10, showdown: false }), Debuff::Suit(Suit::Diamonds)),
    TheManacle = blind("bl_manacle", "The Manacle", 5, 2.0, Some(Boss { min_ante: 1, max_ante: 10, showdown: false }), Debuff::None),
    TheEye = blind("bl_eye", "The Eye", 5, 2.0, Some(Boss { min_ante: 3, max_ante: 10, showdown: false }), Debuff::None),
    TheMouth = blind("bl_mouth", "The Mouth", 5, 2.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    ThePlant = blind("bl_plant", "The Plant", 5, 2.0, Some(Boss { min_ante: 4, max_ante: 10, showdown: false }), Debuff::Face),
    TheSerpent = blind("bl_serpent", "The Serpent", 5, 2.0, Some(Boss { min_ante: 5, max_ante: 10, showdown: false }), Debuff::None),
    ThePillar = blind("bl_pillar", "The Pillar", 5, 2.0, Some(Boss { min_ante: 1, max_ante: 10, showdown: false }), Debuff::None),
    TheNeedle = blind("bl_needle", "The Needle", 5, 1.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    TheHead = blind("bl_head", "The Head", 5, 2.0, Some(Boss { min_ante: 1, max_ante: 10, showdown: false }), Debuff::Suit(Suit::Hearts)),
    TheTooth = blind("bl_tooth", "The Tooth", 5, 2.0, Some(Boss { min_ante: 3, max_ante: 10, showdown: false }), Debuff::None),
    TheFlint = blind("bl_flint", "The Flint", 5, 2.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    TheMark = blind("bl_mark", "The Mark", 5, 2.0, Some(Boss { min_ante: 2, max_ante: 10, showdown: false }), Debuff::None),
    AmberAcorn = blind("bl_final_acorn", "Amber Acorn", 8, 2.0, Some(Boss { min_ante: 10, max_ante: 10, showdown: true }), Debuff::None),
    VerdantLeaf = blind("bl_final_leaf", "Verdant Leaf", 8, 2.0, Some(Boss { min_ante: 10, max_ante: 10, showdown: true }), Debuff::None),
    VioletVessel = blind("bl_final_vessel", "Violet Vessel", 8, 6.0, Some(Boss { min_ante: 10, max_ante: 10, showdown: true }), Debuff::None),
    CrimsonHeart = blind("bl_final_heart", "Crimson Heart", 8, 2.0, Some(Boss { min_ante: 10, max_ante: 10, showdown: true }), Debuff::None),
    CeruleanBell = blind("bl_final_bell", "Cerulean Bell", 8, 2.0, Some(Boss { min_ante: 10, max_ante: 10, showdown: true }), Debuff::None),
}

table! {
    /// Poker hands, best first.
    pub enum Hand, HANDS: [HandInfo; 12];
    FlushFive = hand("Flush Five", 160.0, 16.0, 50.0, 3.0, false),
    FlushHouse = hand("Flush House", 140.0, 14.0, 40.0, 4.0, false),
    FiveOfAKind = hand("Five of a Kind", 120.0, 12.0, 35.0, 3.0, false),
    StraightFlush = hand("Straight Flush", 100.0, 8.0, 40.0, 4.0, true),
    FourOfAKind = hand("Four of a Kind", 60.0, 7.0, 30.0, 3.0, true),
    FullHouse = hand("Full House", 40.0, 4.0, 25.0, 2.0, true),
    Flush = hand("Flush", 35.0, 4.0, 15.0, 2.0, true),
    Straight = hand("Straight", 30.0, 4.0, 30.0, 3.0, true),
    ThreeOfAKind = hand("Three of a Kind", 30.0, 3.0, 20.0, 2.0, true),
    TwoPair = hand("Two Pair", 20.0, 2.0, 20.0, 1.0, true),
    Pair = hand("Pair", 10.0, 2.0, 15.0, 1.0, true),
    HighCard = hand("High Card", 5.0, 1.0, 10.0, 1.0, true),
}

table! {
    /// Skip tags in collection order.
    pub enum TagKind, TAGS: [TagInfo; 24];
    Uncommon = tag("tag_uncommon", "Uncommon Tag", 0, None, &[("type", Str("store_joker_create"))]),
    Rare = tag("tag_rare", "Rare Tag", 0, Some("j_blueprint"), &[("type", Str("store_joker_create")), ("odds", Num(3.0))]),
    Negative = tag("tag_negative", "Negative Tag", 2, Some("e_negative"), &[("type", Str("store_joker_modify")), ("edition", Str("negative")), ("odds", Num(5.0))]),
    Foil = tag("tag_foil", "Foil Tag", 0, Some("e_foil"), &[("type", Str("store_joker_modify")), ("edition", Str("foil")), ("odds", Num(2.0))]),
    Holographic = tag("tag_holo", "Holographic Tag", 0, Some("e_holo"), &[("type", Str("store_joker_modify")), ("edition", Str("holo")), ("odds", Num(3.0))]),
    Polychrome = tag("tag_polychrome", "Polychrome Tag", 0, Some("e_polychrome"), &[("type", Str("store_joker_modify")), ("edition", Str("polychrome")), ("odds", Num(4.0))]),
    Investment = tag("tag_investment", "Investment Tag", 0, None, &[("type", Str("eval")), ("dollars", Num(25.0))]),
    Voucher = tag("tag_voucher", "Voucher Tag", 0, None, &[("type", Str("voucher_add"))]),
    Boss = tag("tag_boss", "Boss Tag", 0, None, &[("type", Str("new_blind_choice"))]),
    Standard = tag("tag_standard", "Standard Tag", 2, None, &[("type", Str("new_blind_choice"))]),
    Charm = tag("tag_charm", "Charm Tag", 0, None, &[("type", Str("new_blind_choice"))]),
    Meteor = tag("tag_meteor", "Meteor Tag", 2, None, &[("type", Str("new_blind_choice"))]),
    Buffoon = tag("tag_buffoon", "Buffoon Tag", 2, None, &[("type", Str("new_blind_choice"))]),
    Handy = tag("tag_handy", "Handy Tag", 2, None, &[("type", Str("immediate")), ("dollars_per_hand", Num(1.0))]),
    Garbage = tag("tag_garbage", "Garbage Tag", 2, None, &[("type", Str("immediate")), ("dollars_per_discard", Num(1.0))]),
    Ethereal = tag("tag_ethereal", "Ethereal Tag", 2, None, &[("type", Str("new_blind_choice"))]),
    Coupon = tag("tag_coupon", "Coupon Tag", 0, None, &[("type", Str("shop_final_pass"))]),
    Double = tag("tag_double", "Double Tag", 0, None, &[("type", Str("tag_add"))]),
    Juggle = tag("tag_juggle", "Juggle Tag", 0, None, &[("type", Str("round_start_bonus")), ("h_size", Num(3.0))]),
    D6 = tag("tag_d_six", "D6 Tag", 0, None, &[("type", Str("shop_start"))]),
    TopUp = tag("tag_top_up", "Top-up Tag", 2, None, &[("type", Str("immediate")), ("spawn_jokers", Num(2.0))]),
    Skip = tag("tag_skip", "Skip Tag", 0, None, &[("type", Str("immediate")), ("skip_bonus", Num(5.0))]),
    Orbital = tag("tag_orbital", "Orbital Tag", 2, None, &[("type", Str("immediate")), ("levels", Num(3.0))]),
    Economy = tag("tag_economy", "Economy Tag", 0, None, &[("type", Str("immediate")), ("max", Num(40.0))]),
}

table! {
    /// Booster packs in the order in which the shop draws them.
    pub enum PackKind, PACKS: [PackInfo; 32];
    ArcanaNormal1 = pack("p_arcana_normal_1", "Arcana Pack", PackSet::Arcana, 4, 1.0, 3, 1),
    ArcanaNormal2 = pack("p_arcana_normal_2", "Arcana Pack", PackSet::Arcana, 4, 1.0, 3, 1),
    ArcanaNormal3 = pack("p_arcana_normal_3", "Arcana Pack", PackSet::Arcana, 4, 1.0, 3, 1),
    ArcanaNormal4 = pack("p_arcana_normal_4", "Arcana Pack", PackSet::Arcana, 4, 1.0, 3, 1),
    ArcanaJumbo1 = pack("p_arcana_jumbo_1", "Jumbo Arcana Pack", PackSet::Arcana, 6, 1.0, 5, 1),
    ArcanaJumbo2 = pack("p_arcana_jumbo_2", "Jumbo Arcana Pack", PackSet::Arcana, 6, 1.0, 5, 1),
    ArcanaMega1 = pack("p_arcana_mega_1", "Mega Arcana Pack", PackSet::Arcana, 8, 0.25, 5, 2),
    ArcanaMega2 = pack("p_arcana_mega_2", "Mega Arcana Pack", PackSet::Arcana, 8, 0.25, 5, 2),
    CelestialNormal1 = pack("p_celestial_normal_1", "Celestial Pack", PackSet::Celestial, 4, 1.0, 3, 1),
    CelestialNormal2 = pack("p_celestial_normal_2", "Celestial Pack", PackSet::Celestial, 4, 1.0, 3, 1),
    CelestialNormal3 = pack("p_celestial_normal_3", "Celestial Pack", PackSet::Celestial, 4, 1.0, 3, 1),
    CelestialNormal4 = pack("p_celestial_normal_4", "Celestial Pack", PackSet::Celestial, 4, 1.0, 3, 1),
    CelestialJumbo1 = pack("p_celestial_jumbo_1", "Jumbo Celestial Pack", PackSet::Celestial, 6, 1.0, 5, 1),
    CelestialJumbo2 = pack("p_celestial_jumbo_2", "Jumbo Celestial Pack", PackSet::Celestial, 6, 1.0, 5, 1),
    CelestialMega1 = pack("p_celestial_mega_1", "Mega Celestial Pack", PackSet::Celestial, 8, 0.25, 5, 2),
    CelestialMega2 = pack("p_celestial_mega_2", "Mega Celestial Pack", PackSet::Celestial, 8, 0.25, 5, 2),
    StandardNormal1 = pack("p_standard_normal_1", "Standard Pack", PackSet::Standard, 4, 1.0, 3, 1),
    StandardNormal2 = pack("p_standard_normal_2", "Standard Pack", PackSet::Standard, 4, 1.0, 3, 1),
    StandardNormal3 = pack("p_standard_normal_3", "Standard Pack", PackSet::Standard, 4, 1.0, 3, 1),
    StandardNormal4 = pack("p_standard_normal_4", "Standard Pack", PackSet::Standard, 4, 1.0, 3, 1),
    StandardJumbo1 = pack("p_standard_jumbo_1", "Jumbo Standard Pack", PackSet::Standard, 6, 1.0, 5, 1),
    StandardJumbo2 = pack("p_standard_jumbo_2", "Jumbo Standard Pack", PackSet::Standard, 6, 1.0, 5, 1),
    StandardMega1 = pack("p_standard_mega_1", "Mega Standard Pack", PackSet::Standard, 8, 0.25, 5, 2),
    StandardMega2 = pack("p_standard_mega_2", "Mega Standard Pack", PackSet::Standard, 8, 0.25, 5, 2),
    BuffoonNormal1 = pack("p_buffoon_normal_1", "Buffoon Pack", PackSet::Buffoon, 4, 0.6, 2, 1),
    BuffoonNormal2 = pack("p_buffoon_normal_2", "Buffoon Pack", PackSet::Buffoon, 4, 0.6, 2, 1),
    BuffoonJumbo1 = pack("p_buffoon_jumbo_1", "Jumbo Buffoon Pack", PackSet::Buffoon, 6, 0.6, 4, 1),
    BuffoonMega1 = pack("p_buffoon_mega_1", "Mega Buffoon Pack", PackSet::Buffoon, 8, 0.15, 4, 2),
    SpectralNormal1 = pack("p_spectral_normal_1", "Spectral Pack", PackSet::Spectral, 4, 0.3, 2, 1),
    SpectralNormal2 = pack("p_spectral_normal_2", "Spectral Pack", PackSet::Spectral, 4, 0.3, 2, 1),
    SpectralJumbo1 = pack("p_spectral_jumbo_1", "Jumbo Spectral Pack", PackSet::Spectral, 6, 0.3, 4, 1),
    SpectralMega1 = pack("p_spectral_mega_1", "Mega Spectral Pack", PackSet::Spectral, 8, 0.07, 4, 2),
}
