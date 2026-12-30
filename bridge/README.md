# balatro-bridge

A shared library with which the real game asks a trained network of `balatro-learn` what to do. State and answer are
JSON text, so that LuaJIT needs nothing but `ffi`. This describes **format 1**.

## Interface

```c
typedef struct Player Player;
int         balatro_format(void);                                   // 1
Player     *balatro_load(const char *network);                      // file, NULL or "" for none; NULL on error
const char *balatro_new_run(Player *player, const char *options);   // JSON answer
const char *balatro_decide(Player *player, const char *state);      // JSON answer
const char *balatro_error(void);                                    // why balatro_load returned NULL
void        balatro_free(Player *player);
```

- Without a network the player is the engine of `balatro-engine` alone.
- Nothing crashes the caller: every error is an answer `{"error": "text"}`, after which the player still works.
- An answer belongs to the library. It stays valid until the next call with the same player, that of `balatro_error`
  until the next `balatro_load` on the same thread. Copy it with `ffi.string` at once.
- A player may be created and used on any thread, but only on one at a time.
- `balatro_decide` does not know whether its last answer was performed. Asking again for the same state is fine.

`options` of a new run, everything can be left out:

```json
{
  "locks": {"jokers": ["j_blueprint"], "vouchers": ["v_antimatter"], "tags": ["tag_negative"]},
  "player_seed": 12345,
  "search": 0
}
```

- `locks`: what the profile has not unlocked, and tags whose joker or edition it has not discovered. The game does not
  offer these. Keys that the library does not know are an error.
- `player_seed`: a whole number from 0 to 2^53 for the player's own luck. It must have nothing to do with the seed of the game, for
  example the time in milliseconds.
- `search`: on how many possible orders of the deck every play and discard is tried, 0 for none. 16 plays hands better
  but takes much longer.

The answer is `{"ok": true}`. Call it when a run begins and after loading a saved one.

## State

What `agent/tests/snapshot.lua` writes with `full(phase)`, **without everything that a player cannot see**. The library
reads only the fields described here; anything else is ignored and never influences an answer. A field that is needed and
missing is an error which names it. Fields are the same in every phase unless something else is said.

### Differences from `snapshot.full`

| field | what to do |
| --- | --- |
| `format` | new: `1` |
| `seed` | leave out |
| `voucher` | leave out: the shop shows it in `shop.vouchers` |
| `idol`, `ancient`, `castle`, `mail` | only when the joker that names them (`j_idol`, `j_ancient`, `j_castle`, `j_mail`) is owned or offered, otherwise leave out |
| `hand` | as before from left to right, but a card that lies face down is only `{"face_down": true}`, with `"forced": true` if Cerulean Bell selected it |
| `deck` | leave out |
| `discard` | only cards without `card.ability.wheel_flipped`, which marks cards that were discarded without having been seen. `face_down` says nothing here: the whole pile lies face down |
| `unseen` | new: all cards of the deck, all cards in hand that lie face down and all cards in the discard pile with `ability.wheel_flipped`, together in one list sorted by `sort`, without `face_down` and `forced` |
| `deck_size` | new: number of cards in the deck |
| `jokers` | when jokers lie face down (Amber Acorn): sorted by `sort` instead of by their places, which the player does not know. Otherwise from left to right |
| jokers | new: `pinned`, when it is true |
| `orbital` | new: the poker hands for Orbital Tags of the current ante, `{"Small": "Pair", "Big": "Flush"}` from `G.GAME.orbital_choices[G.GAME.round_resets.ante]`; leave out when the game has none yet |
| `boss_rerolled` | new: `G.GAME.round_resets.boss_rerolled`, false if nil |
| `ectoplasm_cost` | new: `G.GAME.ecto_minus`, 1 if nil |
| `pack.set` | new: `"Arcana"`, `"Celestial"`, `"Spectral"`, `"Standard"` or `"Buffoon"` for the open pack |

`sort` (`card.sort_id`) must be there for every card, joker and consumable, also in the shop and in packs, except for the
places of cards that lie face down. The library sorts `unseen`, and jokers that lie face down, again by itself, and
does not look at the order in which they came.

### All fields

- `phase`: `"blind"`, `"hand"`, `"cash_out"`, `"shop"` or `"pack"`, as `executor.phase()` calls them.
- Numbers: `stake`, `ante`, `round`, `dollars`, `bankrupt_at`, `chips`, `hands_left`, `discards_left`, `round_hands_played`,
  `round_discards_used`, `hands_played`, `skips`, `unused_discards`, `probability`, `hands_per_round`,
  `discards_per_round`, `hand_size`, `joker_slots`, `consumable_slots`, `interest_cap`, `interest_amount`, `reroll_cost`,
  `free_rerolls`, `starting_deck_size`, `tarots_used`, `deck_size`, `ectoplasm_cost`.
- `back` (`"Red Deck"`), `most_played`, `last_hand` (hand names, `last_hand` can be missing), `last_tarot_planet` (key,
  can be missing), `gros_michel_extinct`, `vouchers` (list of keys).
- `hands`: for all 12 poker hands `level`, `chips`, `mult`, `played`, `played_this_round`, `visible`.
- `blind`: missing between rounds, otherwise `key`, `chips`, `disabled`, `triggered`, `prepped`, `hands` (The Eye) and
  `only_hand` (The Mouth).
- `blind_choices`, `blind_states`, `blind_tags`, `tags` (list of `key` and `hand`).
- Playing cards in `hand`, `unseen` and `discard`: `sort`, `rank` (2 to 14), `suit`, `enhancement` (`"c_base"`, `"m_glass"`, ...),
  `edition` (`"foil"`, `"holo"`, `"polychrome"`, `"negative"`), `seal`, `debuff`, `perma_bonus`, `played_this_ante`,
  `forced`. `id` is ignored.
- Jokers and consumables: `sort`, `key`, `edition`, `debuff`, `cost`, `sell_cost`, `eternal`, `perishable`, `rental`,
  `pinned`, `face_down`, `ability` as `snapshot.item` writes it.
- `shop` in the phase `"shop"`: `cards` (jokers, consumables, and playing cards with `"set": "PlayingCard"`), `vouchers` and
  `packs`, each with `key` and `cost`; `ability.couponed` of cards and packs that a tag made free.
- `pack` in the phase `"pack"`: `set`, `cards` like those in the shop, and `choices`, how many can still be taken.

Lists can also be empty objects `{}`, and missing values can be `null`. Numbers may be written as `3` or `3.0`.

### Example

A shop with one joker, shortened: `unseen` has 52 cards and `hands` has 12 entries.

```json
{
  "format": 1, "phase": "shop", "stake": 1, "back": "Red Deck", "ante": 1, "round": 1, "dollars": 9, "bankrupt_at": 0,
  "chips": 0, "hands_left": 2, "discards_left": 3, "round_hands_played": 2, "round_discards_used": 1, "hands_played": 2,
  "skips": 0, "unused_discards": 3, "probability": 1, "hands_per_round": 4, "discards_per_round": 4, "hand_size": 8,
  "joker_slots": 5, "consumable_slots": 2, "interest_cap": 25, "interest_amount": 1, "reroll_cost": 5,
  "free_rerolls": 0, "starting_deck_size": 52, "tarots_used": 0, "most_played": "Pair", "last_hand": "Pair",
  "gros_michel_extinct": false, "vouchers": [], "tags": [], "ectoplasm_cost": 1, "boss_rerolled": false,
  "blind_choices": {"Small": "bl_small", "Big": "bl_big", "Boss": "bl_hook"},
  "blind_states": {"Small": "Defeated", "Big": "Upcoming", "Boss": "Upcoming"},
  "blind_tags": {"Small": "tag_charm", "Big": "tag_orbital"},
  "orbital": {"Small": "Straight", "Big": "Flush"},
  "hands": {"Pair": {"level": 1, "chips": 10, "mult": 2, "played": 2, "played_this_round": 2, "visible": true}},
  "jokers": [{
    "key": "j_joker", "set": "Joker", "sort": 61, "debuff": false, "cost": 2, "sell_cost": 1,
    "ability": {"mult": 4, "x_mult": 1, "extra_value": 0, "hands_played_at_create": 0}
  }],
  "consumables": [], "hand": [], "discard": [], "deck_size": 52,
  "unseen": [{
    "sort": 1, "rank": 2, "suit": "Clubs", "enhancement": "c_base", "debuff": false, "perma_bonus": 0
  }],
  "shop": {
    "cards": [{
      "key": "c_pluto", "set": "Planet", "sort": 74, "debuff": false, "cost": 3, "sell_cost": 1,
      "ability": {"extra_value": 0}
    }],
    "vouchers": [{"key": "v_hone", "set": "Voucher", "sort": 75, "cost": 10}],
    "packs": [{"key": "p_buffoon_normal_1", "set": "Booster", "sort": 76, "cost": 4, "ability": {"couponed": true}}]
  }
}
```

A hand with a card face down: `"hand": [{"sort": 7, "rank": 14, "suit": "Spades", ...}, {"face_down": true}]`. The hidden
card is somewhere in `unseen`.

## Answer

```json
{
  "action": {"act": "buy", "area": "shop", "index": 1},
  "by": "network",
  "probability": 0.81,
  "win": 0.64,
  "alternatives": [
    {"action": {"act": "leave_shop"}, "probability": 0.12},
    {"action": {"act": "open", "area": "booster", "index": 2}, "probability": 0.04}
  ]
}
```

Actions are those of `snapshot.action`, with positions that count from 1:

| `act` | other fields |
| --- | --- |
| `select_blind`, `skip_blind`, `reroll_boss`, `cash_out`, `leave_shop`, `reroll`, `skip_pack` | |
| `play`, `discard` | `cards`: positions in the hand, ascending |
| `buy`, `buy_and_use` | `area` `"shop"`, `index` |
| `redeem` | `area` `"voucher"`, `index` |
| `open` | `area` `"booster"`, `index` |
| `take` | `area` `"pack"`, `index` |
| `use` | `area` `"consumable"` or `"pack"`, `index`, `targets`: positions in the hand if cards have to be chosen, `rightmost` for Death: the position of the target that is copied |
| `sell` | `area` `"joker"` or `"consumable"`, `index` |
| `arrange_jokers` | `order`: positions in the order in which the jokers should lie |

`index` of a joker is its position in the list `jokers` of the state.

- `by`: `"network"`, `"engine"`, or `"search"` for a play or discard that the search found. The engine cashes out and orders the jokers, and plays everything for which the network
  was not trained. Then `probability` and `alternatives` are missing.
- `win`, `probability` and `alternatives` describe what the network thought; `probability` is missing when the search chose
  something that the network did not consider.
- `probability`: how much the network prefers this action. `alternatives`: up to two others, most probable first.
- `win`: the network's estimate of the chance to win the run from here, 0 to 1. During hands that the engine plays it is
  missing.
- Without a network, between two rounds `win` is the chance after this action that the engine's model expects, and every
  alternative has its own `win` instead of a `probability`: `{"action": {"act": "reroll"}, "win": 0.58}`. During a hand
  both are missing.
- `score`, only for `play` (without `hand`, `low` and `high` when all its cards lie face down): `{"hand": "Flush", "low": 1200, "high": 1500, "needed": 2000}`. Points of this play without and
  with luck, counting only cards that can be seen, and what is still needed for the blind.
- `"action": null` when nothing is possible any more.

## Building

```bash
bridge/build.sh FOLDER      # libbalatro.dylib for Apple silicon and Intel, signed ad hoc
cargo test --release -p balatro-bridge
```

The tests play simulated runs with the bridge and with `Player` of `balatro-learn` and compare every decision, give away
hidden cards and check that nothing changes, and spoil every field. The network (`last/net.bin` of a training) knows
whether it was trained to choose plays; it must come from the same version of `balatro-learn` as the library.
