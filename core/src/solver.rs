//! Reading a board the way a careful player does, from the open numbers alone.
//!
//! Three steps, over and over, until none of them finds anything:
//! 1. a number whose mines are all known has only safe squares left around it,
//!    and one with as many squares left as mines left has only mines;
//! 2. two numbers near each other, where one's extra squares must be all mines
//!    (which also makes the other's extra squares safe);
//! 3. the count of mines left on the whole board.
//!
//! Boards are laid so that these steps finish them, so nobody ever has to guess.
//! Rows are bits in a `u32`: sets of squares are compared a row at a time.

use crate::field::{CellContent, CellState, Minefield};

/// Widest board the solver reads.
pub const MAX_WIDTH: usize = 30;

/// A square and what is sure about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sure {
    pub x: usize,
    pub y: usize,
    pub mine: bool,
}

/// What is known: open squares, and closed ones that must be mines.
pub(crate) struct Known {
    w: usize,
    h: usize,
    /// Closed and undecided.
    pub(crate) closed: Vec<u32>,
    mine: Vec<u32>,
    mines_left: i32,
}

/// The undecided squares around an open number, and the mines among them.
#[derive(Clone, Copy)]
struct Around {
    x: usize,
    y: usize,
    /// Rows `y - 1`, `y`, `y + 1`.
    rows: [u32; 3],
    left: i32,
    count: i32,
}

fn span(x: usize) -> u32 { if x == 0 { 0b11 } else { 0b111 << (x - 1) } }

impl Known {
    pub(crate) fn new(f: &Minefield) -> Self {
        let mut k = Self { w: f.width, h: f.height, closed: vec![0; f.height], mine: vec![0; f.height], mines_left: f.mine_count as i32 };
        for y in 0..f.height {
            for x in 0..f.width {
                if f.cell(x, y).state != CellState::Revealed {
                    k.closed[y] |= 1 << x;
                }
            }
        }
        k
    }

    fn around(&self, f: &Minefield, x: usize, y: usize) -> Option<Around> {
        let c = f.cell(x, y);
        let (CellState::Revealed, CellContent::Empty(n @ 1..)) = (c.state, c.content) else { return None };
        let m = span(x);
        let mut a = Around { x, y, rows: [0; 3], left: n as i32, count: 0 };
        for (i, r) in a.rows.iter_mut().enumerate() {
            let Some(yy) = (y + i).checked_sub(1).filter(|yy| *yy < self.h) else { continue };
            *r = self.closed[yy] & m;
            a.count += r.count_ones() as i32;
            a.left -= (self.mine[yy] & m).count_ones() as i32;
        }
        (a.count > 0).then_some(a)
    }

    fn mark(&mut self, y: usize, bits: u32, mine: bool, out: &mut Vec<Sure>) {
        let bits = bits & self.closed[y];
        self.closed[y] &= !bits;
        if mine {
            self.mine[y] |= bits;
            self.mines_left -= bits.count_ones() as i32;
        }
        out.extend((0..self.w).filter(|x| bits >> x & 1 == 1).map(|x| Sure { x, y, mine }));
    }

    /// Everything one round finds. Empty when the player would have to guess.
    pub(crate) fn step(&mut self, f: &Minefield) -> Vec<Sure> {
        let mut out = Vec::new();
        let mut all: Vec<Around> = Vec::new();
        for y in 0..self.h {
            for x in 0..self.w {
                let Some(a) = self.around(f, x, y) else { continue };
                if a.left == 0 || a.left == a.count {
                    for i in 0..3 {
                        if a.rows[i] != 0 {
                            self.mark(y + i - 1, a.rows[i], a.left != 0, &mut out);
                        }
                    }
                } else {
                    all.push(a);
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
        for (i, a) in all.iter().enumerate() {
            // In reading order, so the near ones come soon after.
            for b in all[i + 1..].iter().take_while(|b| b.y <= a.y + 2).filter(|b| b.x.abs_diff(a.x) <= 2) {
                for (a, b) in [(a, b), (b, a)] {
                    // Squares of `a` that aren't `b`'s, and the other way round.
                    let off = b.y as isize - a.y as isize;
                    let row = |s: &Around, i: isize| s.rows.get(i as usize).copied().filter(|_| i >= 0).unwrap_or(0);
                    let only_a: [u32; 3] = core::array::from_fn(|i| a.rows[i] & !row(b, i as isize - off));
                    if a.left - b.left != only_a.iter().map(|r| r.count_ones() as i32).sum::<i32>() {
                        continue;
                    }
                    for (i, only_a) in only_a.into_iter().enumerate() {
                        if only_a != 0 {
                            self.mark(a.y + i - 1, only_a, true, &mut out);
                        }
                        let only_b = b.rows[i] & !row(a, i as isize + off);
                        if only_b != 0 {
                            self.mark(b.y + i - 1, only_b, false, &mut out);
                        }
                    }
                    if !out.is_empty() {
                        return out;
                    }
                }
            }
        }
        let closed: i32 = self.closed.iter().map(|r| r.count_ones() as i32).sum();
        if closed > 0 && (self.mines_left == 0 || self.mines_left == closed) {
            let mine = self.mines_left != 0;
            for y in 0..self.h {
                self.mark(y, self.closed[y], mine, &mut out);
            }
        }
        out
    }
}

/// Finish `f` without guessing, from the squares that are open. `false`, with the
/// board as far as it went, if that can't be done.
pub fn finish(f: &mut Minefield) -> bool {
    let mut k = Known::new(f);
    loop {
        let found = k.step(f);
        if found.is_empty() {
            return f.safe_left() == 0;
        }
        for s in found.iter().filter(|s| !s.mine) {
            f.open_safe(s.x, s.y);
        }
        for (y, row) in k.closed.iter_mut().enumerate() {
            for x in 0..f.width {
                if f.cell(x, y).state == CellState::Revealed {
                    *row &= !(1 << x);
                }
            }
        }
        if f.safe_left() == 0 {
            return true;
        }
    }
}

/// What a player could know right now: a closed square that is sure to be safe,
/// the nearest to `(x, y)`; or a flag that is sure to be wrong. `None` if it takes
/// a guess, which boards laid by [`Minefield::lay`] never do.
pub fn hint(f: &Minefield, x: usize, y: usize) -> Option<Sure> {
    let mut k = Known::new(f);
    loop {
        let found = k.step(f);
        if found.is_empty() {
            return None;
        }
        let near = |s: &&Sure| s.x.abs_diff(x).max(s.y.abs_diff(y));
        if let Some(s) = found.iter().filter(|s| !s.mine).min_by_key(near) {
            return Some(*s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::{Difficulty, GameState};
    use crate::Entropy;
    use precursor_appkit_core::entropy::testing::XorShift;

    #[test]
    fn every_board_can_be_finished_without_guessing() {
        let mut e = XorShift(77);
        for d in Difficulty::ALL {
            let (w, h, m) = d.params();
            for n in 0..60u32 {
                let (x, y) = match n % 4 {
                    0 => (w / 2, h / 2),
                    1 => (0, 0),
                    2 => (w - 1, 2),
                    _ => (e.try_u32().unwrap() as usize % w, e.try_u32().unwrap() as usize % h),
                };
                let mut f = Minefield::new(d);
                f.reveal(x, y, &mut e).unwrap();
                assert_eq!(f.cells.iter().filter(|c| c.content == CellContent::Mine).count(), m);
                assert!(finish(&mut f), "{d:?} from {x},{y}");
                assert!(f.game_state == GameState::Won || f.safe_left() == 0);
            }
        }
    }

    #[test]
    fn hints_are_right_and_lead_to_the_end() {
        let mut e = XorShift(5);
        for d in Difficulty::ALL {
            let mut f = Minefield::new(d);
            f.reveal(3, 3, &mut e).unwrap();
            while f.game_state == GameState::Playing {
                let s = hint(&f, f.cursor_x, f.cursor_y).expect("no guess needed");
                assert!(!s.mine && !f.is_mine(s.x, s.y));
                f.reveal(s.x, s.y, &mut e).unwrap();
            }
            assert_eq!(f.game_state, GameState::Won);
        }
    }

    #[test]
    fn a_real_guess_is_not_called_sure() {
        // Two closed squares in a corner behind a 1: nobody can tell.
        let mut f = Minefield::with_size(5, 2, 1, Difficulty::Beginner);
        f.set_mines(&[(0, 0)]);
        for x in 1..5 {
            f.open_safe(x, 0);
            f.open_safe(x, 1);
        }
        assert_eq!(hint(&f, 0, 0), None);
        assert!(!finish(&mut f));
    }
}
