//! Minesweeper rules with no Xous dependencies.
//!
//! * [`field`]: grid, first-click-safe mine placement that never needs a guess (fail-closed),
//!   reveal, flood fill, flags, win/loss.
//! * [`clock`]: game time that only runs while the app is in front.
//! * [`draw`]: cell geometry as layered rectangles, so the shell can batch a board
//!   into a handful of GAM calls instead of one TextView per number.
//! * [`solver`]: reads a board by logic alone. Boards are laid so that it can finish
//!   them, and it gives the hints.
//! * [`daily`]: a board a day, and the days solved.
//! * [`saved`]: best times, solved days, and the game in progress.

pub use precursor_appkit_core::entropy::{Entropy, EntropyError};

pub mod clock;
pub mod daily;
pub mod draw;
pub mod field;
pub mod saved;
pub mod solver;

pub use field::{CellState, Difficulty, GameState, Minefield};
