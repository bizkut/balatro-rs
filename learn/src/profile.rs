//! What a player has unlocked.

use crate::random::Random;
use balatro_exact::{JokerKind, Locks, TagKind, VoucherKind};
use std::sync::LazyLock;

/// Locked in a new profile of Balatro 1.0.1o, and unlocked by playing.
const JOKERS: [&str; 45] = [
    "j_ticket",
    "j_mr_bones",
    "j_acrobat",
    "j_sock_and_buskin",
    "j_swashbuckler",
    "j_troubadour",
    "j_certificate",
    "j_smeared",
    "j_throwback",
    "j_hanging_chad",
    "j_rough_gem",
    "j_bloodstone",
    "j_arrowhead",
    "j_onyx_agate",
    "j_glass",
    "j_ring_master",
    "j_flower_pot",
    "j_blueprint",
    "j_wee",
    "j_merry_andy",
    "j_oops",
    "j_idol",
    "j_seeing_double",
    "j_matador",
    "j_hit_the_road",
    "j_duo",
    "j_trio",
    "j_family",
    "j_order",
    "j_tribe",
    "j_stuntman",
    "j_invisible",
    "j_brainstorm",
    "j_satellite",
    "j_shoot_the_moon",
    "j_drivers_license",
    "j_cartomancer",
    "j_astronomer",
    "j_burnt",
    "j_bootstraps",
    "j_caino",
    "j_triboulet",
    "j_yorick",
    "j_chicot",
    "j_perkeo",
];

const VOUCHERS: [&str; 16] = [
    "v_overstock_plus",
    "v_liquidation",
    "v_glow_up",
    "v_reroll_glut",
    "v_omen_globe",
    "v_observatory",
    "v_nacho_tong",
    "v_recyclomancy",
    "v_tarot_tycoon",
    "v_planet_tycoon",
    "v_money_tree",
    "v_antimatter",
    "v_illusion",
    "v_petroglyph",
    "v_retcon",
    "v_palette",
];

/// Everything that can be locked, in the order of the numbers in [`Profile::write`].
static LOCKABLE: LazyLock<Locks> = LazyLock::new(|| Locks {
    jokers: (JOKERS.iter())
        .map(|key| JokerKind::from_key(key).expect("a joker"))
        .collect(),
    vouchers: (VOUCHERS.iter())
        .map(|key| VoucherKind::from_key(key).expect("a voucher"))
        .collect(),
    tags: (TagKind::ALL.into_iter())
        .filter(|tag| tag.info().requires.is_some())
        .collect(),
});

/// Which profiles to train with.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Unlocks {
    /// Everything is unlocked.
    #[default]
    All,
    /// The locks of a new profile.
    Fresh,
    /// A quarter each like `All` and `Fresh`, otherwise a random part of the locks.
    Random,
}

/// What the player has not unlocked yet, which a player knows and the network gets to see.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Profile {
    pub locks: Locks,
}

impl Profile {
    /// Numbers in [`Profile::write`].
    pub const SIZE: usize = JOKERS.len() + VOUCHERS.len() + 5;

    pub fn fresh() -> Self {
        Profile {
            locks: LOCKABLE.clone(),
        }
    }

    pub(crate) fn sample(unlocks: Unlocks, random: &mut Random) -> Self {
        let part = match unlocks {
            Unlocks::All => 0.0,
            Unlocks::Fresh => 1.0,
            Unlocks::Random => match random.below(4) {
                0 => 0.0,
                1 => 1.0,
                _ => random.part(),
            },
        };
        fn some<T: Copy>(all: &[T], part: f64, random: &mut Random) -> Vec<T> {
            let mut all = all.to_vec();
            random.shuffle(&mut all);
            all.truncate((part * all.len() as f64).round() as usize);
            all
        }
        Profile {
            locks: Locks {
                jokers: some(&LOCKABLE.jokers, part, random),
                vouchers: some(&LOCKABLE.vouchers, part, random),
                tags: some(&LOCKABLE.tags, part, random),
            },
        }
    }

    /// 1 for everything that is locked.
    pub(crate) fn write(&self, mut push: impl FnMut(f32)) {
        fn each<T: PartialEq>(all: &[T], locked: &[T], push: &mut impl FnMut(f32)) {
            all.iter()
                .for_each(|x| push(f32::from(u8::from(locked.contains(x)))));
        }
        each(&LOCKABLE.jokers, &self.locks.jokers, &mut push);
        each(&LOCKABLE.vouchers, &self.locks.vouchers, &mut push);
        each(&LOCKABLE.tags, &self.locks.tags, &mut push);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_profiles_of_all_kinds() {
        assert_eq!(LOCKABLE.tags.len(), 5);
        let mut random = Random::new(1);
        let count = |p: &Profile| p.locks.jokers.len();
        assert_eq!(count(&Profile::sample(Unlocks::All, &mut random)), 0);
        assert_eq!(count(&Profile::sample(Unlocks::Fresh, &mut random)), 45);
        let some: Vec<usize> = (0..400)
            .map(|_| count(&Profile::sample(Unlocks::Random, &mut random)))
            .collect();
        for (size, least) in [(0, 60), (45, 60)] {
            assert!(some.iter().filter(|&&n| n == size).count() > least);
        }
        assert!(some.iter().any(|n| (10..35).contains(n)));
    }

    #[test]
    fn fresh_locks_are_those_of_the_game() {
        let source = std::env::var("BALATRO_SOURCE").map_or_else(
            |_| std::path::PathBuf::from("../../Balatro/unpacked"),
            std::path::PathBuf::from,
        );
        let Ok(game) = std::fs::read_to_string(source.join("game.lua")) else {
            return; // no copy of the game here
        };
        let locked: Vec<&str> = (game.lines())
            .filter(|line| line.replace(' ', "").contains("unlocked=false"))
            .filter_map(|line| line.trim().split(['=', ' ']).next())
            .filter(|key| key.starts_with("j_") || key.starts_with("v_"))
            .collect();
        for key in JOKERS.iter().chain(&VOUCHERS) {
            assert!(locked.contains(key), "{key}");
        }
        assert_eq!(locked.len(), JOKERS.len() + VOUCHERS.len(), "{locked:?}");
    }
}
