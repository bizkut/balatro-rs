//! Compares the data tables with the original `game.lua`, when the game is next to this repository or
//! `BALATRO_SOURCE` names its unpacked directory.

use balatro_exact::*;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, PartialEq, Debug)]
enum Lua {
    Nil,
    Bool(bool),
    Num(f64),
    Str(String),
    Table(BTreeMap<String, Lua>),
    /// The result of a function call, which only texts and colours use.
    Call,
}

impl Lua {
    fn get(&self, key: &str) -> &Lua {
        match self {
            Lua::Table(t) => t.get(key).unwrap_or(&Lua::Nil),
            _ => &Lua::Nil,
        }
    }

    fn entries(&self) -> &BTreeMap<String, Lua> {
        let Lua::Table(t) = self else {
            panic!("not a table: {self:?}")
        };
        t
    }

    fn num(&self) -> f64 {
        let Lua::Num(n) = self else {
            panic!("not a number: {self:?}")
        };
        *n
    }

    fn str(&self) -> &str {
        let Lua::Str(s) = self else {
            panic!("not a string: {self:?}")
        };
        s
    }

    fn is_true(&self) -> bool {
        *self == Lua::Bool(true)
    }

    /// Flattens nested tables like the crate does.
    fn flatten(&self) -> BTreeMap<String, Lua> {
        let mut flat = BTreeMap::new();
        for (key, value) in self.entries() {
            if let Lua::Table(_) = value {
                flat.extend(
                    value
                        .flatten()
                        .into_iter()
                        .map(|(k, v)| (format!("{key}.{k}"), v)),
                );
            } else {
                flat.insert(key.clone(), value.clone());
            }
        }
        flat
    }
}

/// Reads the literals that `game.lua` uses for its tables.
struct Parser<'a>(&'a str);

impl<'a> Parser<'a> {
    fn skip(&mut self) {
        loop {
            self.0 = self.0.trim_start();
            let Some(comment) = self.0.strip_prefix("--") else {
                return;
            };
            let end = if comment.starts_with("[[") {
                "]]"
            } else {
                "\n"
            };
            self.0 = comment.split_once(end).expect("end of comment").1;
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        let rest = self.0.strip_prefix(token);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }

    fn expect(&mut self, token: &str) {
        assert!(self.eat(token), "{token} expected at {:.60}", self.0);
    }

    fn take(&mut self, accept: fn(char) -> bool) -> &'a str {
        let (word, rest) = self
            .0
            .split_at(self.0.find(|c| !accept(c)).unwrap_or(self.0.len()));
        self.0 = rest;
        word
    }

    fn value(&mut self) -> Lua {
        let mut value = self.atom();
        while self.eat("/") {
            value = Lua::Num(value.num() / self.atom().num());
        }
        value
    }

    fn atom(&mut self) -> Lua {
        self.skip();
        for quote in ['"', '\''] {
            if let Some(rest) = self.0.strip_prefix(quote) {
                let (text, rest) = rest.split_once(quote).expect("end of string");
                self.0 = rest;
                return Lua::Str(text.into());
            }
        }
        if self.eat("{") {
            return self.table();
        }
        if self.eat("-") {
            return Lua::Num(-self.atom().num());
        }
        if self.0.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            return Lua::Num(
                self.take(|c| c.is_ascii_digit() || c == '.')
                    .parse()
                    .unwrap(),
            );
        }
        match self.take(|c| c.is_alphanumeric() || c == '_' || c == '.') {
            "true" => Lua::Bool(true),
            "false" => Lua::Bool(false),
            "nil" => Lua::Nil,
            name => {
                assert!(!name.is_empty(), "value expected at {:.60}", self.0);
                self.expect("(");
                self.value();
                self.expect(")");
                Lua::Call
            }
        }
    }

    /// The rest of a table whose `{` has been read.
    fn table(&mut self) -> Lua {
        let mut table = BTreeMap::new();
        let mut next = 1;
        while !self.eat("}") {
            if self.eat(",") {
                continue;
            }
            let start = self.0;
            let key = if self.eat("[") {
                let key = self.value().str().to_string();
                self.expect("]");
                self.expect("=");
                key
            } else {
                let name = self.take(|c| c.is_alphanumeric() || c == '_');
                if !name.is_empty() && self.eat("=") {
                    name.to_string()
                } else {
                    self.0 = start;
                    next += 1;
                    (next - 1).to_string()
                }
            };
            match self.value() {
                Lua::Nil => {}
                value => assert!(table.insert(key, value).is_none(), "double key"),
            }
        }
        Lua::Table(table)
    }
}

/// The table that starts after `marker`.
fn table(source: &str, marker: &str) -> Lua {
    Parser(source.split_once(marker).expect(marker).1).table()
}

fn source() -> Option<String> {
    let default = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Balatro/unpacked");
    let dir = std::env::var_os("BALATRO_SOURCE").map_or(default.into(), PathBuf::from);
    let source = std::fs::read_to_string(dir.join("game.lua")).ok();
    if source.is_none() {
        println!("skipped: no game.lua in {}", dir.display());
    }
    source
}

fn same_config(key: &str, ours: &[(&'static str, Cfg)], theirs: &Lua) {
    let convert = |value| match value {
        Cfg::Num(n) => Lua::Num(n),
        Cfg::Str(s) => Lua::Str(s.into()),
        Cfg::Bool(b) => Lua::Bool(b),
    };
    let ours: BTreeMap<_, _> = ours
        .iter()
        .map(|&(k, v)| (k.to_string(), convert(v)))
        .collect();
    assert_eq!(ours, theirs.flatten(), "{key}");
}

/// Entries of one set in the order of the collection.
fn ordered<'a>(centers: &'a Lua, set: &str) -> Vec<(&'a str, &'a Lua)> {
    let of_set = centers
        .entries()
        .iter()
        .filter(|(_, c)| *c.get("set") == Lua::Str(set.into()));
    let mut found: Vec<_> = of_set.map(|(k, c)| (k.as_str(), c)).collect();
    found.sort_by(|a, b| a.1.get("order").num().total_cmp(&b.1.get("order").num()));
    found
}

#[test]
fn centers_equal_the_game() {
    let Some(source) = source() else { return };
    let centers = table(&source, "self.P_CENTERS = {");

    let jokers = ordered(&centers, "Joker");
    assert_eq!(jokers.len(), JOKERS.len());
    for (info, (key, theirs)) in JOKERS.iter().zip(jokers) {
        assert_eq!((info.key, info.name), (key, theirs.get("name").str()));
        assert_eq!(f64::from(info.rarity), theirs.get("rarity").num(), "{key}");
        assert_eq!(f64::from(info.cost), theirs.get("cost").num(), "{key}");
        for (flag, name) in [
            (info.blueprint_compat, "blueprint_compat"),
            (info.perishable_compat, "perishable_compat"),
            (info.eternal_compat, "eternal_compat"),
        ] {
            assert_eq!(flag, theirs.get(name).is_true(), "{key} {name}");
        }
        let gate = info
            .enhancement_gate
            .map_or(Lua::Nil, |e| Lua::Str(e.key().into()));
        assert_eq!(gate, *theirs.get("enhancement_gate"), "{key}");
        same_config(key, info.config, theirs.get("config"));
    }

    let mut consumables = Vec::new();
    for set in [
        ConsumableSet::Tarot,
        ConsumableSet::Planet,
        ConsumableSet::Spectral,
    ] {
        let of_set = ordered(&centers, &format!("{set:?}"));
        consumables.extend(of_set.into_iter().map(|entry| (set, entry)));
    }
    assert_eq!(consumables.len(), CONSUMABLES.len());
    for (info, (set, (key, theirs))) in CONSUMABLES.iter().zip(consumables) {
        assert_eq!(
            (info.key, info.name, info.set),
            (key, theirs.get("name").str(), set)
        );
        assert_eq!(f64::from(info.cost), theirs.get("cost").num(), "{key}");
        let hand = info
            .hand
            .map_or(Lua::Nil, |h| Lua::Str(h.info().key.into()));
        assert_eq!(hand, *theirs.get("config").get("hand_type"), "{key}");
        same_config(key, info.config, theirs.get("config"));
    }

    let vouchers = ordered(&centers, "Voucher");
    assert_eq!(vouchers.len(), VOUCHERS.len());
    for (info, (key, theirs)) in VOUCHERS.iter().zip(vouchers) {
        assert_eq!((info.key, info.name), (key, theirs.get("name").str()));
        assert_eq!(f64::from(info.cost), theirs.get("cost").num(), "{key}");
        let requires = info
            .requires
            .map_or(Lua::Nil, |v| Lua::Str(v.info().key.into()));
        assert_eq!(requires, *theirs.get("requires").get("1"), "{key}");
        same_config(key, info.config, theirs.get("config"));
    }

    let backs = ordered(&centers, "Back");
    assert_eq!(backs.len(), BACKS.len());
    for (info, (key, theirs)) in BACKS.iter().zip(backs) {
        assert_eq!((info.key, info.name), (key, theirs.get("name").str()));
        same_config(key, info.config, theirs.get("config"));
    }
}

#[test]
fn blinds_equal_the_game() {
    let Some(source) = source() else { return };
    let blinds = table(&source, "self.P_BLINDS = {");
    assert_eq!(blinds.entries().len(), BLINDS.len());
    for (order, info) in BLINDS.iter().enumerate() {
        let theirs = blinds.get(info.key);
        assert_eq!(
            theirs.get("order").num(),
            order as f64 + 1.0,
            "{}",
            info.key
        );
        assert_eq!(theirs.get("name").str(), info.name);
        assert_eq!(
            theirs.get("dollars").num(),
            f64::from(info.dollars),
            "{}",
            info.key
        );
        assert_eq!(theirs.get("mult").num(), info.mult, "{}", info.key);
        let boss = match theirs.get("boss") {
            Lua::Nil => None,
            boss => Some(Boss {
                min_ante: boss.get("min").num() as u8,
                max_ante: boss.get("max").num() as u8,
                showdown: boss.get("showdown").is_true(),
            }),
        };
        assert_eq!(boss, info.boss, "{}", info.key);
        let debuff: Vec<(&str, Lua)> = match info.debuff {
            Debuff::None => vec![],
            Debuff::Suit(suit) => vec![("suit", Lua::Str(format!("{suit:?}")))],
            Debuff::Face => vec![("is_face", Lua::Str("face".into()))],
            Debuff::MinCards(n) => vec![("h_size_ge", Lua::Num(f64::from(n)))],
        };
        let debuff = debuff
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        assert_eq!(theirs.get("debuff"), &Lua::Table(debuff), "{}", info.key);
    }
}

#[test]
fn hands_equal_the_game() {
    let Some(source) = source() else { return };
    let hands = table(&source, "\n        hands = {");
    assert_eq!(hands.entries().len(), HANDS.len());
    for (order, info) in HANDS.iter().enumerate() {
        let theirs = hands.get(info.key);
        for (key, ours) in [
            ("order", order as f64 + 1.0),
            ("s_chips", info.chips),
            ("chips", info.chips),
            ("s_mult", info.mult),
            ("mult", info.mult),
            ("l_chips", info.level_chips),
            ("l_mult", info.level_mult),
        ] {
            assert_eq!(theirs.get(key).num(), ours, "{} {key}", info.key);
        }
        assert_eq!(
            theirs.get("visible").is_true(),
            info.visible,
            "{}",
            info.key
        );
    }
}

#[test]
fn cards_and_editions_equal_the_game() {
    let Some(source) = source() else { return };
    let centers = table(&source, "self.P_CENTERS = {");
    let config = |key: &str, name: &str| centers.get(key).get("config").get(name).num();
    // The scoring code has these numbers built in.
    for (key, name, ours) in [
        ("m_bonus", "bonus", 30.0),
        ("m_mult", "mult", 4.0),
        ("m_glass", "Xmult", 2.0),
        ("m_glass", "extra", 4.0),
        ("m_steel", "h_x_mult", 1.5),
        ("m_stone", "bonus", 50.0),
        ("m_lucky", "mult", 20.0),
        ("m_lucky", "p_dollars", 20.0),
        ("e_foil", "extra", 50.0),
        ("e_holo", "extra", 10.0),
        ("e_polychrome", "extra", 1.5),
    ] {
        assert_eq!(config(key, name), ours, "{key} {name}");
    }
    assert_eq!(
        ordered(&centers, "Enhanced").len() + 1,
        Enhancement::ALL.len()
    );
}

#[test]
fn tags_and_packs_equal_the_game() {
    let Some(source) = source() else { return };
    let tags = table(&source, "self.P_TAGS = {");
    let tags = ordered(&tags, "Tag");
    assert_eq!(tags.len(), TAGS.len());
    for (info, (key, theirs)) in TAGS.iter().zip(tags) {
        assert_eq!((info.key, info.name), (key, theirs.get("name").str()));
        let min_ante = match theirs.get("min_ante") {
            Lua::Nil => 0.0,
            ante => ante.num(),
        };
        assert_eq!(f64::from(info.min_ante), min_ante, "{key}");
        let requires = info.requires.map_or(Lua::Nil, |k| Lua::Str(k.into()));
        assert_eq!(requires, *theirs.get("requires"), "{key}");
        same_config(key, info.config, theirs.get("config"));
    }

    let centers = table(&source, "self.P_CENTERS = {");
    let packs = ordered(&centers, "Booster");
    assert_eq!(packs.len(), PACKS.len());
    for (info, (key, theirs)) in PACKS.iter().zip(packs) {
        assert_eq!((info.key, info.name), (key, theirs.get("name").str()));
        assert_eq!(format!("{:?}", info.set), theirs.get("kind").str(), "{key}");
        assert_eq!(f64::from(info.cost), theirs.get("cost").num(), "{key}");
        assert_eq!(info.weight, theirs.get("weight").num(), "{key}");
        let config = theirs.get("config");
        assert_eq!(f64::from(info.size), config.get("extra").num(), "{key}");
        assert_eq!(f64::from(info.choose), config.get("choose").num(), "{key}");
    }
}
