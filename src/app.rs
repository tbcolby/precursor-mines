//! Key handling, saving and drawing for Minesweeper. Rules, the game clock, cell
//! geometry and the saved record live in `mines-core`.

use gam::menu::{PixelColor, Point};
use gam::GlyphStyle;
use mines_core::clock::{show, Clock};
use mines_core::daily::{self, Solved};
use mines_core::draw::{cell_ops, cell_size, changed_cells, current_signature, flower, visual, LAYERS};
use mines_core::field::{CellState, Chord, Difficulty, GameState, Minefield};
use mines_core::saved::{Kept, LoadError, Saved};
use mines_core::solver::hint;
use precursor_appkit::date::{month_grid, Date, WEEKDAYS};
use precursor_appkit::keys::Key;
use precursor_appkit::layout::ListState;
use precursor_appkit::rng::Trng;
use precursor_appkit::screen::{Screen, MARGIN};
use precursor_appkit::store::Store;

pub const DICT: &str = "mines.state";
const KEY_STATE: &str = "state";
/// The game in progress.
const KEY_GAME: &str = "game";

#[derive(PartialEq, Eq)]
pub enum Action {
    Stay,
    Leave,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Menu,
    Game,
    History,
}

/// A row of the menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Continue,
    Today,
    Level(Difficulty),
}

pub struct App {
    screen: Screen,
    store: Store,
    trng: Trng,
    tt: ticktimer_server::Ticktimer,
    view: View,
    menu: ListState,
    field: Minefield,
    clock: Clock,
    saved: Saved,
    /// Signature of what is on screen per cell (`0xFF` = nothing drawn yet).
    drawn: Vec<u8>,
    full_redraw: bool,
    last_secs: u32,
    /// Asked whether to give up the game in progress.
    pending: bool,
    wall: llio::LocalTime,
    /// The month the history shows, as months from this one.
    month: i32,
    dirty: bool,
    /// What is stored under `KEY_GAME`.
    kept: Option<Kept>,
    /// Set when saved data couldn't be used; blocks saves so it isn't overwritten.
    read_only: bool,
    status: String,
}

impl App {
    pub fn new(screen: Screen, store: Store, trng: Trng) -> Self {
        let mut app = Self {
            screen,
            store,
            trng,
            tt: ticktimer_server::Ticktimer::new().expect("mines: no ticktimer"),
            view: View::Menu,
            menu: ListState::default(),
            field: Minefield::new(Difficulty::Beginner),
            clock: Clock::default(),
            saved: Saved::default(),
            drawn: Vec::new(),
            full_redraw: true,
            last_secs: 0,
            pending: false,
            wall: llio::LocalTime::new(),
            month: 0,
            dirty: false,
            kept: None,
            read_only: false,
            status: String::new(),
        };
        app.reload();
        app
    }

    pub fn screen(&self) -> &Screen { &self.screen }

    fn now(&self) -> u64 { self.tt.elapsed_ms() }

    // ---------------------------------------------------------------- storage

    pub fn reload(&mut self) {
        self.read_only = false;
        self.saved = match self.store.read_bytes(KEY_STATE) {
            Ok(None) => Saved::default(),
            Ok(Some(bytes)) => match Saved::from_bytes(&bytes) {
                Ok(s) => s,
                Err(e) => {
                    log::error!("saved state unusable: {:?}", e);
                    self.read_only = true;
                    self.status = match e {
                        LoadError::Newer(_) => "Saved data is from a newer version; not saving".into(),
                        LoadError::Parse => "Saved data is damaged; not saving".into(),
                    };
                    Saved::default()
                }
            },
            Err(e) => {
                log::error!("couldn't read saved state: {:?}", e.kind());
                self.read_only = true;
                self.status = "Couldn't read saved data; not saving".into();
                Saved::default()
            }
        };
        self.dirty = false;
        if !self.in_progress() {
            self.load_game();
        }
        self.pick_row();
        self.draw();
    }

    /// Take up the game that was left. One that can't be read is let go: it is one game.
    fn load_game(&mut self) {
        self.kept = self.store.read_bytes(KEY_GAME).ok().flatten().and_then(|b| Kept::from_bytes(&b).ok());
        if let Some((k, f)) = self.kept.as_ref().and_then(|k| Some((k, k.board()?))) {
            self.clock = Clock::kept(k.ms);
            self.field = f;
            self.drawn.clear();
        }
    }

    fn save_game(&mut self) {
        let now = Kept::of(&self.field, self.clock.elapsed_ms(self.now()));
        if now == self.kept {
            return;
        }
        let done = match &now {
            Some(k) => self.store.write_bytes(KEY_GAME, &k.to_bytes()),
            None => self.store.delete(KEY_GAME),
        };
        match done {
            Ok(()) => self.kept = now,
            Err(e) => log::error!("couldn't keep the game: {:?}", e.kind()),
        }
    }

    /// Today, in days since 1970, if the clock is set.
    fn today(&mut self) -> Option<u32> { self.wall.get_local_time_ms().map(|ms| Date::from_epoch_ms(ms).to_days() as u32) }

    fn daily(&mut self) -> u32 {
        let today = self.today();
        daily::next(today, &self.saved.days)
    }

    fn rows(&mut self) -> Vec<Row> {
        let on = self.in_progress();
        // One row is enough when the open game is today's.
        let day = self.daily();
        let today = !(on && self.field.day == Some(day));
        on.then_some(Row::Continue).into_iter().chain(today.then_some(Row::Today)).chain(Difficulty::ALL.map(Row::Level)).collect()
    }

    /// Start the menu on what you most likely want.
    fn pick_row(&mut self) {
        let day = self.daily();
        let want = if self.in_progress() {
            Row::Continue
        } else if self.saved.days.get(day).is_none() {
            Row::Today
        } else {
            Row::Level(self.saved.difficulty)
        };
        self.menu.selected = self.rows().iter().position(|r| *r == want).unwrap_or(0);
        self.menu.top = 0;
    }

    /// Everything, on leaving.
    pub fn save(&mut self) {
        self.save_game();
        self.save_record();
    }

    fn save_record(&mut self) {
        if !self.dirty || self.read_only {
            return;
        }
        match self.store.write_bytes(KEY_STATE, &self.saved.to_bytes()) {
            Ok(()) => self.dirty = false,
            Err(e) => {
                log::error!("save failed: {:?}", e.kind());
                self.status = "Save failed".into();
            }
        }
    }

    // ------------------------------------------------------------------ input

    pub fn on_key(&mut self, key: Key) -> Action {
        let action = match self.view {
            View::Menu => self.menu_key(key),
            View::Game => {
                self.game_key(key);
                Action::Stay
            }
            View::History => {
                match key {
                    Key::Left => self.month -= 1,
                    Key::Right => self.month = (self.month + 1).min(0),
                    _ => self.view = View::Menu,
                }
                Action::Stay
            }
        };
        if action == Action::Stay {
            self.draw();
        }
        action
    }

    fn menu_key(&mut self, key: Key) -> Action {
        let rows = self.rows();
        let asked = std::mem::take(&mut self.pending);
        self.status.clear();
        match key {
            k if k.is_back() => return Action::Leave,
            Key::Up => self.menu.step(-1, rows.len(), rows.len()),
            Key::Down => self.menu.step(1, rows.len(), rows.len()),
            Key::Enter | Key::Char(' ') => self.choose(rows[self.menu.selected.min(rows.len() - 1)], asked),
            Key::Char(c @ '1'..='3') => self.choose(Row::Level(Difficulty::ALL[c as usize - '1' as usize]), asked),
            Key::Char('t') | Key::Char('T') => self.choose(Row::Today, asked),
            Key::Char('h') | Key::Char('H') => {
                self.month = 0;
                self.view = View::History;
            }
            _ => {}
        }
        Action::Stay
    }

    /// Play what a row of the menu says. Asks first if that would lose a game in progress.
    fn choose(&mut self, row: Row, asked: bool) {
        let day = self.daily();
        let same_day = row == Row::Today && self.field.day == Some(day);
        if self.in_progress() && (row == Row::Continue || same_day) {
            let now = self.now();
            self.clock.resume(now);
            self.open_board();
            return;
        }
        if self.in_progress() && !asked {
            self.pending = true;
            self.menu.selected = self.rows().iter().position(|r| *r == row).unwrap_or(0);
            self.status = "This gives up the game you left open. Press again to go ahead.".into();
            return;
        }
        match row {
            Row::Today => self.start_daily(day, 0),
            Row::Level(d) => self.start_game(d),
            Row::Continue => {}
        }
    }

    fn open_board(&mut self) {
        self.pending = false;
        self.drawn.clear();
        self.full_redraw = true;
        self.view = View::Game;
    }

    fn start_game(&mut self, d: Difficulty) {
        self.field = Minefield::new(d);
        self.clock.reset();
        self.status.clear();
        self.open_board();
        if self.saved.difficulty != d {
            self.saved.difficulty = d;
            self.dirty = true;
        }
    }

    /// The board of `day`, or the way it looked at the end if it is solved.
    fn start_daily(&mut self, day: u32, helped: u8) {
        self.clock.reset();
        self.status.clear();
        if let Some(Solved(_, secs, tries)) = self.saved.days.get(day) {
            self.field = daily::in_bloom(day);
            self.clock = Clock::kept(secs as u64 * 1000);
            let how = if tries <= 1 { ", at the first try" } else { "" };
            self.status = format!("Solved in {}{how}.", show(secs as u32));
        } else {
            self.field = daily::board(day);
            self.field.helped = helped;
            let now = self.now();
            self.clock.start(now);
        }
        self.open_board();
    }

    fn in_progress(&self) -> bool { self.field.game_state == GameState::Playing && self.field.cells_revealed > 0 }

    /// Back to the menu. The game waits there.
    fn back_to_menu(&mut self) {
        let now = self.now();
        self.clock.pause(now);
        self.status.clear();
        self.view = View::Menu;
        self.pick_row();
    }

    /// Start over. Asks for a second press if a game is under way.
    fn restart(&mut self) {
        if self.in_progress() && !std::mem::replace(&mut self.pending, true) {
            self.status = "Give up this game? Press R again.".into();
            return;
        }
        match self.field.day {
            // Digging up a mine already said that this try is over.
            Some(d) => self.start_daily(d, self.field.helped.saturating_add(1)),
            None => self.start_game(self.field.difficulty),
        }
    }

    fn game_key(&mut self, key: Key) {
        let state = self.field.game_state;
        let over = matches!(state, GameState::Won | GameState::Lost);
        if key.is_back() || matches!(key, Key::Char('q') | Key::Char('Q')) {
            return self.back_to_menu();
        }
        if state == GameState::Won && self.field.day.is_some() {
            // Solved. There is one a day.
            if matches!(key, Key::Enter | Key::Char(' ')) {
                self.back_to_menu();
            }
            return;
        }
        if matches!(key, Key::Char('r') | Key::Char('R')) || (over && matches!(key, Key::Enter | Key::Char(' '))) {
            return self.restart();
        }
        // any other key cancels a pending confirmation
        self.pending = false;
        if state == GameState::Lost && matches!(key, Key::Char('u') | Key::Char('U')) {
            self.field.take_back();
            let now = self.now();
            self.clock.resume(now);
            self.status = "Taken back. Careful, now.".into();
            return;
        }
        if over {
            return;
        }
        self.status.clear();
        match key {
            Key::Up => self.field.move_cursor(0, -1),
            Key::Down => self.field.move_cursor(0, 1),
            Key::Left => self.field.move_cursor(-1, 0),
            Key::Right => self.field.move_cursor(1, 0),
            Key::Char('f') | Key::Char('F') => {
                let (x, y) = (self.field.cursor_x, self.field.cursor_y);
                self.field.toggle_flag(x, y);
            }
            Key::Char('h') | Key::Char('H') | Key::Char('?') => self.hint(),
            Key::Enter | Key::Char(' ') => self.dig(),
            _ => {}
        }
    }

    /// Point at a square that is sure to be safe.
    fn hint(&mut self) {
        if self.field.game_state != GameState::Playing {
            return; // the board already says what to do
        }
        let Some(s) = hint(&self.field, self.field.cursor_x, self.field.cursor_y) else {
            self.status = "Nothing is sure from here.".into();
            return;
        };
        (self.field.cursor_x, self.field.cursor_y) = (s.x, s.y);
        self.field.helped = self.field.helped.saturating_add(1);
        self.status = if self.field.cell(s.x, s.y).state == CellState::Flagged {
            "This flag is wrong. The square is safe.".into()
        } else {
            "This one is safe. The numbers around it say so.".into()
        };
    }

    fn dig(&mut self) {
        let (x, y) = (self.field.cursor_x, self.field.cursor_y);
        match self.field.cell(x, y).state {
            CellState::Hidden => {}
            CellState::Flagged => {
                self.status = "Flagged. F takes the flag off.".into();
                return;
            }
            CellState::Revealed => {
                match self.field.chord(x, y) {
                    Chord::Opened => self.settle(),
                    Chord::FlagsDontMatch { need, have } if have < need => {
                        self.status = format!("Flag {} more around this {need} first.", need - have);
                    }
                    Chord::FlagsDontMatch { need, .. } => self.status = format!("Too many flags around this {need}."),
                    Chord::Nothing => {}
                }
                return;
            }
        }
        let was_ready = self.field.game_state == GameState::Ready;
        let now = self.now();
        match self.field.reveal(x, y, &mut self.trng) {
            Ok(true) => {
                // The clock starts on the first cell actually opened, not on a refused key press.
                if was_ready {
                    self.clock.start(now);
                }
            }
            Ok(false) => {}
            Err(_) => {
                self.status = "TRNG error: no board generated".into();
                return;
            }
        }
        self.settle();
    }

    /// After a dig: stop the clock, record the result and say so if the game just ended.
    fn settle(&mut self) {
        let now = self.now();
        let d = self.field.difficulty;
        let helped = self.field.helped > 0;
        match self.field.game_state {
            GameState::Won => {
                self.clock.pause(now);
                let secs = self.clock.secs(now);
                let time = show(secs);
                self.status = if let Some(day) = self.field.day {
                    self.saved.days.add(Solved(day, secs as u16, self.field.helped.saturating_add(1)));
                    if helped { format!("Solved in {time}.") } else { format!("Solved in {time}, at the first try!") }
                } else if helped {
                    format!("Every mine found in {time}, with some help.")
                } else {
                    let first = self.saved.best(d).is_none();
                    match (self.saved.record(d, secs), first) {
                        (true, false) => format!("You win! {time}, a new best."),
                        _ => format!("You win! Every mine found in {time}."),
                    }
                };
            }
            GameState::Lost => {
                self.clock.pause(now);
                if self.field.day.is_none() && !helped {
                    self.saved.record_loss(d);
                }
                self.status = "Boom! That was a mine.".into();
            }
            _ => return,
        }
        // Stored at the next tick, so that the end shows at once.
        self.dirty = true;
    }

    // --------------------------------------------------------------- lifecycle

    pub fn on_foreground(&mut self) {
        self.screen.refresh_size();
        if self.view == View::Game && self.field.game_state == GameState::Playing {
            let now = self.now();
            self.clock.resume(now);
        }
        self.full_redraw = true;
        self.draw();
    }

    pub fn on_background(&mut self) {
        let now = self.now();
        self.clock.pause(now);
        self.save();
    }

    pub fn on_tick(&mut self) {
        if self.view == View::Game && self.dirty {
            self.save();
        }
        if self.view == View::Game && self.clock.is_running() {
            let secs = self.clock.secs(self.now());
            if secs != self.last_secs {
                self.draw_status();
                self.screen.flush();
            }
        }
    }

    pub fn redraw(&mut self) {
        self.full_redraw = true;
        self.draw();
    }

    // ---------------------------------------------------------------- drawing

    pub fn draw(&mut self) {
        match self.view {
            View::Menu => self.draw_menu(),
            View::History => self.draw_history(),
            View::Game => self.draw_game(),
        }
        self.screen.flush();
    }

    fn draw_menu(&mut self) {
        let day = self.daily();
        let today = self.today();
        let rows = self.rows();
        let s = &self.screen;
        s.clear();
        let top = s.header("Minesweeper");
        let bottom = s.footer("⏎ start  1-3 levels  H history  Backspace exit");
        let solved = self.saved.days.get(day);
        let items: Vec<String> = rows
            .iter()
            .map(|r| match r {
                Row::Continue => {
                    let what = self.field.day.map_or(self.field.difficulty.label().to_string(), daily::title);
                    format!("Go on: {what}, {} to find", self.field.safe_left())
                }
                Row::Today => match solved {
                    Some(x) => format!("{}, solved in {}", daily::title(day), show(x.1 as u32)),
                    None => format!("{}, {} mines", daily::title(day), daily::mines(day)),
                },
                Row::Level(d) => {
                    let (w, h, m) = d.params();
                    let best = self.saved.best(*d).map(|t| format!(", best {}", show(t))).unwrap_or_default();
                    format!("{}  {w}x{h}, {m} mines{best}", d.label())
                }
            })
            .collect();
        let row = s.line_height(GlyphStyle::Regular) + 4;
        let list_end = top + row * items.len() as isize + 2;
        s.list(top, list_end, &items, &self.menu);

        // A small field part way through, then the rules.
        let demo = Minefield::demo();
        let cs = ((s.size().x - 2 * 12) / demo.width as isize).min(26);
        let (ox, oy) = ((s.size().x - cs * demo.width as isize) / 2, list_end + 10);
        let mut y = oy + cs * demo.height as isize + 10;
        if y + 60 < bottom {
            let all: Vec<usize> = (0..demo.width * demo.height).collect();
            draw_cells(s, &demo, &all, cs as i32, ox, oy);
        } else {
            y = oy;
        }
        let streak = today.map_or(0, |t| self.saved.days.streak(t));
        let news = if !self.status.is_empty() {
            self.status.clone()
        } else if today.is_none() {
            "Set the clock and there is a new board every day, the same for everybody.".into()
        } else {
            match (streak, solved.is_some()) {
                (0, _) => "A new board every day, the same for everybody.".into(),
                (n, true) => format!("{n} day{} in a row. The next board comes tomorrow.", if n == 1 { "" } else { "s" }),
                (n, false) => format!("{n} day{} in a row. Today's board is waiting.", if n == 1 { "" } else { "s" }),
            }
        };
        y = s.para(y, bottom, GlyphStyle::Bold, &news) + 4;
        for line in [
            "Open every square that has no mine under it. A number says how many mines touch it, corners included.",
            "F puts a flag on a mine. When a number has all its flags, Enter on it opens the rest around it.",
            "You never have to guess: the numbers always tell.",
        ] {
            if y + 34 < bottom {
                y = s.para(y, bottom, GlyphStyle::Regular, line) + 2;
            }
        }
        self.full_redraw = true;
    }

    /// The daily boards solved, by month, and the best times.
    fn draw_history(&mut self) {
        let today = self.today();
        let s = &self.screen;
        s.clear();
        let top = s.header("History");
        let bottom = s.footer("←→ month  any other key: back");
        let days = &self.saved.days;
        let mut y = top;
        if let Some(today) = today {
            let date = Date::from_days(today as i64);
            let ym = date.add_months(self.month).year_month();
            y = s.para(y, bottom, GlyphStyle::Bold, &format!("{} {}", daily::month(ym), ym.year));
            let cw = (s.size().x - 2 * MARGIN) / 7;
            for (i, w) in WEEKDAYS.iter().enumerate() {
                let x = MARGIN + i as isize * cw;
                s.text_in(Point::new(x + 3, y), Point::new(x + cw - 1, y + 14), GlyphStyle::Small, w);
            }
            y += 16;
            let weeks = month_grid(ym);
            let weeks = weeks.iter().filter(|w| w.iter().any(|d| d.is_some()));
            let mut dark: Vec<(Point, Point)> = Vec::new();
            let mut eyes: Vec<(Point, Point)> = Vec::new();
            for week in weeks {
                for (i, d) in week.iter().enumerate() {
                    let Some(d) = d else { continue };
                    let (x, n) = (MARGIN + i as isize * cw, Date { day: *d, ..ym.first_day() }.to_days() as u32);
                    s.text_in(Point::new(x + 3, y + 2), Point::new(x + 18, y + 14), GlyphStyle::Small, &d.to_string());
                    if let Some(Solved(_, _, tries)) = days.get(n) {
                        // In full flower for a first try, small otherwise.
                        let cs = if tries <= 1 { 28 } else { 16 };
                        let (fx, fy) = (x + cw - 30 + (28 - cs) / 2, y + 2 + (28 - cs) / 2);
                        let at = |r: (i32, i32, i32, i32)| {
                            (Point::new(fx + r.0 as isize, fy + r.1 as isize), Point::new(fx + r.2 as isize, fy + r.3 as isize))
                        };
                        let (petals, eye) = flower(cs as i32);
                        dark.extend(petals.into_iter().map(at));
                        eyes.push(at(eye));
                    }
                    let edge = if n == today { 2 } else { 1 };
                    if n <= today {
                        s.frame(Point::new(x, y), Point::new(x + cw - 3, y + 31), edge);
                    }
                }
                y += 34;
            }
            s.fill_rects(dark, PixelColor::Dark);
            s.fill_rects(eyes, PixelColor::Light);
            y += 4;
            let line = match (days.count(), days.streak(today)) {
                (0, _) => "Solve a daily board and a flower grows here.".to_string(),
                (n, run) => format!("{run} in a row, {} at most. {} of {n} at the first try.", days.longest(), days.first_tries()),
            };
            y = s.para(y, bottom, GlyphStyle::Regular, &line) + 8;
        } else {
            let n = days.count();
            let line = format!("Boards solved: {n}, {} at the first try. Set the clock to see them by day.", days.first_tries());
            y = s.para(y, bottom, GlyphStyle::Regular, &line) + 8;
        }
        for d in Difficulty::ALL {
            let (won, played) = self.saved.tally(d);
            let line = match (self.saved.best(d), played) {
                (Some(t), n) => format!("best {}, won {won} of {n}", show(t)),
                (None, 0) => "not played yet".into(),
                (None, n) => format!("not won yet in {n}"),
            };
            s.text_in(Point::new(MARGIN, y), Point::new(110, y + 17), GlyphStyle::Bold, d.label());
            s.text_in(Point::new(112, y), Point::new(s.size().x - MARGIN, y + 17), GlyphStyle::Regular, &line);
            y += 19;
        }
        self.full_redraw = true;
    }

    /// Board geometry: `(cell px, origin x, origin y)`.
    fn geometry(&self) -> (i32, isize, isize) {
        let size = self.screen.size();
        let top = self.screen.line_height(GlyphStyle::Bold) + 4;
        let bottom = size.y - self.screen.line_height(GlyphStyle::Small) - 4;
        let cs = cell_size(size.x as i32 - 2, (bottom - top) as i32, self.field.width, self.field.height);
        let ox = (size.x - (self.field.width as i32 * cs) as isize) / 2;
        (cs, ox.max(0), top)
    }

    fn draw_status(&mut self) {
        let s = &self.screen;
        let size = s.size();
        let h = s.line_height(GlyphStyle::Bold);
        s.fill(Point::new(0, 0), Point::new(size.x - 1, h + 2), PixelColor::Light);
        let secs = self.clock.secs(self.tt.elapsed_ms());
        self.last_secs = secs;
        let left = self.field.mines_remaining().max(0);
        let mines = format!("{left} mine{}", if left == 1 { "" } else { "s" });
        s.text_in(Point::new(4, 2), Point::new(80, h + 2), GlyphStyle::Bold, &mines);
        s.text_centered(Point::new(82, 2), Point::new(size.x - 82, h + 2), GlyphStyle::Bold, self.field.name());
        s.text_right(Point::new(size.x - 4, 2), 70, GlyphStyle::Bold, &show(secs));

        // Under the board: what just happened, and what to do next.
        let (cs, _, oy) = self.geometry();
        let hint_h = s.line_height(GlyphStyle::Small);
        let (y0, y1) = (oy + (self.field.height as i32 * cs) as isize + 3, size.y - hint_h - 4);
        s.fill(Point::new(0, y0), Point::new(size.x - 1, size.y - 1), PixelColor::Light);
        let over = matches!(self.field.game_state, GameState::Won | GameState::Lost);
        let left = self.field.safe_left();
        let plural = if left == 1 { "" } else { "s" };
        let (won, played) = self.saved.tally(self.field.difficulty);
        let (first, second) = match self.field.game_state {
            GameState::Ready => ("Dig anywhere to start.".to_string(), "The first square is always safe.".to_string()),
            GameState::Playing => (format!("{left} safe square{plural} to go"), String::new()),
            GameState::Won if self.field.day.is_some() => (String::new(), "The next board comes tomorrow.".into()),
            GameState::Won => match self.saved.best(self.field.difficulty) {
                Some(b) => (String::new(), format!("Best {}. Won {won} of {played}.", show(b))),
                None => (String::new(), "Without help it counts for your best time.".into()),
            },
            GameState::Lost => {
                (String::new(), format!("{left} safe square{plural} to go. U takes it back, but then the time won't count."))
            }
        };
        let first = if self.status.is_empty() { first } else { self.status.clone() };
        if y1 - y0 >= 20 {
            let y = s.para(y0 + 4, y1, GlyphStyle::Bold, &first);
            if !second.is_empty() {
                s.para(y, y1, GlyphStyle::Regular, &second);
            }
        }
        let keys = match self.field.game_state {
            GameState::Won if self.field.day.is_some() => "⏎ or Backspace menu",
            GameState::Lost => "⏎ start over  U take it back  Backspace menu",
            _ if over => "⏎ new game  Backspace menu",
            _ => "⏎ dig  F flag  H hint  R start over  Backspace menu",
        };
        s.text_in(Point::new(4, size.y - hint_h - 2), Point::new(size.x - 4, size.y - 1), GlyphStyle::Small, keys);
    }

    fn draw_game(&mut self) {
        let (cs, ox, oy) = self.geometry();
        let cells = self.field.width * self.field.height;
        if self.full_redraw || self.drawn.len() != cells {
            self.screen.clear();
            self.drawn = vec![0xFF; cells];
            self.full_redraw = false;
            // the board's edge, so opened squares at the side still look like part of it
            let (w, h) = (self.field.width as isize * cs as isize, self.field.height as isize * cs as isize);
            self.screen.frame(Point::new((ox - 1).max(0), oy - 1), Point::new(ox + w, oy + h), 1);
        }
        self.draw_status();

        // Only cells whose picture changed.
        let changed = changed_cells(&self.field, &self.drawn);
        draw_cells(&self.screen, &self.field, &changed, cs, ox, oy);
        for i in changed {
            self.drawn[i] = current_signature(&self.field, i);
        }
    }
}

/// Draw cells `which` of `f` with its corner at `(ox, oy)`, one batched call per layer.
fn draw_cells(s: &Screen, f: &Minefield, which: &[usize], cs: i32, ox: isize, oy: isize) {
    let mut layers: Vec<Vec<(Point, Point)>> = vec![Vec::new(); LAYERS as usize];
    for &i in which {
        let (cx, cy) = (i % f.width, i / f.width);
        let (bx, by) = (ox + cx as isize * cs as isize, oy + cy as isize * cs as isize);
        let cursor = (cx, cy) == (f.cursor_x, f.cursor_y) && f.game_state != GameState::Lost;
        for (layer, (x0, y0, x1, y1)) in cell_ops(visual(f, cx, cy), cs, cursor) {
            layers[layer as usize].push((
                Point::new(bx + x0 as isize, by + y0 as isize),
                Point::new(bx + x1 as isize, by + y1 as isize),
            ));
        }
    }
    for (n, rects) in layers.into_iter().enumerate() {
        if !rects.is_empty() {
            s.fill_rects(rects, if n % 2 == 0 { PixelColor::Light } else { PixelColor::Dark });
        }
    }
}
