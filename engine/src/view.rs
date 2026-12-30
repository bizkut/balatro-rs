use balatro_exact::{
    Action, BlindState, Blinds, Card, Cards, Consumable, ConsumableKind, Item, Joker, Offer,
    PackKind, PackOffer, PackSet, Phase, Run, RunState, Slot, Tag, VoucherOffer,
};

/// What a player sees of a run, and everything the engine gets. It has no seed, no random number streams, no order
/// of the deck, and does not tell which cards lie face down: those are mixed with the deck, sorted by their age.
#[derive(Clone, PartialEq, Debug)]
pub struct View {
    phase: Phase,
    state: RunState,
    hand: Vec<Option<Card>>,
    forced: Cards,
    unseen: Vec<Card>,
    deck_size: usize,
    all: Vec<Card>,
    items: Vec<Offer>,
    vouchers: Vec<VoucherOffer>,
    packs: Vec<PackOffer>,
    pack: Vec<Offer>,
    boss_chips: f64,
    blind_chips: f64,
    ectoplasm_cost: i32,
    open_hand: bool,
    usable: Vec<bool>,
    items_usable: Vec<bool>,
    pack_usable: Vec<bool>,
    blinds: Blinds,
    skip_tags: [Option<Tag>; 2],
    tags: Vec<Tag>,
    open_pack: Option<(PackKind, u8)>,
    can_reroll_boss: bool,
}

/// Leaves only what makes a card different to a player.
fn unmarked(card: &Card) -> Card {
    Card {
        face_down: false,
        forced_selection: false,
        ..*card
    }
}

impl View {
    pub fn new(run: &Run) -> View {
        let real = &run.state;
        let mut hand = Vec::with_capacity(real.hand.len());
        let mut unseen: Vec<Card> = real.deck.iter().map(unmarked).collect();
        let mut state = RunState {
            hand: Vec::with_capacity(real.hand.len()),
            deck: Vec::new(),
            discard: Vec::with_capacity(real.playing_card_count()),
            ..real.clone()
        };
        for card in &real.hand {
            if card.face_down {
                unseen.push(unmarked(card));
                hand.push(None);
            } else {
                state.hand.push(*card);
                hand.push(Some(*card));
            }
        }
        // Cards that were discarded face down have not been seen either.
        for card in &real.discard {
            if card.face_down {
                unseen.push(unmarked(card));
            } else {
                state.discard.push(*card);
            }
        }
        unseen.sort_unstable_by_key(|card| card.id);
        let mut all = state.hand.clone();
        all.extend_from_slice(&state.discard);
        all.extend_from_slice(&unseen);
        all.sort_unstable_by_key(|card| card.id);
        // Jokers only look at how many cards the deck has and at all cards together, so any of the unseen cards can
        // stand for the deck.
        let deck_size = real.deck.len();
        state.deck.extend_from_slice(&unseen[..deck_size]);
        state.discard.extend_from_slice(&unseen[deck_size..]);
        // Amber Acorn turns the jokers over and shuffles them.
        if state.jokers.iter().any(|j| j.face_down) {
            state.jokers.sort_unstable_by_key(|j| j.id);
        }

        let in_shop = run.phase == Phase::Shop;
        let pack = run.pack.as_ref().map_or(&[][..], |pack| &pack.cards);
        let count = |n: usize| 0..n as u8;
        let use_at = |index| Action::Use {
            index,
            targets: 0,
            source: None,
        };
        let use_pack = |index| Action::UsePack {
            index,
            targets: 0,
            source: None,
        };
        let boss = run.blinds.kinds[Slot::Boss as usize].info();
        View {
            phase: run.phase,
            forced: run.forced_cards(),
            usable: count(state.consumables.len())
                .map(|i| run.is_legal(use_at(i)))
                .collect(),
            items_usable: count(run.shop.items.len())
                .map(|i| run.is_legal(Action::BuyAndUse(i)))
                .collect(),
            pack_usable: count(pack.len())
                .map(|i| run.is_legal(use_pack(i)))
                .collect(),
            items: if in_shop {
                run.shop.items.clone()
            } else {
                Vec::new()
            },
            vouchers: if in_shop {
                run.shop.vouchers.clone()
            } else {
                Vec::new()
            },
            packs: if in_shop {
                run.shop.packs.clone()
            } else {
                Vec::new()
            },
            pack: pack.to_vec(),
            blind_chips: run.blind_chips(),
            boss_chips: run.blind_chips() * boss.mult.max(2.0),
            ectoplasm_cost: run.ectoplasm_cost(),
            open_hand: match &run.pack {
                Some(pack) => {
                    matches!(pack.kind.info().set, PackSet::Arcana | PackSet::Spectral)
                }
                None => run.phase == Phase::Hand,
            },
            blinds: run.blinds,
            skip_tags: [Slot::Small, Slot::Big].map(|slot| run.skip_tag(slot)),
            tags: run.tags.clone(),
            open_pack: run.pack.as_ref().map(|pack| (pack.kind, pack.choices)),
            can_reroll_boss: run.is_legal(Action::RerollBoss),
            hand,
            unseen,
            deck_size,
            all,
            state,
        }
    }

    /// The same round in another state in which nothing is hidden.
    pub(crate) fn with_open_state(&self, state: RunState, forced: Cards) -> View {
        View {
            hand: state.hand.iter().map(|card| Some(*card)).collect(),
            unseen: state.deck.clone(),
            deck_size: state.deck.len(),
            forced,
            all: self.all.clone(),
            tags: Vec::new(),
            items: Vec::new(),
            vouchers: Vec::new(),
            packs: Vec::new(),
            pack: Vec::new(),
            usable: Vec::new(),
            items_usable: Vec::new(),
            pack_usable: Vec::new(),
            state,
            ..*self
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The run as a player knows it. `hand` has only the visible cards; the cards in `deck` are not the real ones,
    /// but there are as many. Face-down jokers are sorted by age.
    pub fn state(&self) -> &RunState {
        &self.state
    }

    /// The hand from left to right, `None` for cards that lie face down.
    pub fn hand(&self) -> &[Option<Card>] {
        &self.hand
    }

    /// Positions of the visible cards.
    pub fn known(&self) -> Cards {
        let known = self.hand.iter().zip(0..).filter(|(card, _)| card.is_some());
        known.fold(0, |m, (_, i)| m | 1 << i)
    }

    /// Positions of the cards that every selection must contain because of Cerulean Bell.
    pub fn forced(&self) -> Cards {
        self.forced
    }

    /// The cards that could be drawn next or lie face down, sorted by age.
    pub fn unseen(&self) -> &[Card] {
        &self.unseen
    }

    /// Cards left in the deck.
    pub fn deck_size(&self) -> usize {
        self.deck_size
    }

    /// All playing cards, sorted by age.
    pub fn all_cards(&self) -> &[Card] {
        &self.all
    }

    pub fn shop_items(&self) -> &[Offer] {
        &self.items
    }

    pub fn shop_vouchers(&self) -> &[VoucherOffer] {
        &self.vouchers
    }

    pub fn shop_packs(&self) -> &[PackOffer] {
        &self.packs
    }

    /// The cards of the open pack.
    pub fn pack(&self) -> &[Offer] {
        &self.pack
    }

    /// Kind of the open pack and how many of its cards can still be chosen.
    pub fn open_pack(&self) -> Option<(PackKind, u8)> {
        self.open_pack
    }

    /// The blinds of this ante, which the run info shows at any time.
    pub fn blinds(&self) -> &Blinds {
        &self.blinds
    }

    /// The tags for skipping the small and the big blind.
    pub fn skip_tags(&self) -> [Option<Tag>; 2] {
        self.skip_tags
    }

    /// Tags that wait for their effect.
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn can_reroll_boss(&self) -> bool {
        self.can_reroll_boss
    }

    /// Chips that the boss of this ante needs, counting small ones like The Needle as normal.
    pub fn boss_chips(&self) -> f64 {
        self.boss_chips
    }

    /// Chips that a blind with multiplier 1 needs in this ante.
    pub fn blind_chips(&self) -> f64 {
        self.blind_chips
    }

    /// The blind that is played now or comes next.
    pub fn next_blind(&self) -> Slot {
        let open = |slot: &Slot| {
            let state = self.blinds.states[*slot as usize];
            !matches!(state, BlindState::Defeated | BlindState::Skipped)
        };
        Slot::ALL.into_iter().find(open).unwrap_or(Slot::Boss)
    }

    /// Hand size that the next Ectoplasm takes.
    pub fn ectoplasm_cost(&self) -> i32 {
        self.ectoplasm_cost
    }

    pub fn can_pay(&self, cost: i32) -> bool {
        cost <= 0 || i64::from(cost) <= self.state.dollars - self.state.bankrupt_at
    }

    /// Whether `state().consumables[i]` can be used without targets.
    pub fn is_usable(&self, i: usize) -> bool {
        self.usable[i]
    }

    /// Whether `shop_items()[i]` can be bought and used.
    pub fn is_item_usable(&self, i: usize) -> bool {
        self.items_usable[i]
    }

    /// Whether `pack()[i]` can be used without targets.
    pub fn is_pack_card_usable(&self, i: usize) -> bool {
        self.pack_usable[i]
    }

    /// Whether a consumable can be used on these cards, which it is meant for.
    pub fn accepts(&self, kind: ConsumableKind, targets: Cards) -> bool {
        let (least, most) = kind.targets();
        self.open_hand
            && (least..=most).contains(&targets.count_ones())
            && targets & self.forced == self.forced
    }

    pub fn free_joker_slots(&self) -> i32 {
        self.state.joker_slots - self.state.jokers.len() as i32
    }

    pub fn free_consumable_slots(&self) -> i32 {
        self.state.consumable_slots - self.state.consumables.len() as i32
    }

    pub fn has_joker_room(&self, joker: &Joker) -> bool {
        let negative = joker.edition == balatro_exact::Edition::Negative;
        self.free_joker_slots() + i32::from(negative) > 0
    }

    pub fn has_consumable_room(&self, card: &Consumable) -> bool {
        self.free_consumable_slots() + i32::from(card.negative) > 0
    }

    pub fn has_room(&self, item: &Item) -> bool {
        match item {
            Item::Joker(joker) => self.has_joker_room(joker),
            Item::Consumable(card) => self.has_consumable_room(card),
            Item::Card(_) => true,
        }
    }
}
