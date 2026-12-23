//! Best times, solved days and the last difficulty, as one versioned JSON record,
//! and the game in progress as another.

use crate::daily::Days;
use crate::field::{CellContent, CellState, Difficulty, GameState, Minefield};
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub version: u32,
    pub difficulty: Difficulty,
    /// Best time in seconds per difficulty (beginner, intermediate, expert).
    pub best: [Option<u32>; 3],
    /// Finished games and wins per difficulty. Missing in older records.
    #[serde(default)]
    pub played: [u32; 3],
    #[serde(default)]
    pub won: [u32; 3],
    /// Daily boards solved. Missing in older records.
    #[serde(default)]
    pub days: Days,
}

/// A game in progress. One letter a square, row by row: `.` closed, `f` flagged,
/// `o` open, and a capital for the closed and flagged ones with a mine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub version: u32,
    pub difficulty: Difficulty,
    pub day: Option<u32>,
    pub width: usize,
    pub squares: String,
    pub cursor: (usize, usize),
    pub helped: u8,
    pub ms: u64,
}

impl Kept {
    /// `None` unless there is something worth keeping.
    pub fn of(f: &Minefield, ms: u64) -> Option<Self> {
        if f.game_state != GameState::Playing || f.cells_revealed == 0 {
            return None;
        }
        let squares = f.cells.iter().map(|c| match (c.state, c.content == CellContent::Mine) {
            (CellState::Hidden, false) => '.',
            (CellState::Hidden, true) => 'M',
            (CellState::Flagged, false) => 'f',
            (CellState::Flagged, true) => 'F',
            (CellState::Revealed, _) => 'o',
        });
        Some(Self {
            version: VERSION,
            difficulty: f.difficulty,
            day: f.day,
            width: f.width,
            squares: squares.collect(),
            cursor: (f.cursor_x, f.cursor_y),
            helped: f.helped,
            ms,
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, LoadError> {
        let k: Kept = serde_json::from_slice(bytes).map_err(|_| LoadError::Parse)?;
        if k.version > VERSION {
            return Err(LoadError::Newer(k.version));
        }
        Ok(k)
    }

    pub fn to_bytes(&self) -> Vec<u8> { serde_json::to_vec(self).unwrap_or_default() }

    /// The board, if it makes sense.
    pub fn board(&self) -> Option<Minefield> {
        let n = self.squares.len();
        if !(1..=crate::solver::MAX_WIDTH).contains(&self.width) || n == 0 || n > 900 || n % self.width != 0 {
            return None;
        }
        let mut f = Minefield::with_size(self.width, n / self.width, 0, self.difficulty);
        let at = |i: usize| (i % self.width, i / self.width);
        let has = |m: u8| matches!(m, b'M' | b'F');
        let mines: Vec<_> = self.squares.bytes().enumerate().filter(|(_, b)| has(*b)).map(|(i, _)| at(i)).collect();
        f.set_mines(&mines);
        for (c, b) in f.cells.iter_mut().zip(self.squares.bytes()) {
            c.state = match b {
                b'.' | b'M' => CellState::Hidden,
                b'f' | b'F' => CellState::Flagged,
                b'o' => CellState::Revealed,
                _ => return None,
            };
        }
        let count = |s: CellState| f.cells.iter().filter(|c| c.state == s).count();
        (f.flags_placed, f.cells_revealed) = (count(CellState::Flagged), count(CellState::Revealed));
        f.day = self.day;
        f.helped = self.helped;
        f.cursor_x = self.cursor.0.min(f.width - 1);
        f.cursor_y = self.cursor.1.min(f.height - 1);
        (f.safe_left() > 0 && f.cells_revealed > 0).then_some(f)
    }
}

impl Default for Saved {
    fn default() -> Self { Self { version: VERSION, difficulty: Difficulty::Beginner, best: [None; 3], played: [0; 3], won: [0; 3], days: Days::default() } }
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoadError {
    Parse,
    /// Written by a newer app version: don't overwrite it.
    Newer(u32),
}

impl Saved {
    pub fn best(&self, d: Difficulty) -> Option<u32> { self.best[d.index()] }

    /// Record a loss.
    pub fn record_loss(&mut self, d: Difficulty) { self.played[d.index()] = self.played[d.index()].saturating_add(1); }

    /// `(won, played)`.
    pub fn tally(&self, d: Difficulty) -> (u32, u32) { (self.won[d.index()], self.played[d.index()]) }

    /// Record a win. `true` if it is a new best.
    pub fn record(&mut self, d: Difficulty, secs: u32) -> bool {
        self.played[d.index()] = self.played[d.index()].saturating_add(1);
        self.won[d.index()] = self.won[d.index()].saturating_add(1);
        let slot = &mut self.best[d.index()];
        if slot.is_none_or(|b| secs < b) {
            *slot = Some(secs);
            true
        } else {
            false
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> { serde_json::to_vec(self).unwrap_or_default() }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, LoadError> {
        let mut s: Saved = serde_json::from_slice(bytes).map_err(|_| LoadError::Parse)?;
        if s.version > VERSION {
            return Err(LoadError::Newer(s.version));
        }
        s.days.tidy();
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_only_improvements() {
        let mut s = Saved::default();
        assert!(s.record(Difficulty::Expert, 300));
        assert!(!s.record(Difficulty::Expert, 300), "equal time isn't a new best");
        assert!(!s.record(Difficulty::Expert, 301));
        assert!(s.record(Difficulty::Expert, 299));
        assert_eq!(s.best(Difficulty::Expert), Some(299));
        assert_eq!(s.best(Difficulty::Beginner), None);
    }

    #[test]
    fn round_trip_and_shorter_rewrites() {
        // Regression: a shorter value written over a longer one left a trailing byte and every
        // best time read as missing. Records are replaced whole; a stale tail is a parse error.
        let mut s = Saved::default();
        s.record(Difficulty::Beginner, 100);
        let long = s.to_bytes();
        assert_eq!(Saved::from_bytes(&long).unwrap(), s);
        s.record(Difficulty::Beginner, 99);
        let short = s.to_bytes();
        assert!(short.len() < long.len());
        let mut stale = short.clone();
        stale.extend_from_slice(&long[short.len()..]);
        assert_eq!(Saved::from_bytes(&stale), Err(LoadError::Parse));
        assert_eq!(Saved::from_bytes(&short).unwrap().best(Difficulty::Beginner), Some(99));
    }

    #[test]
    fn newer_version_and_garbage_are_errors() {
        let s = Saved { version: 9, ..Saved::default() };
        assert_eq!(Saved::from_bytes(&s.to_bytes()), Err(LoadError::Newer(9)));
        assert_eq!(Saved::from_bytes(b"[]"), Err(LoadError::Parse));
    }

    #[test]
    fn tally_counts_wins_and_losses_and_old_records_still_load() {
        let mut s = Saved::default();
        s.record(Difficulty::Expert, 200);
        s.record_loss(Difficulty::Expert);
        s.record_loss(Difficulty::Beginner);
        assert_eq!((s.tally(Difficulty::Expert), s.tally(Difficulty::Beginner)), ((1, 2), (0, 1)));
        // exactly what 0.2 wrote
        let old = br#"{"version":1,"difficulty":"Intermediate","best":[12,null,null]}"#;
        let o = Saved::from_bytes(old).unwrap();
        assert_eq!((o.best(Difficulty::Beginner), o.tally(Difficulty::Beginner)), (Some(12), (0, 0)));
    }

    #[test]
    fn a_game_in_progress_comes_back_as_it_was() {
        let mut e = precursor_appkit_core::entropy::testing::XorShift(9);
        let mut f = Minefield::new(Difficulty::Expert);
        assert_eq!(Kept::of(&f, 0), None);
        f.reveal(4, 5, &mut e).unwrap();
        let hidden: Vec<usize> = (0..f.cells.len()).filter(|&i| f.cells[i].state == CellState::Hidden).collect();
        for i in [hidden[0], hidden[9]] {
            f.toggle_flag(i % f.width, i / f.width);
        }
        f.helped = 2;
        let k = Kept::of(&f, 12_345).unwrap();
        let back = Kept::from_bytes(&k.to_bytes()).unwrap();
        assert_eq!(back, k);
        let g = back.board().unwrap();
        assert_eq!(g.cells, f.cells);
        assert_eq!((g.mine_count, g.flags_placed, g.cells_revealed), (f.mine_count, f.flags_placed, f.cells_revealed));
        assert_eq!((g.cursor_x, g.cursor_y, g.helped, g.day), (f.cursor_x, f.cursor_y, 2, None));
        let d = crate::daily::board(20_810);
        assert_eq!(Kept::of(&d, 0).unwrap().board().unwrap().day, Some(20_810));
    }

    #[test]
    fn a_damaged_game_is_refused() {
        let k = Kept::of(&crate::daily::board(20_810), 0).unwrap();
        let bad = |f: &dyn Fn(&mut Kept)| {
            let mut b = k.clone();
            f(&mut b);
            b.board().is_none()
        };
        assert!(bad(&|k| k.width = 0) && bad(&|k| k.width = 13) && bad(&|k| k.width = 99));
        assert!(bad(&|k| k.squares.clear()) && bad(&|k| k.squares.replace_range(3..4, "?")));
        assert!(bad(&|k| k.squares = "o".repeat(196)) && bad(&|k| k.squares = ".".repeat(196)));
        assert!(!bad(&|k| k.cursor = (900, 900)));
        assert_eq!(Kept::from_bytes(b"{"), Err(LoadError::Parse));
    }

    #[test]
    fn records_from_before_the_daily_board_still_open() {
        let old = br#"{"version":1,"difficulty":"Expert","best":[41,null,312],"played":[7,2,9],"won":[5,0,1]}"#;
        let s = Saved::from_bytes(old).unwrap();
        assert_eq!((s.best(Difficulty::Expert), s.tally(Difficulty::Beginner), s.days.count()), (Some(312), (5, 7), 0));
    }
}
