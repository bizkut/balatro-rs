//! Every listed action can be done, for all decks and stakes, and clones go on in the same way.

use balatro_exact::*;

fn below(random: &mut u64, n: usize) -> usize {
    *random ^= *random << 13;
    *random ^= *random >> 7;
    *random ^= *random << 17;
    (*random % n as u64) as usize
}

#[test]
fn listed_actions_are_possible() {
    let mut random = 7;
    let mut actions = Vec::new();
    for n in 0..1200_usize {
        let options = Options {
            deck: BackKind::ALL[n % BackKind::ALL.len()],
            stake: (n % 8 + 1) as u8,
            ..Options::default()
        };
        let mut run = Run::new(&format!("RUN{n}"), &options);
        for step in 0..400 {
            if step % 20 == 0 {
                let kind = JokerKind::ALL[below(&mut random, JokerKind::ALL.len())];
                run.grant_joker(kind, Edition::None);
                run.grant_dollars(50);
                for hand in Hand::ALL {
                    run.grant_levels(hand, 10);
                }
            }
            if run.phase == Phase::Over {
                break;
            }
            run.legal_actions(&mut actions);
            assert!(!actions.is_empty(), "run {n} step {step}: no action");
            // Every tenth action is the first of the list, which starts or ends a phase.
            let choice = match below(&mut random, 10) {
                0 => 0,
                _ => below(&mut random, actions.len()),
            };
            let action = actions[choice];
            let mut copy = run.clone();
            assert_eq!(run.step(action), Ok(()), "run {n} step {step}: {action:?}");
            if step % 16 == 0 {
                copy.step(action).expect("legal before");
                assert_eq!(format!("{run:?}"), format!("{copy:?}"));
            }
        }
    }
}
