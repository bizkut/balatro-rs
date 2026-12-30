//! The network against numbers of the trainer, written by `python/test_model.py fixture`.

use balatro_learn::{ACTIONS, Net, Observation, TOKENS};

#[test]
fn gives_the_numbers_of_the_trainer() {
    let net = Net::read(&include_bytes!("data/net.bin")[..]).expect("a network");
    assert!(net.hands && net.measure == 12);
    let mut seen = Observation::empty();
    let made_up = |i: usize| (i * 37 % 101) as f32 / 50.0 - 1.0;
    seen.tokens = std::array::from_fn(made_up);
    seen.globals = std::array::from_fn(made_up);
    seen.kinds = std::array::from_fn(|i| i as u16 * 7 + 1);
    seen.count = 9;
    let expected: Vec<f32> = include_str!("data/output.txt")
        .lines()
        .map(|line| line.parse().expect("a number"))
        .collect();
    let output = net.run(&seen);
    assert_eq!(expected.len(), ACTIONS + 2);
    let mut most = 0.0f32;
    for (i, expected) in expected.iter().enumerate() {
        // The trainer fills up the logits of missing tokens with something else.
        if (2 * seen.count..2 * TOKENS).contains(&i) {
            continue;
        }
        let others = [output.value, output.win];
        let found = *output
            .logits
            .iter()
            .chain(&others)
            .nth(i)
            .expect("a number");
        assert!(
            (found - expected).abs() < 1e-5,
            "{i}: {found}, not {expected}"
        );
        most = most.max(expected.abs());
    }
    assert!(most > 1e-3, "numbers that could be wrong");
}

#[test]
fn refuses_other_files() {
    let file = include_bytes!("data/net.bin");
    assert!(Net::read(&file[..file.len() - 1]).is_err(), "too short");
    assert!(
        Net::read(&[file.as_slice(), &[0]].concat()[..]).is_err(),
        "too long"
    );
    let mut other = file.to_vec();
    other[8] += 1;
    assert!(Net::read(&other[..]).is_err(), "another observation");
}
