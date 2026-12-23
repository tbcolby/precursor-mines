//! A board a day, the same on every Precursor, and the days you solved.

use crate::field::Minefield;
use crate::solver::finish;
use precursor_appkit_core::date::{Date, YearMonth};
use precursor_appkit_core::entropy::SimRng;
use serde::{Deserialize, Serialize};

/// Size of the daily board.
pub const WIDTH: usize = 14;
pub const HEIGHT: usize = 14;
/// Days kept.
pub const MAX_DAYS: usize = 1500;

/// Mines on a day: Monday is easy, Sunday is not.
pub fn mines(day: u32) -> usize { 22 + 3 * Date::from_days(day as i64).weekday() as usize }

/// The board of `day` (days since 1970), with its middle already open.
pub fn board(day: u32) -> Minefield {
    let mut f = Minefield::daily(WIDTH, HEIGHT, mines(day), day);
    let mut rng = SimRng::new(day.wrapping_mul(0x9E37_79B1) ^ 0x5EED_B0A2);
    // Never fails: `SimRng` has no way to.
    f.reveal(WIDTH / 2, HEIGHT / 2, &mut rng).ok();
    f
}

/// The board of `day` as it looks when it has been solved.
pub fn in_bloom(day: u32) -> Minefield {
    let mut f = board(day);
    finish(&mut f);
    f.check_win();
    f
}

/// Days before this are boards by number, for a device whose clock isn't set.
const FIRST_DATE: u32 = 20_000;

/// Which board to play: today's, or without a clock the first one not solved.
pub fn next(today: Option<u32>, days: &Days) -> u32 {
    today.filter(|d| *d >= FIRST_DATE).unwrap_or_else(|| (1..FIRST_DATE).find(|d| days.get(*d).is_none()).unwrap_or(1))
}

/// "Wednesday, 2 December", or "Board 3" for one without a date.
pub fn title(day: u32) -> String {
    if day < FIRST_DATE {
        return format!("Board {day}");
    }
    let d = Date::from_days(day as i64);
    let name = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][d.weekday() as usize];
    format!("{name}, {} {}", d.day, month(d.year_month()))
}

pub fn month(m: YearMonth) -> &'static str {
    const NAMES: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    ];
    NAMES[(m.month as usize).clamp(1, 12) - 1]
}

/// One solved day: `(day, seconds, tries)`. `tries` is 1 if you never dug up a
/// mine or asked for help.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Solved(pub u32, pub u16, pub u8);

/// Solved days, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Days(Vec<Solved>);

impl Days {
    /// Put a board of saved data in order: it may have been written by hand, or by a bug.
    pub fn tidy(&mut self) {
        self.0.sort_by_key(|s| s.0);
        self.0.dedup_by_key(|s| s.0);
        let extra = self.0.len().saturating_sub(MAX_DAYS);
        self.0.drain(..extra);
    }

    pub fn get(&self, day: u32) -> Option<Solved> { self.0.binary_search_by_key(&day, |s| s.0).ok().map(|i| self.0[i]) }

    /// Keep a solved day. The first time counts.
    pub fn add(&mut self, s: Solved) {
        if self.get(s.0).is_none() {
            self.0.push(s);
            self.tidy();
        }
    }

    pub fn count(&self) -> usize { self.0.len() }

    pub fn first_tries(&self) -> usize { self.0.iter().filter(|s| s.2 <= 1).count() }

    /// Days in a row up to `today`, or up to yesterday if today's is still open.
    pub fn streak(&self, today: u32) -> u32 {
        let start = if self.get(today).is_some() { today } else { today.saturating_sub(1) };
        (0..=start).rev().take_while(|d| self.get(*d).is_some()).count() as u32
    }

    /// The longest run of days ever.
    pub fn longest(&self) -> u32 {
        let (mut best, mut run, mut last) = (0, 0, None);
        for s in &self.0 {
            run = if last.is_some_and(|l: u32| l + 1 == s.0) { run + 1 } else { 1 };
            last = Some(s.0);
            best = best.max(run);
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::{CellContent, GameState};

    fn print(f: &Minefield) -> u32 {
        f.cells.iter().fold(17u32, |h, c| h.wrapping_mul(31).wrapping_add(u32::from(c.content == CellContent::Mine)))
    }

    #[test]
    fn a_day_is_the_same_everywhere_and_for_ever() {
        // 23 December 2026. If this changes, two people on two versions get two boards.
        assert_eq!(Date::from_days(20_810), Date::new(2026, 12, 23).unwrap());
        let f = board(20_810);
        assert_eq!((print(&f), f.mine_count, f.cells_revealed), GOLDEN);
        assert_ne!(print(&board(20_811)), print(&f));
    }
    const GOLDEN: (u32, usize, usize) = (3_384_110_157, 28, 63);

    #[test]
    fn a_year_of_days_can_be_solved() {
        for day in 20_800..21_166 {
            let mut f = board(day);
            assert!(f.game_state == GameState::Playing && f.cells_revealed >= 9);
            assert!(finish(&mut f), "{}", title(day));
        }
        assert_eq!((mines(20_808), mines(20_814)), (22, 40));
        assert_eq!(title(20_810), "Wednesday, 23 December");
    }

    #[test]
    fn a_solved_day_is_shown_in_flower_and_without_a_clock_boards_have_numbers() {
        let f = in_bloom(20_810);
        assert_eq!((f.game_state, f.flags_placed), (GameState::Won, f.mine_count));
        let mut d = Days::default();
        assert_eq!((next(Some(20_810), &d), next(None, &d), next(Some(3), &d)), (20_810, 1, 1));
        d.add(Solved(1, 50, 1));
        assert_eq!((next(None, &d), title(2)), (2, "Board 2".into()));
    }

    #[test]
    fn streaks_and_first_tries() {
        let mut d = Days::default();
        assert_eq!((d.streak(100), d.longest()), (0, 0));
        for (day, tries) in [(98, 1), (99, 2), (95, 1), (96, 1), (94, 1), (99, 1)] {
            d.add(Solved(day, 60, tries));
        }
        assert_eq!((d.count(), d.first_tries()), (5, 4), "a day counts once, the way it was first solved");
        assert_eq!((d.streak(100), d.streak(99), d.streak(101)), (2, 2, 0));
        assert_eq!(d.longest(), 3);
        d.add(Solved(0, 1, 1));
        assert_eq!(d.streak(0), 1);
        for day in 0..(MAX_DAYS as u32 + 50) {
            d.add(Solved(day + 200, 9, 1));
        }
        assert_eq!(d.count(), MAX_DAYS);
    }
}
