//! Decisions between two rounds that compare the judged chance to win after every possible action.

use crate::shop::{has_targets, takes_hand};
use crate::value::{Case, Model, Pending, Sample, Sight};
use crate::{Engine, View};
use balatro_exact::{Action, ConsumableKind, Item, JokerKind, Phase};
use std::sync::Arc;

/// An action between two rounds with the model's opinion about the run after it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Judged {
    pub action: Action,
    /// Id of the joker for which another one is sold.
    pub wanted: Option<u32>,
    /// Logarithm of the odds to win.
    pub value: f32,
}

impl Judged {
    /// Chance to win.
    pub fn chance(&self) -> f32 {
        1.0 / (1.0 + (-self.value).exp())
    }
}

/// One decision: the model, and what is the same for all cases.
struct Judge<'a> {
    engine: &'a Engine,
    model: Arc<Model>,
    sight: Sight,
}

impl Judge<'_> {
    fn value(&self, mut case: Case) -> f32 {
        self.model
            .judge(&self.sight.sample(&self.engine.weights, &mut case))
    }
}

/// The case after buying an item, `None` when it cannot be used and there is no room.
fn after_item(view: &View, base: &Case, item: &Item, cost: i32, usable: bool) -> Option<Case> {
    let mut case = base.clone();
    case.pay(cost);
    match item {
        Item::Joker(joker) => case.gain_joker(joker),
        Item::Card(card) => {
            case.state.deck.push(*card);
            for joker in &mut case.state.jokers {
                if joker.kind == JokerKind::Hologram && !joker.debuff {
                    joker.x_mult += 0.25;
                }
            }
        }
        Item::Consumable(card) if !needs_hand(card.kind) => {
            if !usable {
                return None;
            }
            case.consume(card.kind);
        }
        Item::Consumable(card) => {
            if !view.has_consumable_room(card) {
                return None;
            }
            case.state.consumables.push(*card);
        }
    }
    Some(case)
}

fn needs_hand(kind: ConsumableKind) -> bool {
    has_targets(kind) || takes_hand(kind)
}

/// The case after an action whose result has to be learned from runs.
fn after(view: &View, action: Action) -> Option<Case> {
    let mut case = Case::new(view);
    match action {
        Action::SelectBlind => {}
        Action::SkipBlind => case.skip(view.skip_tags()[view.next_blind() as usize]?),
        Action::Reroll => {
            case.pay(view.state().reroll_cost);
            case.pending = Pending::Reroll;
        }
        Action::Open(i) => {
            let pack = view.shop_packs()[usize::from(i)];
            case.pay(pack.cost);
            case.pending = Pending::Pack(pack.kind);
        }
        Action::BuyAndUse(i) => {
            let offer = &view.shop_items()[usize::from(i)];
            case = after_item(view, &case, &offer.item, offer.cost, true)?;
        }
        Action::UsePack { index, .. } => match view.pack()[usize::from(index)].item {
            Item::Consumable(card) => case.consume(card.kind),
            _ => return None,
        },
        _ => return None,
    }
    let is_use = matches!(action, Action::BuyAndUse(_) | Action::UsePack { .. });
    (!is_use || matches!(case.pending, Pending::Use(_))).then_some(case)
}

impl Engine {
    /// Remembers the state after an action from which a model can learn.
    pub(crate) fn note(&mut self, view: &View, action: Action) {
        if self.record.is_some()
            && let Some(mut case) = after(view, action)
        {
            let sample = Sight::new(view).sample(&self.weights, &mut case);
            self.record.get_or_insert_default().push(sample);
        }
    }

    /// Samples of all states that were judged since [`Engine::keep_samples`].
    pub fn take_samples(&mut self) -> Vec<Sample> {
        self.record.take().unwrap_or_default()
    }

    pub fn keep_samples(&mut self) {
        self.record = Some(Vec::new());
    }

    fn judge(&self, view: &View) -> Option<Judge<'_>> {
        let model = self.model.clone()?;
        Some(Judge {
            engine: self,
            model,
            sight: Sight::new(view),
        })
    }

    /// What the model thinks of the possible actions between two rounds, first of going on without buying anything.
    /// Using and selling owned things for their own sake is not judged. Empty without a model and during a hand.
    pub fn judge_actions(&mut self, view: &View) -> Vec<Judged> {
        if self.model.is_none() {
            return Vec::new();
        }
        // Whoever asks for the opinion often asks for the decision as well.
        if let Some((known, judged)) = &self.judged
            && known == view
        {
            return judged.clone();
        }
        let judged = match view.phase() {
            Phase::Blind => self.judge_blind(view),
            Phase::Shop => self.judge_shop(view),
            Phase::Pack => self.judge_pack(view),
            _ => return Vec::new(),
        }
        .unwrap_or_default();
        self.judged = Some((view.clone(), judged.clone()));
        judged
    }

    /// The best judged action; `margin` is what buying something must be better than going on.
    pub(crate) fn choose_judged(&mut self, view: &View, margin: f64) -> Option<Action> {
        let judged = self.judge_actions(view);
        let (mut best, others) = judged.split_first()?;
        let mut most = best.value + margin as f32;
        for other in others {
            if other.value > most {
                (best, most) = (other, other.value);
            }
        }
        self.memory.pending = best.wanted;
        Some(best.action)
    }

    fn judge_blind(&self, view: &View) -> Option<Vec<Judged>> {
        let judge = self.judge(view)?;
        let mut judged = vec![Judged {
            action: Action::SelectBlind,
            wanted: None,
            value: judge.value(Case::new(view)),
        }];
        if view.skip_tags().get(view.next_blind() as usize).is_some()
            && let Some(case) = after(view, Action::SkipBlind)
        {
            judged.push(Judged {
                action: Action::SkipBlind,
                wanted: None,
                value: judge.value(case),
            });
        }
        Some(judged)
    }

    fn judge_shop(&self, view: &View) -> Option<Vec<Judged>> {
        let judge = self.judge(view)?;
        let state = view.state();
        let base = Case::new(view);
        let mut judged = vec![Judged {
            action: Action::LeaveShop,
            wanted: None,
            value: judge.value(base.clone()),
        }];
        let mut offer = |action, wanted, case| {
            judged.push(Judged {
                action,
                wanted,
                value: judge.value(case),
            });
        };
        for (i, item) in view.shop_items().iter().enumerate() {
            let at = i as u8;
            if let Item::Joker(joker) = &item.item
                && !view.has_joker_room(joker)
            {
                for (victim, sold) in state.jokers.iter().enumerate() {
                    if sold.eternal || !view.can_pay(item.cost - sold.sell_cost) {
                        continue;
                    }
                    let mut case = base.clone();
                    case.sell_joker(victim);
                    case.pay(item.cost);
                    case.gain_joker(joker);
                    offer(Action::SellJoker(victim as u8), Some(joker.id), case);
                }
                continue;
            }
            if !view.can_pay(item.cost) {
                continue;
            }
            let usable = view.is_item_usable(i);
            let Some(case) = after_item(view, &base, &item.item, item.cost, usable) else {
                continue;
            };
            let uses = matches!(&item.item, Item::Consumable(card) if !needs_hand(card.kind));
            let action = if uses {
                Action::BuyAndUse(at)
            } else {
                Action::Buy(at)
            };
            offer(action, None, case);
        }
        for (i, voucher) in view.shop_vouchers().iter().enumerate() {
            if i64::from(voucher.cost) <= state.dollars - state.bankrupt_at {
                let mut case = base.clone();
                case.pay(voucher.cost);
                case.redeem(voucher.kind);
                offer(Action::Redeem(i as u8), None, case);
            }
        }
        for (i, pack) in view.shop_packs().iter().enumerate() {
            let action = Action::Open(i as u8);
            if view.can_pay(pack.cost)
                && let Some(case) = after(view, action)
            {
                offer(action, None, case);
            }
        }
        if view.can_pay(state.reroll_cost)
            && let Some(case) = after(view, Action::Reroll)
        {
            offer(Action::Reroll, None, case);
        }
        Some(judged)
    }

    fn judge_pack(&self, view: &View) -> Option<Vec<Judged>> {
        let judge = self.judge(view)?;
        let base = Case::new(view);
        let mut skipped = base.clone();
        for joker in &mut skipped.state.jokers {
            if joker.kind == JokerKind::RedCard && !joker.debuff {
                joker.mult += 3.0;
            }
        }
        let mut judged = vec![Judged {
            action: Action::SkipPack,
            wanted: None,
            value: judge.value(skipped),
        }];
        let mut offer = |action, wanted, case| {
            judged.push(Judged {
                action,
                wanted,
                value: judge.value(case),
            });
        };
        for (i, card) in view.pack().iter().enumerate() {
            let index = i as u8;
            match &card.item {
                Item::Joker(joker) if !view.has_joker_room(joker) => {
                    for (victim, sold) in view.state().jokers.iter().enumerate() {
                        if !sold.eternal {
                            let mut case = base.clone();
                            case.sell_joker(victim);
                            case.gain_joker(joker);
                            offer(Action::SellJoker(victim as u8), Some(joker.id), case);
                        }
                    }
                }
                Item::Consumable(card) => {
                    let mut choice = Some((0, None));
                    if has_targets(card.kind) {
                        let found = self.targets(view, card.kind);
                        choice = found.filter(|(cards, _)| view.accepts(card.kind, *cards));
                    } else if !view.is_pack_card_usable(i) {
                        choice = None;
                    }
                    if let Some((targets, source)) = choice {
                        let mut case = base.clone();
                        case.consume(card.kind);
                        let action = Action::UsePack {
                            index,
                            targets,
                            source,
                        };
                        offer(action, None, case);
                    }
                }
                item => {
                    if let Some(case) = after_item(view, &base, item, 0, true) {
                        offer(Action::Take(index), None, case);
                    }
                }
            }
        }
        Some(judged)
    }
}
