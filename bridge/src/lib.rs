//! What the real game loads to play with a trained network. The interface and the format are in `README.md`.

mod answer;
pub mod ffi;
mod player;
mod read;
mod state;

pub use player::{NewRun, Player};
pub use state::read_state;
