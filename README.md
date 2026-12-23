# Precursor Minesweeper

Minesweeper for [Precursor](https://precursor.dev) that never makes you guess, with a new board every day, the same for everybody.

Version 0.3. Not tested on a real device; it has been played on Xous in an emulator. `capture.py` is written but unrun.

## Features

- **No guessing.** Every board can be finished from the first dig by reading the numbers. The app plays each new layout through with its own solver; where the solver gets stuck, one mine moves and it tries again.
- **Today's board.** 14x14, laid from the date, so two people with a Precursor get the same one. Mondays have 22 mines, Sundays 40. You can start it over, but only the first solve counts. Without a clock there are numbered boards instead.
- **A garden of days.** A win turns the mines into flowers, and a solved day puts a flower in the calendar: a large one if you did it at the first try without help, a small one otherwise. It also shows your days in a row.
- **The game waits for you.** Leave in the middle and it is there when you come back, even after switching the device off.
- Hints: H moves to a square that is sure to be safe, or tells you that a flag is wrong.
- After a loss, U takes the last dig back and you play on. A game with a hint or a dig taken back doesn't count for the best times.
- Three levels: Beginner 9x9 with 10 mines, Intermediate 16x16 with 40, Expert 16x20 with 60. The first dig and its eight neighbours are always safe.
- When a number has as many flags next to it as it says, Enter on it digs the rest of its neighbours. A wrong flag there costs you the game, as on the desktop.
- A clock that counts only while the game is in front, and stops exactly at the winning or losing move.
- Best time, wins and games played for each level.

## Keys

Every screen leaves with Backspace or F4 (the `∴` menu key belongs to the OS).

| Screen | Keys |
|--------|------|
| Menu | Up/Down, Enter or Space start, T today's board, 1-3 pick a level, H history, Backspace/F4 leave the app |
| Game | Arrows move, Enter or Space dig (on a number: open around it), F flag, H hint, R twice starts over, Q / Backspace / F4 menu |
| Lost | U take it back, Enter, Space or R start over, Q / Backspace / F4 menu |
| Won | Enter, Space or R new game (after today's board: menu), Q / Backspace / F4 menu |
| History | Left/Right month, any other key back |

Starting another board while one is open asks for a second press.

## Storage

Dictionary `mines.state`:

- `state`: a versioned JSON record with the best times, wins, games played, solved days (up to 1500) and last level. A record that can't be read or is from a newer version is left alone and the app doesn't save over it. Records from 0.2 open as they are.
- `game`: the game in progress, where the mines are included. Gone once it is finished.

Both are written about a second after a game ends, on losing focus and on leaving, and only when they changed. They are read again when the set of open PDDB bases changes.

## Layout

```
core/          mines-core: field, solver, daily, clock, draw (cell rectangles), saved
src/main.rs    registration, 1 Hz pump, message routing
src/app.rs     keys -> core, saving, drawing
```

Building: `bin/integrate --xous-root <xous-core> --grade <this repo>` from [xous-dev-toolkit](https://github.com/tbcolby/xous-dev-toolkit). Host tests: `cd core && cargo test` (43 tests). Manifest: `manifest-fragment.json`, key `mines` (GAM app name `gam::APP_NAME_MINES`).

## Fixed from the 0.1 audit

- The flood-fill borrow error (E0502/E0506) that stopped the crate compiling, and its dead re-check.
- Best time understated: the clock is now stopped at the winning move instead of reading the previous key press's time.
- Clock froze while thinking (no timer): 1 Hz pump, stopped on Background; background time no longer counts.
- Clock started on a key press that dug nothing (a flagged cell); it now starts on the first cell actually opened.
- Whole-board redraw per key (one IPC per cell plus one TextView per number): now changed cells only, batched.
- TRNG failure no longer becomes `0`; it shows an error and no board is made.
- `UxType::Chat` and a hard-coded 336x536 layout: framebuffer app sized from the canvas.
- Best-times JSON corrupted by shorter rewrites (no `set_len`): the key is replaced whole.
- Quit terminated the process; it now leaves via `relinquish_focus`.

## Limitations

- Mines are drawn from the hardware TRNG, but moving some to avoid guesses means that not every layout is equally likely.
- The solver uses single numbers, pairs of numbers and the count of mines left. Boards that need cleverer reasoning than that are never dealt.
- A day's board depends on the solver, so changing it changes the boards. A test pins one day.
- The cell size is chosen to fit the canvas, so Expert cells are about 21 px; digits are drawn with a 3x5 pixel font.
- "True random" means the Precursor TRNG as exposed by the OS; this app doesn't test it.

## Author

Made by Tyler Colby, [Colby's Data Movers, LLC](https://colbysdatamovers.com). Apache-2.0, see [LICENSE](LICENSE).
