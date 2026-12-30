//! Replays complete runs of the real game: starts from the seed, repeats every recorded action and compares the
//! complete state before each one. `BALATRO_ORACLE` is a directory with `trace*.jsonl` files or one such file.

mod common;

use balatro_exact::Options;
use common::replay::{read, replay};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[test]
fn replays_whole_runs() {
    let Some(path) = std::env::var_os("BALATRO_ORACLE").map(PathBuf::from) else {
        println!("skipped: BALATRO_ORACLE is not set");
        return;
    };
    let is_trace = |p: &PathBuf| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("trace") && name.ends_with(".jsonl")
    };
    let mut files = vec![path.clone()];
    if path.is_dir() {
        files = std::fs::read_dir(&path)
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
    }
    files.retain(is_trace);
    files.sort();
    let mut failures = BTreeMap::new();
    for file in &files {
        let (mut runs, mut states, mut total) = (0, 0, 0);
        for mut recording in read(file) {
            let (equal, failure) = replay(&mut recording);
            runs += 1;
            states += equal;
            total += recording.lines.len();
            if let Some(failure) = failure {
                let Options { deck, stake, .. } = &recording.options;
                let name = format!(
                    "{} {} {deck:?} stake {stake}",
                    file.display(),
                    recording.seed
                );
                failures.insert(name, failure);
            }
        }
        println!(
            "{}: {runs} runs, {states} of {total} states equal",
            file.display()
        );
    }
    let list: Vec<String> = failures.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    assert!(
        list.is_empty(),
        "{} runs differ\n{}",
        list.len(),
        list.join("\n")
    );
}
