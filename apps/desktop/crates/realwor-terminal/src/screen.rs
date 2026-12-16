//! VT/ANSI terminal screen state.
//!
//! The byte-level state machine is the `vte` crate (the same parser used by
//! Alacritty); the screen model — grid, scrollback, cursor, pen, modes and
//! escape-sequence semantics — is owned by this crate.
//!
//! Feed raw PTY bytes with [`TerminalScreen::feed`] and read a point-in-time
//! copy with [`TerminalScreen::snapshot`]. Feeding is incremental: a sequence
//! or a UTF-8 character split across two `feed` calls is handled correctly.

use std::collections::VecDeque;

use unicode_width::UnicodeWidthChar;
use vte::{Params, Parser, Perform};

/// Default number of lines kept in the scrollback buffer (above the visible screen).
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;

/// Hard upper bound for scrollback lines accepted by [`TerminalScreen`].
pub const MAX_SCROLLBACK_LINES: usize = 1_000_000;

/// Maximum row or column count accepted by the screen and PTY layers.
pub const MAX_DIMENSION: usize = 1000;

/// A terminal color as requested by the application.
///
/// `Indexed(0..=15)` are the standard/bright ANSI colors, `Indexed(16..=255)`
/// are the 256-color palette entries, and `Rgb` is a 24-bit truecolor value.
/// Mapping `Default` and the indices to concrete theme colors is left to the
/// renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Color {
    /// The terminal's default foreground/background.
    #[default]
    Default,
    /// Palette index (0-255).
    Indexed(u8),
    /// 24-bit RGB.
    Rgb(u8, u8, u8),
}

/// Text attributes set by SGR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attrs {
    /// SGR 1 (bold / increased intensity).
    pub bold: bool,
    /// SGR 2 (dim / decreased intensity).
    pub dim: bool,
    /// SGR 3 (italic).
    pub italic: bool,
    /// SGR 4 / 21 (underline).
    pub underline: bool,
    /// SGR 5 / 6 (blink).
    pub blink: bool,
    /// SGR 7 (reverse video).
    pub inverse: bool,
    /// SGR 8 (concealed).
    pub hidden: bool,
    /// SGR 9 (strikethrough).
    pub strikethrough: bool,
}

/// One screen cell.
///
/// A double-width glyph (CJK, emoji with width 2) occupies two cells: the glyph
/// is stored in the left cell (`wide_tail == false`) and the right cell has
/// `wide_tail == true` and `ch == ' '`. Renderers should draw the left cell's
/// glyph across both columns and skip `wide_tail` cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The character in this cell; `' '` for an empty cell.
    pub ch: char,
    /// Foreground color.
    pub fg: Color,
    /// Background color.
    pub bg: Color,
    /// Text attributes.
    pub attrs: Attrs,
    /// `true` when this cell is the trailing column of a wide glyph in the cell to its left.
    pub wide_tail: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self::blank()
    }
}

impl Cell {
    /// A blank cell with default colors and attributes.
    pub const fn blank() -> Self {
        Cell {
            ch: ' ',
            fg: Color::Default,
            bg: Color::Default,
            attrs: Attrs {
                bold: false,
                dim: false,
                italic: false,
                underline: false,
                blink: false,
                inverse: false,
                hidden: false,
                strikethrough: false,
            },
            wide_tail: false,
        }
    }

    /// `true` when the cell is blank and has no styling at all.
    pub fn is_blank(&self) -> bool {
        self.ch == ' '
            && self.fg == Color::Default
            && self.bg == Color::Default
            && self.attrs == Attrs::default()
            && !self.wide_tail
    }
}

/// Cursor state included in a [`TerminalSnapshot`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CursorState {
    /// Zero-based row in the visible grid.
    pub row: usize,
    /// Zero-based column in the visible grid.
    pub col: usize,
    /// Whether the cursor should be drawn (DECTCEM, `CSI ? 25 h/l`).
    pub visible: bool,
    /// The cursor is logically past the last column and will wrap on the next printable character.
    pub pending_wrap: bool,
}

/// Terminal modes tracked by the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenModes {
    /// The alternate screen buffer is active (`CSI ? 47/1047/1049 h`).
    pub alternate_screen: bool,
    /// DECAWM autowrap (`CSI ? 7 h/l`); on by default.
    pub autowrap: bool,
    /// DECOM origin mode (`CSI ? 6 h/l`).
    pub origin: bool,
    /// IRM insert mode (`CSI 4 h/l`).
    pub insert: bool,
    /// DECTCEM cursor visibility (`CSI ? 25 h/l`); on by default.
    pub cursor_visible: bool,
    /// DECCKM application cursor keys (`CSI ? 1 h/l`). The screen only records it; the
    /// caller decides whether arrow keys should be sent as `ESC O A` or `ESC [ A`.
    pub application_cursor_keys: bool,
    /// Bracketed paste (`CSI ? 2004 h/l`). The screen only records it.
    pub bracketed_paste: bool,
    /// Cursor blink (`CSI ? 12 h/l`).
    pub cursor_blink: bool,
}

impl Default for ScreenModes {
    fn default() -> Self {
        ScreenModes {
            alternate_screen: false,
            autowrap: true,
            origin: false,
            insert: false,
            cursor_visible: true,
            application_cursor_keys: false,
            bracketed_paste: false,
            cursor_blink: false,
        }
    }
}

/// A point-in-time copy of the visible screen, safe to hand to a UI thread.
///
/// `cells` is row-major with `rows * cols` entries. The copy contains only the
/// visible grid; use [`TerminalScreen::scrollback`] (or [`crate::PtySession::scrollback`])
/// to fetch history separately so polling the screen stays cheap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSnapshot {
    /// Number of visible rows.
    pub rows: usize,
    /// Number of visible columns.
    pub cols: usize,
    /// Row-major visible cells (`rows * cols` entries).
    pub cells: Vec<Cell>,
    /// Cursor position and visibility.
    pub cursor: CursorState,
    /// Window title set by OSC 0/2, if any.
    pub title: Option<String>,
    /// Whether the alternate screen buffer is active.
    pub alternate_screen: bool,
    /// Number of lines currently held in scrollback.
    pub scrollback_len: usize,
    /// Active terminal modes.
    pub modes: ScreenModes,
}

impl TerminalSnapshot {
    /// The cell at `(row, col)`, or `None` when out of bounds.
    pub fn cell(&self, row: usize, col: usize) -> Option<&Cell> {
        if row < self.rows && col < self.cols {
            self.cells.get(row * self.cols + col)
        } else {
            None
        }
    }

    /// The cells of one row (always `cols` long), or `None` when out of bounds.
    pub fn row_cells(&self, row: usize) -> Option<&[Cell]> {
        if row < self.rows {
            self.cells.get(row * self.cols..(row + 1) * self.cols)
        } else {
            None
        }
    }

    /// The text of one row, with trailing blanks removed and wide-glyph
    /// continuation cells skipped. Returns an empty string when out of bounds.
    pub fn row_text(&self, row: usize) -> String {
        self.row_cells(row).map(cells_to_text).unwrap_or_default()
    }

    /// The visible screen as text: every row trimmed of trailing blanks and
    /// joined with `'\n'`.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for row in 0..self.rows {
            if row > 0 {
                out.push('\n');
            }
            out.push_str(&self.row_text(row));
        }
        out
    }

    /// The zero-based cursor position `(row, col)`.
    pub fn cursor_position(&self) -> (usize, usize) {
        (self.cursor.row, self.cursor.col)
    }
}

/// Convert a row of cells to text: trailing blanks are trimmed and the
/// continuation cell of a wide glyph is skipped.
pub fn cells_to_text(cells: &[Cell]) -> String {
    let mut out = String::with_capacity(cells.len());
    for cell in cells {
        if cell.wide_tail {
            continue;
        }
        let ch = if cell.ch == '\0' { ' ' } else { cell.ch };
        out.push(ch);
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// VT/ANSI terminal screen.
///
/// This type is a plain state machine: it has no threads and no I/O. Wrap it in
/// a mutex (as [`crate::PtySession`] does) to share it between a PTY reader and
/// a UI thread.
///
/// Supported control functions:
///
/// * C0: BEL (ignored), BS, HT, LF/VT/FF, CR, SO/SI (ignored).
/// * ESC: DECSC/DECRC (`7`/`8`), IND, NEL, RI, RIS (`c`), HTS, DECALN (`#8`),
///   keypad/charset designation sequences (consumed and ignored).
/// * CSI: cursor movement (`A B C D E F G H f d a e ` I Z`), erase (`J K X`),
///   insert/delete (`@ P L M`), scrolling (`S T r`), save/restore cursor
///   (`s u`), SGR (`m`, including 256-color and 24-bit color), modes
///   (`h`/`l` and private `?` modes), soft reset (`! p`), tab clears (`g`),
///   repeat (`b`). Unhandled CSI sequences are ignored.
/// * OSC: window title (`0` and `2`); other OSC payloads are ignored.
/// * DCS/APC/PM/SOS strings are consumed and ignored.
///
/// Terminal queries that are answered by appending bytes to the response
/// buffer (drained with [`TerminalScreen::take_replies`]): cursor position
/// reports (`CSI 6 n`, `CSI ? 6 n`), operating status (`CSI 5 n`), primary
/// device attributes (`CSI c`) and window size reports (`CSI 18 t`). This is
/// required for Windows ConPTY, which sends `ESC[6n` at startup and will not
/// draw the shell prompt until it receives a cursor position report.
///
/// Not supported (documented limitations): grapheme clustering/combining marks
/// (zero-width characters are dropped), reflow on resize, sixel/kitty graphics,
/// hyperlinks, mouse reporting, charset (G0/G1) translation, terminal query
/// replies other than those listed above (OSC color queries, DECRQM, pixel
/// size reports, XTVERSION, ...), and DECSCUSR cursor styles.
pub struct TerminalScreen {
    parser: Parser,
    state: ScreenState,
}

impl TerminalScreen {
    /// Create a screen with `rows` x `cols` cells and the default scrollback
    /// limit ([`DEFAULT_SCROLLBACK_LINES`]). Values are clamped to
    /// `1..=MAX_DIMENSION`.
    pub fn new(rows: usize, cols: usize) -> Self {
        Self::with_scrollback(rows, cols, DEFAULT_SCROLLBACK_LINES)
    }

    /// Create a screen with an explicit scrollback limit (in lines). A limit of
    /// `0` disables scrollback. The limit is clamped to `MAX_SCROLLBACK_LINES`.
    pub fn with_scrollback(rows: usize, cols: usize, scrollback_limit: usize) -> Self {
        let rows = rows.clamp(1, MAX_DIMENSION);
        let cols = cols.clamp(1, MAX_DIMENSION);
        let scrollback_limit = scrollback_limit.min(MAX_SCROLLBACK_LINES);
        TerminalScreen {
            parser: Parser::new(),
            state: ScreenState::new(rows, cols, scrollback_limit),
        }
    }

    /// Feed raw bytes from the PTY into the parser.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.state, bytes);
    }

    /// Convenience wrapper around [`TerminalScreen::feed`] for text.
    pub fn feed_str(&mut self, text: &str) {
        self.feed(text.as_bytes());
    }

    /// Resize the visible grid. Existing content is kept in the top-left
    /// corner, truncated or padded as needed; the cursor is clamped and scroll
    /// margins reset to the full screen. No reflow is attempted. Scrollback
    /// lines are truncated or padded to the new width.
    pub fn resize(&mut self, rows: usize, cols: usize) {
        self.state.resize(rows, cols);
    }

    /// Clear the screen, scrollback, cursor, pen and modes. The window title is
    /// kept. Dimensions are unchanged.
    pub fn clear(&mut self) {
        self.state.reset_state(false);
    }

    /// Hard reset (RIS semantics): like [`TerminalScreen::clear`] but also
    /// clears the window title and any saved cursor state.
    pub fn reset(&mut self) {
        self.state.reset_state(true);
    }

    /// Take a point-in-time snapshot of the visible screen.
    pub fn snapshot(&self) -> TerminalSnapshot {
        self.state.snapshot()
    }

    /// Snapshot of up to the `max_lines` most recent scrollback lines, oldest
    /// first. Each line has `cols` cells.
    pub fn scrollback(&self, max_lines: usize) -> Vec<Vec<Cell>> {
        self.state.scrollback(max_lines)
    }

    /// Number of lines currently held in scrollback.
    pub fn scrollback_len(&self) -> usize {
        self.state.scrollback.len()
    }

    /// Current visible dimensions as `(rows, cols)`.
    pub fn dimensions(&self) -> (usize, usize) {
        (self.state.rows, self.state.cols)
    }

    /// Current cursor state.
    pub fn cursor(&self) -> CursorState {
        CursorState {
            row: self.state.cursor_row,
            col: self.state.cursor_col,
            visible: self.state.modes.cursor_visible,
            pending_wrap: self.state.pending_wrap,
        }
    }

    /// The current window title, if one was set with OSC 0/2.
    pub fn title(&self) -> Option<&str> {
        self.state.title.as_deref()
    }

    /// Drain bytes that the screen generated in response to terminal queries
    /// (cursor position reports, device attributes, ...).
    ///
    /// A PTY integration must write these bytes back to the terminal's input;
    /// [`crate::PtySession`] does this automatically from its reader thread.
    /// Calling this on a plain parser is optional unless the fed byte stream
    /// contains query sequences (ConPTY output always does).
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.state.replies)
    }

    /// Whether there are unread query replies waiting (see [`TerminalScreen::take_replies`]).
    pub fn has_pending_replies(&self) -> bool {
        !self.state.replies.is_empty()
    }

    /// Current terminal modes.
    pub fn modes(&self) -> &ScreenModes {
        &self.state.modes
    }

    /// Whether the alternate screen buffer is active.
    pub fn is_alternate_screen(&self) -> bool {
        self.state.modes.alternate_screen
    }

    /// Change the scrollback limit; excess lines are discarded immediately.
    pub fn set_scrollback_limit(&mut self, limit: usize) {
        self.state.scrollback_limit = limit.min(MAX_SCROLLBACK_LINES);
        self.state.trim_scrollback();
    }
}

// ---------------------------------------------------------------------------
// Screen state and VT semantics
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct SavedCursor {
    row: usize,
    col: usize,
    pen_fg: Color,
    pen_bg: Color,
    pen_attrs: Attrs,
    origin: bool,
    autowrap: bool,
    pending_wrap: bool,
}

struct SavedMain {
    cells: Vec<Cell>,
    cursor_row: usize,
    cursor_col: usize,
    scroll_top: usize,
    scroll_bottom: usize,
}

struct ScreenState {
    rows: usize,
    cols: usize,
    /// Row-major grid, `rows * cols` cells.
    cells: Vec<Cell>,
    cursor_row: usize,
    cursor_col: usize,
    pending_wrap: bool,
    pen_fg: Color,
    pen_bg: Color,
    pen_attrs: Attrs,
    /// Inclusive scroll region.
    scroll_top: usize,
    /// Inclusive scroll region.
    scroll_bottom: usize,
    scrollback: VecDeque<Vec<Cell>>,
    scrollback_limit: usize,
    title: Option<String>,
    modes: ScreenModes,
    saved_cursor: Option<SavedCursor>,
    /// Content of the main screen while the alternate screen is active.
    main_buffer: Option<SavedMain>,
    tabs: Vec<bool>,
    last_char: Option<char>,
    /// Bytes to send back to the application in response to terminal queries.
    replies: Vec<u8>,
}

/// Upper bound for queued query replies so a stream of queries without a
/// draining caller cannot grow memory without bound.
const MAX_PENDING_REPLIES: usize = 64 * 1024;

fn default_tabs(cols: usize) -> Vec<bool> {
    (0..cols).map(|col| col > 0 && col % 8 == 0).collect()
}

fn char_width(ch: char) -> usize {
    match UnicodeWidthChar::width(ch) {
        Some(0) | None => 0,
        Some(1) => 1,
        Some(_) => 2,
    }
}

/// Repair wide-glyph pairs so that every `wide_tail` cell has a wide leading
/// cell immediately to its left, and every width-2 glyph has its tail.
fn normalize_line(line: &mut [Cell]) {
    let cols = line.len();
    let mut col = 0;
    while col < cols {
        if line[col].wide_tail {
            let orphan = col == 0 || line[col - 1].wide_tail || char_width(line[col - 1].ch) != 2;
            if orphan {
                line[col] = Cell::blank();
            }
            col += 1;
        } else if char_width(line[col].ch) == 2 {
            if col + 1 < cols && line[col + 1].wide_tail {
                col += 2;
            } else {
                // The tail was cut off (or never present); degrade to a blank.
                line[col] = Cell::blank();
                col += 1;
            }
        } else {
            col += 1;
        }
    }
}

/// Resize a row-major grid, keeping content in the top-left corner.
fn resize_grid(
    cells: &[Cell],
    old_rows: usize,
    old_cols: usize,
    new_rows: usize,
    new_cols: usize,
) -> Vec<Cell> {
    let mut out = vec![Cell::blank(); new_rows * new_cols];
    let copy_rows = old_rows.min(new_rows);
    let copy_cols = old_cols.min(new_cols);
    for row in 0..copy_rows {
        let src = row * old_cols;
        let dst = row * new_cols;
        out[dst..dst + copy_cols].copy_from_slice(&cells[src..src + copy_cols]);
        normalize_line(&mut out[dst..dst + new_cols]);
    }
    out
}

/// Fit a scrollback line to `cols` cells, padding or truncating as needed.
fn fit_line(line: &[Cell], cols: usize) -> Vec<Cell> {
    let mut out: Vec<Cell> = line.iter().take(cols).copied().collect();
    out.resize(cols, Cell::blank());
    normalize_line(&mut out);
    out
}

/// First value of parameter `index`, where 0 or a missing parameter means
/// `default` (the common case for cursor movement and counts).
fn param(groups: &[&[u16]], index: usize, default: usize) -> usize {
    match groups.get(index).and_then(|group| group.first()) {
        Some(&value) if value != 0 => value as usize,
        _ => default,
    }
}

/// First value of parameter `index`, where missing means 0. Parameter 0 keeps
/// its numeric meaning (used by ED/EL/TBC).
fn param_or_zero(groups: &[&[u16]], index: usize) -> usize {
    groups
        .get(index)
        .and_then(|group| group.first())
        .copied()
        .unwrap_or(0) as usize
}

fn clamp_u8(value: u16) -> u8 {
    value.min(255) as u8
}

/// Parse an extended color starting at `groups[index]` (code 38, 48 or 58).
///
/// Handles both the semicolon form (`38;5;n`, `38;2;r;g;b`) and the colon
/// subparameter form (`38:5:n`, `38:2:r:g:b`, `38:2:colorspace:r:g:b`).
/// Returns the color and how many *additional* groups after `index` were
/// consumed.
fn parse_extended_color(groups: &[&[u16]], index: usize) -> (Option<Color>, usize) {
    let group = groups[index];
    if group.len() >= 2 {
        match group[1] {
            5 => (group.get(2).map(|&n| Color::Indexed(clamp_u8(n))), 0),
            2 => {
                let rgb = if group.len() >= 6 {
                    Some((group[3], group[4], group[5]))
                } else if group.len() == 5 {
                    Some((group[2], group[3], group[4]))
                } else {
                    None
                };
                (
                    rgb.map(|(r, g, b)| Color::Rgb(clamp_u8(r), clamp_u8(g), clamp_u8(b))),
                    0,
                )
            }
            _ => (None, 0),
        }
    } else {
        match groups
            .get(index + 1)
            .and_then(|group| group.first())
            .copied()
        {
            Some(5) => {
                let color = groups
                    .get(index + 2)
                    .and_then(|group| group.first())
                    .map(|&n| Color::Indexed(clamp_u8(n)));
                let consumed = if groups.len() > index + 2 { 2 } else { 1 };
                (color, consumed)
            }
            Some(2) => {
                let rgb = match (
                    groups.get(index + 2).and_then(|group| group.first()),
                    groups.get(index + 3).and_then(|group| group.first()),
                    groups.get(index + 4).and_then(|group| group.first()),
                ) {
                    (Some(&r), Some(&g), Some(&b)) => {
                        Some(Color::Rgb(clamp_u8(r), clamp_u8(g), clamp_u8(b)))
                    }
                    _ => None,
                };
                let consumed = 4.min(groups.len().saturating_sub(index + 1));
                (rgb, consumed)
            }
            _ => (None, 0),
        }
    }
}

impl ScreenState {
    fn new(rows: usize, cols: usize, scrollback_limit: usize) -> Self {
        ScreenState {
            rows,
            cols,
            cells: vec![Cell::blank(); rows * cols],
            cursor_row: 0,
            cursor_col: 0,
            pending_wrap: false,
            pen_fg: Color::Default,
            pen_bg: Color::Default,
            pen_attrs: Attrs::default(),
            scroll_top: 0,
            scroll_bottom: rows - 1,
            scrollback: VecDeque::new(),
            scrollback_limit,
            title: None,
            modes: ScreenModes::default(),
            saved_cursor: None,
            main_buffer: None,
            tabs: default_tabs(cols),
            last_char: None,
            replies: Vec::new(),
        }
    }

    // -- pen / erase helpers ------------------------------------------------

    fn reset_pen(&mut self) {
        self.pen_fg = Color::Default;
        self.pen_bg = Color::Default;
        self.pen_attrs = Attrs::default();
    }

    fn push_reply(&mut self, bytes: &[u8]) {
        if self.replies.len() + bytes.len() <= MAX_PENDING_REPLIES {
            self.replies.extend_from_slice(bytes);
        }
    }

    /// Cell used for erasing / scroll-filled areas: blank with the current
    /// background color (xterm-style background color erase).
    fn erase_cell(&self) -> Cell {
        Cell {
            ch: ' ',
            fg: Color::Default,
            bg: self.pen_bg,
            attrs: Attrs::default(),
            wide_tail: false,
        }
    }

    /// Erase columns `[start, end)` of `row`, extending the range so wide
    /// glyphs are never left half-erased.
    fn erase_range(&mut self, row: usize, start: usize, end: usize) {
        if row >= self.rows || start >= self.cols {
            return;
        }
        let end = end.min(self.cols);
        let mut start = start;
        let base = row * self.cols;
        if start > 0 && self.cells[base + start].wide_tail {
            start -= 1;
        }
        let mut end = end;
        if end < self.cols && self.cells[base + end].wide_tail {
            // The range ends between a wide glyph's lead and tail; include the tail.
            end += 1;
        }
        let blank = self.erase_cell();
        for cell in &mut self.cells[base + start..base + end] {
            *cell = blank;
        }
    }

    fn fill_rows(&mut self, rows: std::ops::Range<usize>, blank: Cell) {
        let cols = self.cols;
        for row in rows {
            let base = row * cols;
            for cell in &mut self.cells[base..base + cols] {
                *cell = blank;
            }
        }
    }

    fn push_scrollback(&mut self, line: Vec<Cell>) {
        if self.scrollback_limit == 0 {
            return;
        }
        self.trim_scrollback();
        while self.scrollback.len() >= self.scrollback_limit {
            self.scrollback.pop_front();
        }
        self.scrollback.push_back(line);
    }

    fn trim_scrollback(&mut self) {
        while self.scrollback.len() > self.scrollback_limit {
            self.scrollback.pop_front();
        }
    }

    fn pop_scrollback_line(&mut self) -> Option<Vec<Cell>> {
        let line = self.scrollback.pop_back()?;
        if line.len() == self.cols {
            Some(line)
        } else {
            Some(fit_line(&line, self.cols))
        }
    }

    // -- scrolling ----------------------------------------------------------

    /// Scroll the region `[top, bottom]` up by `n` lines.
    ///
    /// When `save_scrollback` is set and the region is the full main screen,
    /// the lines leaving the top are appended to scrollback.
    fn scroll_up_region(&mut self, top: usize, bottom: usize, n: usize, save_scrollback: bool) {
        if top > bottom || bottom >= self.rows || top >= self.rows {
            return;
        }
        let height = bottom - top + 1;
        let n = n.min(height);
        if n == 0 {
            return;
        }
        let cols = self.cols;
        if save_scrollback && top == 0 && bottom == self.rows - 1 && !self.modes.alternate_screen {
            for _ in 0..n {
                let line = self.cells[0..cols].to_vec();
                self.push_scrollback(line);
            }
        }
        if n < height {
            for row in top..=bottom - n {
                let src = (row + n) * cols;
                let dst = row * cols;
                self.cells.copy_within(src..src + cols, dst);
            }
        }
        let blank = self.erase_cell();
        let first_blank = bottom + 1 - n;
        self.fill_rows(first_blank..bottom + 1, blank);
    }

    /// Scroll the region `[top, bottom]` down by `n` lines.
    ///
    /// When `pull_scrollback` is set and the region is the full main screen,
    /// the top rows are refilled from scrollback (most recent line first).
    fn scroll_down_region(&mut self, top: usize, bottom: usize, n: usize, pull_scrollback: bool) {
        if top > bottom || bottom >= self.rows || top >= self.rows {
            return;
        }
        let height = bottom - top + 1;
        let n = n.min(height);
        if n == 0 {
            return;
        }
        let cols = self.cols;
        if n < height {
            for row in (top + n..=bottom).rev() {
                let src = (row - n) * cols;
                let dst = row * cols;
                self.cells.copy_within(src..src + cols, dst);
            }
        }
        let blank = self.erase_cell();
        let pull =
            pull_scrollback && top == 0 && bottom == self.rows - 1 && !self.modes.alternate_screen;
        for row in top..top + n {
            let base = row * cols;
            let line = if pull {
                self.pop_scrollback_line()
            } else {
                None
            };
            match line {
                Some(line) => self.cells[base..base + cols].copy_from_slice(&line),
                None => {
                    for cell in &mut self.cells[base..base + cols] {
                        *cell = blank;
                    }
                }
            }
        }
    }

    fn linefeed(&mut self) {
        self.pending_wrap = false;
        if self.cursor_row == self.scroll_bottom {
            self.scroll_up_region(self.scroll_top, self.scroll_bottom, 1, true);
        } else if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        }
    }

    fn reverse_index(&mut self) {
        self.pending_wrap = false;
        if self.cursor_row == self.scroll_top {
            self.scroll_down_region(self.scroll_top, self.scroll_bottom, 1, true);
        } else if self.cursor_row > 0 {
            self.cursor_row -= 1;
        }
    }

    // -- cursor movement ----------------------------------------------------

    fn home_cursor(&mut self) {
        self.cursor_row = if self.modes.origin {
            self.scroll_top
        } else {
            0
        };
        self.cursor_col = 0;
        self.pending_wrap = false;
    }

    fn move_up(&mut self, n: usize) {
        let n = n.max(1);
        let limit = if self.modes.origin || self.cursor_row >= self.scroll_top {
            self.scroll_top
        } else {
            0
        };
        self.cursor_row = self.cursor_row.saturating_sub(n).max(limit);
        self.pending_wrap = false;
    }

    fn move_down(&mut self, n: usize) {
        let n = n.max(1);
        let limit = if self.modes.origin || self.cursor_row <= self.scroll_bottom {
            self.scroll_bottom
        } else {
            self.rows - 1
        };
        self.cursor_row = self.cursor_row.saturating_add(n).min(limit);
        self.pending_wrap = false;
    }

    fn move_left(&mut self, n: usize) {
        self.cursor_col = self.cursor_col.saturating_sub(n.max(1));
        self.pending_wrap = false;
    }

    fn move_right(&mut self, n: usize) {
        self.cursor_col = self.cursor_col.saturating_add(n.max(1)).min(self.cols - 1);
        self.pending_wrap = false;
    }

    fn cursor_position(&mut self, row_1based: usize, col_1based: usize) {
        let row = row_1based.saturating_sub(1);
        let col = col_1based.saturating_sub(1);
        if self.modes.origin {
            self.cursor_row = (self.scroll_top + row).min(self.scroll_bottom);
        } else {
            self.cursor_row = row.min(self.rows - 1);
        }
        self.cursor_col = col.min(self.cols - 1);
        self.pending_wrap = false;
    }

    fn vertical_position(&mut self, row_1based: usize) {
        let row = row_1based.saturating_sub(1);
        if self.modes.origin {
            self.cursor_row = (self.scroll_top + row).min(self.scroll_bottom);
        } else {
            self.cursor_row = row.min(self.rows - 1);
        }
        self.pending_wrap = false;
    }

    fn horizontal_position(&mut self, col_1based: usize) {
        self.cursor_col = col_1based.saturating_sub(1).min(self.cols - 1);
        self.pending_wrap = false;
    }

    // -- tabs ---------------------------------------------------------------

    fn tab_forward(&mut self, n: usize) {
        for _ in 0..n.min(self.cols) {
            let mut next = self.cols - 1;
            for col in self.cursor_col + 1..self.cols {
                if self.tabs.get(col).copied().unwrap_or(false) {
                    next = col;
                    break;
                }
            }
            if next == self.cursor_col {
                break;
            }
            self.cursor_col = next;
        }
        self.pending_wrap = false;
    }

    fn tab_backward(&mut self, n: usize) {
        for _ in 0..n.min(self.cols) {
            let mut previous = 0;
            for col in (0..self.cursor_col).rev() {
                if self.tabs.get(col).copied().unwrap_or(false) {
                    previous = col;
                    break;
                }
            }
            if previous == self.cursor_col {
                break;
            }
            self.cursor_col = previous;
        }
        self.pending_wrap = false;
    }

    fn tab_clear(&mut self, mode: usize) {
        match mode {
            0 => {
                if let Some(stop) = self.tabs.get_mut(self.cursor_col) {
                    *stop = false;
                }
            }
            3 => {
                self.tabs.fill(false);
            }
            _ => {}
        }
    }

    // -- saving / restoring -------------------------------------------------

    fn save_cursor(&mut self) {
        self.saved_cursor = Some(SavedCursor {
            row: self.cursor_row,
            col: self.cursor_col,
            pen_fg: self.pen_fg,
            pen_bg: self.pen_bg,
            pen_attrs: self.pen_attrs,
            origin: self.modes.origin,
            autowrap: self.modes.autowrap,
            pending_wrap: self.pending_wrap,
        });
    }

    fn restore_cursor(&mut self) {
        match self.saved_cursor {
            Some(saved) => {
                self.cursor_row = saved.row.min(self.rows - 1);
                self.cursor_col = saved.col.min(self.cols - 1);
                self.pen_fg = saved.pen_fg;
                self.pen_bg = saved.pen_bg;
                self.pen_attrs = saved.pen_attrs;
                self.modes.origin = saved.origin;
                self.modes.autowrap = saved.autowrap;
                self.pending_wrap = saved.pending_wrap;
            }
            None => {
                self.cursor_row = 0;
                self.cursor_col = 0;
                self.pending_wrap = false;
                self.reset_pen();
            }
        }
    }

    // -- alternate screen ---------------------------------------------------

    fn enter_alternate(&mut self, save_cursor: bool) {
        if self.modes.alternate_screen {
            return;
        }
        if save_cursor {
            self.save_cursor();
        }
        let main = SavedMain {
            cells: std::mem::replace(&mut self.cells, vec![Cell::blank(); self.rows * self.cols]),
            cursor_row: self.cursor_row,
            cursor_col: self.cursor_col,
            scroll_top: self.scroll_top,
            scroll_bottom: self.scroll_bottom,
        };
        self.main_buffer = Some(main);
        self.modes.alternate_screen = true;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.pending_wrap = false;
        if save_cursor {
            self.cursor_row = 0;
            self.cursor_col = 0;
        }
    }

    fn leave_alternate(&mut self, restore_cursor: bool) {
        if !self.modes.alternate_screen {
            return;
        }
        if let Some(main) = self.main_buffer.take() {
            self.cells = main.cells;
            self.cursor_row = main.cursor_row.min(self.rows - 1);
            self.cursor_col = main.cursor_col.min(self.cols - 1);
            self.scroll_top = main.scroll_top.min(self.rows - 1);
            self.scroll_bottom = main.scroll_bottom.min(self.rows - 1);
        } else {
            self.cells = vec![Cell::blank(); self.rows * self.cols];
        }
        self.modes.alternate_screen = false;
        self.pending_wrap = false;
        if restore_cursor {
            self.restore_cursor();
        }
    }

    // -- printing -----------------------------------------------------------

    fn clear_wide_at(&mut self, row: usize, col: usize) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        let base = row * self.cols;
        if self.cells[base + col].wide_tail {
            if col > 0 {
                self.cells[base + col - 1] = Cell::blank();
            }
        } else if col + 1 < self.cols && self.cells[base + col + 1].wide_tail {
            self.cells[base + col + 1] = Cell::blank();
        }
    }

    /// Insert `n` blank cells at `(row, col)`, shifting the rest of the row right.
    fn shift_row_right(&mut self, row: usize, col: usize, n: usize) {
        if col >= self.cols {
            return;
        }
        let n = n.min(self.cols - col);
        let cols = self.cols;
        let base = row * cols;
        self.cells
            .copy_within(base + col..base + cols - n, base + col + n);
        let blank = self.erase_cell();
        for cell in &mut self.cells[base + col..base + col + n] {
            *cell = blank;
        }
        normalize_line(&mut self.cells[base..base + cols]);
    }

    fn print_char(&mut self, ch: char) {
        let mut width = char_width(ch);
        if width == 0 {
            // Combining marks and zero-width characters are not stored: a cell
            // holds a single `char`. Documented limitation.
            return;
        }
        if width == 2 && self.cols < 2 {
            // A double-width glyph cannot be represented in a one-column grid.
            width = 1;
        }

        if self.pending_wrap {
            self.pending_wrap = false;
            if self.modes.autowrap {
                self.cursor_col = 0;
                self.linefeed();
            }
        }

        if width == 2 && self.cursor_col + 1 >= self.cols {
            if self.modes.autowrap {
                self.cursor_col = 0;
                self.linefeed();
            } else {
                // No room and wrapping disabled: discard the glyph.
                return;
            }
        }

        let row = self.cursor_row;
        let col = self.cursor_col;
        let cols = self.cols;

        if self.modes.insert {
            self.shift_row_right(row, col, width);
        }
        self.clear_wide_at(row, col);
        if width == 2 {
            self.clear_wide_at(row, col + 1);
        }

        let base = row * cols;
        let fg = self.pen_fg;
        let bg = self.pen_bg;
        let attrs = self.pen_attrs;
        self.cells[base + col] = Cell {
            ch,
            fg,
            bg,
            attrs,
            wide_tail: false,
        };
        if width == 2 {
            self.cells[base + col + 1] = Cell {
                ch: ' ',
                fg,
                bg,
                attrs,
                wide_tail: true,
            };
        }
        self.last_char = Some(ch);

        let next = col + width;
        if next >= cols {
            if self.modes.autowrap {
                self.pending_wrap = true;
            }
            self.cursor_col = cols - 1;
        } else {
            self.cursor_col = next;
        }
    }

    // -- erase operations ---------------------------------------------------

    fn erase_display(&mut self, mode: usize) {
        let row = self.cursor_row;
        let col = self.cursor_col;
        match mode {
            0 => {
                self.erase_range(row, col, self.cols);
                let blank = self.erase_cell();
                self.fill_rows(row + 1..self.rows, blank);
            }
            1 => {
                let blank = self.erase_cell();
                self.fill_rows(0..row, blank);
                self.erase_range(row, 0, col + 1);
            }
            2 => {
                let blank = self.erase_cell();
                self.fill_rows(0..self.rows, blank);
            }
            3 => {
                self.scrollback.clear();
            }
            _ => {}
        }
    }

    fn erase_line(&mut self, mode: usize) {
        let row = self.cursor_row;
        let col = self.cursor_col;
        match mode {
            0 => self.erase_range(row, col, self.cols),
            1 => self.erase_range(row, 0, col + 1),
            2 => self.erase_range(row, 0, self.cols),
            _ => {}
        }
    }

    fn erase_chars(&mut self, n: usize) {
        let row = self.cursor_row;
        let start = self.cursor_col;
        let end = start.saturating_add(n.max(1)).min(self.cols);
        self.erase_range(row, start, end);
    }

    fn insert_chars(&mut self, n: usize) {
        let row = self.cursor_row;
        let col = self.cursor_col;
        let cols = self.cols;
        let n = n.max(1).min(cols - col);
        let base = row * cols;
        self.cells
            .copy_within(base + col..base + cols - n, base + col + n);
        let blank = self.erase_cell();
        for cell in &mut self.cells[base + col..base + col + n] {
            *cell = blank;
        }
        normalize_line(&mut self.cells[base..base + cols]);
        self.pending_wrap = false;
    }

    fn delete_chars(&mut self, n: usize) {
        let row = self.cursor_row;
        let col = self.cursor_col;
        let cols = self.cols;
        let n = n.max(1).min(cols - col);
        let base = row * cols;
        self.cells
            .copy_within(base + col + n..base + cols, base + col);
        let blank = self.erase_cell();
        for cell in &mut self.cells[base + cols - n..base + cols] {
            *cell = blank;
        }
        normalize_line(&mut self.cells[base..base + cols]);
        self.pending_wrap = false;
    }

    // -- line operations ----------------------------------------------------

    fn insert_lines(&mut self, n: usize) {
        let row = self.cursor_row;
        if row < self.scroll_top || row > self.scroll_bottom {
            return;
        }
        self.pending_wrap = false;
        self.scroll_down_region(row, self.scroll_bottom, n.max(1), false);
    }

    fn delete_lines(&mut self, n: usize) {
        let row = self.cursor_row;
        if row < self.scroll_top || row > self.scroll_bottom {
            return;
        }
        self.pending_wrap = false;
        self.scroll_up_region(row, self.scroll_bottom, n.max(1), false);
    }

    fn set_scroll_region(&mut self, top_1based: usize, bottom_1based: usize) {
        let top = top_1based.saturating_sub(1);
        let bottom = bottom_1based.saturating_sub(1);
        if top < bottom && bottom < self.rows {
            self.scroll_top = top;
            self.scroll_bottom = bottom;
            self.cursor_row = if self.modes.origin { top } else { 0 };
            self.cursor_col = 0;
            self.pending_wrap = false;
        }
    }

    // -- modes --------------------------------------------------------------

    fn set_private_mode(&mut self, mode: usize, enable: bool) {
        match mode {
            1 => self.modes.application_cursor_keys = enable,
            6 => {
                self.modes.origin = enable;
                self.home_cursor();
            }
            7 => self.modes.autowrap = enable,
            12 => self.modes.cursor_blink = enable,
            25 => self.modes.cursor_visible = enable,
            47 => {
                if enable {
                    self.enter_alternate(false);
                } else {
                    self.leave_alternate(false);
                }
            }
            1047 => {
                if enable {
                    self.enter_alternate(false);
                } else {
                    self.leave_alternate(false);
                }
            }
            1049 => {
                if enable {
                    self.enter_alternate(true);
                } else {
                    self.leave_alternate(true);
                }
            }
            2004 => self.modes.bracketed_paste = enable,
            _ => {}
        }
    }

    fn set_ansi_mode(&mut self, mode: usize, enable: bool) {
        if mode == 4 {
            self.modes.insert = enable;
        }
        // SM/RM 20 (LNM linefeed/newline mode) is accepted but not acted upon.
    }

    fn soft_reset(&mut self) {
        self.modes = ScreenModes::default();
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.pen_fg = Color::Default;
        self.pen_bg = Color::Default;
        self.pen_attrs = Attrs::default();
        self.saved_cursor = None;
        self.cursor_row = self.cursor_row.min(self.rows - 1);
        self.cursor_col = self.cursor_col.min(self.cols - 1);
        self.pending_wrap = false;
    }

    // -- resize / reset -----------------------------------------------------

    fn resize(&mut self, new_rows: usize, new_cols: usize) {
        let new_rows = new_rows.clamp(1, MAX_DIMENSION);
        let new_cols = new_cols.clamp(1, MAX_DIMENSION);
        if new_rows == self.rows && new_cols == self.cols {
            return;
        }
        let old_rows = self.rows;
        let old_cols = self.cols;

        self.cells = resize_grid(&self.cells, old_rows, old_cols, new_rows, new_cols);
        if let Some(main) = self.main_buffer.as_mut() {
            main.cells = resize_grid(&main.cells, old_rows, old_cols, new_rows, new_cols);
            main.cursor_row = main.cursor_row.min(new_rows - 1);
            main.cursor_col = main.cursor_col.min(new_cols - 1);
            main.scroll_top = 0;
            main.scroll_bottom = new_rows - 1;
        }
        for line in self.scrollback.iter_mut() {
            if line.len() != new_cols {
                *line = fit_line(line, new_cols);
            }
        }

        self.rows = new_rows;
        self.cols = new_cols;
        self.cursor_row = self.cursor_row.min(new_rows - 1);
        self.cursor_col = self.cursor_col.min(new_cols - 1);
        self.pending_wrap = false;
        self.scroll_top = 0;
        self.scroll_bottom = new_rows - 1;
        self.tabs = default_tabs(new_cols);
    }

    /// Reset display, scrollback, pen and modes. When `clear_title` is set the
    /// window title is cleared too (hard reset).
    fn reset_state(&mut self, clear_title: bool) {
        self.cells = vec![Cell::blank(); self.rows * self.cols];
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.pending_wrap = false;
        self.reset_pen();
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.scrollback.clear();
        self.modes = ScreenModes::default();
        self.saved_cursor = None;
        self.main_buffer = None;
        self.tabs = default_tabs(self.cols);
        self.last_char = None;
        self.replies.clear();
        if clear_title {
            self.title = None;
        }
    }

    // -- snapshots ----------------------------------------------------------

    fn snapshot(&self) -> TerminalSnapshot {
        TerminalSnapshot {
            rows: self.rows,
            cols: self.cols,
            cells: self.cells.clone(),
            cursor: CursorState {
                row: self.cursor_row,
                col: self.cursor_col,
                visible: self.modes.cursor_visible,
                pending_wrap: self.pending_wrap,
            },
            title: self.title.clone(),
            alternate_screen: self.modes.alternate_screen,
            scrollback_len: self.scrollback.len(),
            modes: self.modes.clone(),
        }
    }

    fn scrollback(&self, max_lines: usize) -> Vec<Vec<Cell>> {
        if max_lines == 0 {
            return Vec::new();
        }
        let skip = self.scrollback.len().saturating_sub(max_lines);
        self.scrollback.iter().skip(skip).cloned().collect()
    }

    // -- SGR ----------------------------------------------------------------

    fn sgr(&mut self, params: &Params) {
        let groups: Vec<&[u16]> = params.iter().collect();
        if groups.is_empty() {
            self.reset_pen();
            return;
        }
        let mut index = 0;
        while index < groups.len() {
            let group = groups[index];
            let code = group.first().copied().unwrap_or(0);
            match code {
                0 => self.reset_pen(),
                1 => self.pen_attrs.bold = true,
                2 => self.pen_attrs.dim = true,
                3 => self.pen_attrs.italic = true,
                4 => {
                    // `4:0` disables underline; `4:1..5` selects a style, all mapped to underline.
                    self.pen_attrs.underline =
                        group.get(1).map(|&style| style != 0).unwrap_or(true);
                }
                5 | 6 => self.pen_attrs.blink = true,
                7 => self.pen_attrs.inverse = true,
                8 => self.pen_attrs.hidden = true,
                9 => self.pen_attrs.strikethrough = true,
                21 => self.pen_attrs.underline = true,
                22 => {
                    self.pen_attrs.bold = false;
                    self.pen_attrs.dim = false;
                }
                23 => self.pen_attrs.italic = false,
                24 => self.pen_attrs.underline = false,
                25 => self.pen_attrs.blink = false,
                27 => self.pen_attrs.inverse = false,
                28 => self.pen_attrs.hidden = false,
                29 => self.pen_attrs.strikethrough = false,
                30..=37 => self.pen_fg = Color::Indexed((code - 30) as u8),
                38 | 48 | 58 => {
                    let (color, consumed) = parse_extended_color(&groups, index);
                    if let Some(color) = color {
                        match code {
                            38 => self.pen_fg = color,
                            48 => self.pen_bg = color,
                            _ => {} // underline color is parsed but not tracked
                        }
                    }
                    index += consumed;
                }
                39 => self.pen_fg = Color::Default,
                40..=47 => self.pen_bg = Color::Indexed((code - 40) as u8),
                49 => self.pen_bg = Color::Default,
                90..=97 => self.pen_fg = Color::Indexed((code - 90 + 8) as u8),
                100..=107 => self.pen_bg = Color::Indexed((code - 100 + 8) as u8),
                _ => {}
            }
            index += 1;
        }
    }

    // -- repeat -------------------------------------------------------------

    fn repeat_last_char(&mut self, n: usize) {
        if let Some(ch) = self.last_char {
            let limit = (self.rows * self.cols).clamp(1, 4096);
            for _ in 0..n.clamp(1, limit) {
                self.print_char(ch);
            }
        }
    }

    // -- CSI dispatch -------------------------------------------------------

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        let groups: Vec<&[u16]> = params.iter().collect();
        match action {
            'A' => self.move_up(param(&groups, 0, 1)),
            'B' => self.move_down(param(&groups, 0, 1)),
            'C' => self.move_right(param(&groups, 0, 1)),
            'D' => self.move_left(param(&groups, 0, 1)),
            'E' => {
                self.move_down(param(&groups, 0, 1));
                self.cursor_col = 0;
            }
            'F' => {
                self.move_up(param(&groups, 0, 1));
                self.cursor_col = 0;
            }
            'G' | '`' => self.horizontal_position(param(&groups, 0, 1)),
            'H' | 'f' => self.cursor_position(param(&groups, 0, 1), param(&groups, 1, 1)),
            'd' => self.vertical_position(param(&groups, 0, 1)),
            'a' => self.move_right(param(&groups, 0, 1)),
            'e' => self.move_down(param(&groups, 0, 1)),
            'I' => self.tab_forward(param(&groups, 0, 1)),
            'Z' => self.tab_backward(param(&groups, 0, 1)),
            'J' => {
                let mode = param_or_zero(&groups, 0);
                self.erase_display(mode);
            }
            'K' => {
                let mode = param_or_zero(&groups, 0);
                self.erase_line(mode);
            }
            'X' => self.erase_chars(param(&groups, 0, 1)),
            '@' => self.insert_chars(param(&groups, 0, 1)),
            'P' => self.delete_chars(param(&groups, 0, 1)),
            'L' => self.insert_lines(param(&groups, 0, 1)),
            'M' => self.delete_lines(param(&groups, 0, 1)),
            'S' => {
                let n = param(&groups, 0, 1);
                self.scroll_up_region(self.scroll_top, self.scroll_bottom, n, true);
            }
            'T' => {
                let n = param(&groups, 0, 1);
                self.scroll_down_region(self.scroll_top, self.scroll_bottom, n, true);
            }
            'r' => {
                let top = param(&groups, 0, 1);
                let bottom = param(&groups, 1, self.rows);
                self.set_scroll_region(top, bottom);
            }
            's' => self.save_cursor(),
            'u' => self.restore_cursor(),
            'm' => self.sgr(params),
            'b' => self.repeat_last_char(param(&groups, 0, 1)),
            'g' => {
                let mode = param_or_zero(&groups, 0);
                self.tab_clear(mode);
            }
            'n' => {
                // Device status report. This is how Windows ConPTY asks for the
                // cursor position at startup; the reply must be written back to
                // the PTY input or the shell prompt never appears.
                let code = param_or_zero(&groups, 0);
                let private = intermediates == b"?";
                match (code, private) {
                    (5, false) => self.push_reply(b"\x1b[0n"),
                    (6, false) | (6, true) => {
                        let row = if self.modes.origin {
                            self.cursor_row.saturating_sub(self.scroll_top) + 1
                        } else {
                            self.cursor_row + 1
                        };
                        let col = self.cursor_col + 1;
                        let reply = if private {
                            format!("\x1b[?{row};{col}R")
                        } else {
                            format!("\x1b[{row};{col}R")
                        };
                        self.push_reply(reply.as_bytes());
                    }
                    _ => {}
                }
            }
            'c' => {
                // Primary device attributes: report a VT102-class terminal.
                if intermediates.is_empty() && param_or_zero(&groups, 0) == 0 {
                    self.push_reply(b"\x1b[?6c");
                }
            }
            't' => {
                // Window manipulation: report text area size for `CSI 18 t`.
                if intermediates.is_empty() && param_or_zero(&groups, 0) == 18 {
                    let reply = format!("\x1b[8;{};{}t", self.rows, self.cols);
                    self.push_reply(reply.as_bytes());
                }
            }
            'h' | 'l' => {
                let enable = action == 'h';
                if intermediates == b"?" {
                    for group in &groups {
                        if let Some(&mode) = group.first() {
                            self.set_private_mode(mode as usize, enable);
                        }
                    }
                } else if intermediates.is_empty() {
                    for group in &groups {
                        if let Some(&mode) = group.first() {
                            self.set_ansi_mode(mode as usize, enable);
                        }
                    }
                }
            }
            'p' if intermediates == b"!" => self.soft_reset(),
            // Cursor style (' q'), pixel size reports ('14 t'), mode queries
            // ('$ p') and other requests are intentionally not answered.
            _ => {}
        }
    }
}

impl Perform for ScreenState {
    fn print(&mut self, ch: char) {
        self.print_char(ch);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x07 => {} // BEL: recorded nowhere, purely ignored
            0x08 => {
                self.pending_wrap = false;
                if self.cursor_col > 0 {
                    self.cursor_col -= 1;
                }
            }
            0x09 => self.tab_forward(1),
            0x0A..=0x0C => self.linefeed(),
            0x0D => {
                self.cursor_col = 0;
                self.pending_wrap = false;
            }
            // SO/SI charset shifts are consumed without acting.
            0x0E | 0x0F => {}
            // C1 controls when delivered through the 8-bit control path.
            0x84 => self.reverse_index(), // IND
            0x85 => {
                self.cursor_col = 0;
                self.linefeed();
            } // NEL
            0x8D => self.reverse_index(), // RI
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        ScreenState::csi_dispatch(self, params, intermediates, ignore, action);
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        if ignore {
            return;
        }
        match (intermediates, byte) {
            ([], b'7') => self.save_cursor(),
            ([], b'8') => self.restore_cursor(),
            ([], b'D') => self.linefeed(), // IND
            ([], b'E') => {
                self.cursor_col = 0;
                self.linefeed();
            } // NEL
            ([], b'M') => self.reverse_index(), // RI
            ([], b'c') => self.reset_state(true), // RIS
            ([], b'H') => {
                if let Some(stop) = self.tabs.get_mut(self.cursor_col) {
                    *stop = true;
                }
            }
            // DECALN: fill the screen with 'E' and home the cursor.
            ([b'#'], b'8') => {
                self.scroll_top = 0;
                self.scroll_bottom = self.rows - 1;
                let cols = self.cols;
                let rows = self.rows;
                self.pen_fg = Color::Default;
                self.pen_bg = Color::Default;
                self.pen_attrs = Attrs::default();
                for row in 0..rows {
                    let base = row * cols;
                    for cell in &mut self.cells[base..base + cols] {
                        *cell = Cell {
                            ch: 'E',
                            fg: Color::Default,
                            bg: Color::Default,
                            attrs: Attrs::default(),
                            wide_tail: false,
                        };
                    }
                }
                self.cursor_row = 0;
                self.cursor_col = 0;
                self.pending_wrap = false;
            }
            // Keypad modes ('=', '>'), charset designations ('(', ')', '*', '+')
            // and anything else are consumed without action.
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        let Some(command) = params.first() else {
            return;
        };
        if *command == b"0" || *command == b"2" {
            let text = params
                .get(1)
                .map(|value| String::from_utf8_lossy(value))
                .unwrap_or_default();
            let text = text.trim_end_matches('\0');
            self.title = if text.is_empty() {
                None
            } else {
                Some(text.to_owned())
            };
        }
        // OSC 1 (icon), 8 (hyperlinks), 10/11 (colors), etc. are ignored.
    }

    // DCS/APC/PM/SOS strings (hook/put/unhook) are consumed and ignored.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_to_text_trims_and_skips_wide_tails() {
        let mut cells = vec![Cell::blank(); 6];
        cells[0].ch = 'a';
        cells[1] = Cell {
            ch: '中',
            ..Cell::blank()
        };
        cells[2] = Cell {
            wide_tail: true,
            ..Cell::blank()
        };
        cells[3].ch = 'b';
        assert_eq!(cells_to_text(&cells), "a中b");
        assert!(!cells[0].is_blank());
        assert!(!cells[2].is_blank());
        assert!(cells[5].is_blank());
    }

    #[test]
    fn dimensions_and_initial_state() {
        let screen = TerminalScreen::new(4, 10);
        let snap = screen.snapshot();
        assert_eq!((snap.rows, snap.cols), (4, 10));
        assert_eq!(snap.cells.len(), 40);
        assert_eq!((snap.cursor.row, snap.cursor.col), (0, 0));
        assert!(snap.cursor.visible);
        assert!(snap.modes.autowrap);
        assert!(!snap.alternate_screen);
        assert!(screen.scrollback(10).is_empty());
    }

    #[test]
    fn clamps_invalid_dimensions() {
        let screen = TerminalScreen::new(0, 0);
        assert_eq!(screen.dimensions(), (1, 1));
        let screen = TerminalScreen::new(usize::MAX, usize::MAX);
        assert_eq!(screen.dimensions(), (MAX_DIMENSION, MAX_DIMENSION));
    }

    #[test]
    fn printable_text_and_cursor() {
        let mut screen = TerminalScreen::new(3, 10);
        screen.feed_str("hello");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "hello");
        assert_eq!((snap.cursor.row, snap.cursor.col), (0, 5));
        assert!(!snap.cursor.pending_wrap);
    }

    #[test]
    fn cr_lf_bs_and_tab() {
        let mut screen = TerminalScreen::new(4, 20);
        screen.feed(b"abc\r\ndef");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "abc");
        assert_eq!(snap.row_text(1), "def");
        assert_eq!((snap.cursor.row, snap.cursor.col), (1, 3));

        // A bare LF moves down without returning to column 0.
        let mut screen = TerminalScreen::new(3, 20);
        screen.feed(b"abc\ndef");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "abc");
        assert_eq!(snap.row_text(1), "   def");
        assert_eq!((snap.cursor.row, snap.cursor.col), (1, 6));

        let mut screen = TerminalScreen::new(2, 20);
        screen.feed(b"abc\x08X");
        assert_eq!(screen.snapshot().row_text(0), "abX");

        let mut screen = TerminalScreen::new(2, 20);
        screen.feed(b"a\tb");
        assert_eq!(screen.snapshot().row_text(0), "a       b");
        assert_eq!(screen.snapshot().cursor.col, 9);
    }

    #[test]
    fn csi_cursor_movement() {
        let mut screen = TerminalScreen::new(5, 10);
        screen.feed(b"\x1b[4;7H");
        assert_eq!(screen.cursor().row, 3);
        assert_eq!(screen.cursor().col, 6);
        screen.feed(b"\x1b[2A");
        assert_eq!((screen.cursor().row, screen.cursor().col), (1, 6));
        screen.feed(b"\x1b[3D");
        assert_eq!((screen.cursor().row, screen.cursor().col), (1, 3));
        screen.feed(b"\x1b[2B");
        assert_eq!((screen.cursor().row, screen.cursor().col), (3, 3));
        screen.feed(b"\x1b[4C");
        assert_eq!((screen.cursor().row, screen.cursor().col), (3, 7));
        // Movement is clamped to the screen.
        screen.feed(b"\x1b[99A\x1b[99D");
        assert_eq!((screen.cursor().row, screen.cursor().col), (0, 0));
        screen.feed(b"\x1b[99B\x1b[99C");
        assert_eq!((screen.cursor().row, screen.cursor().col), (4, 9));
        // CHA, VPA, HVP, default parameters.
        screen.feed(b"\x1b[3G");
        assert_eq!(screen.cursor().col, 2);
        screen.feed(b"\x1b[2d");
        assert_eq!(screen.cursor().row, 1);
        screen.feed(b"\x1b[5;9f");
        assert_eq!((screen.cursor().row, screen.cursor().col), (4, 8));
        screen.feed(b"\x1b[H");
        assert_eq!((screen.cursor().row, screen.cursor().col), (0, 0));
        // CNL / CPL.
        screen.feed(b"\x1b[2;5H\x1b[1E");
        assert_eq!((screen.cursor().row, screen.cursor().col), (2, 0));
        screen.feed(b"\x1b[1F");
        assert_eq!((screen.cursor().row, screen.cursor().col), (1, 0));
    }

    #[test]
    fn erase_line_and_display() {
        let mut screen = TerminalScreen::new(3, 6);
        screen.feed_str("11111\r\n22222\r\n33333");
        screen.feed(b"\x1b[2;3H\x1b[K");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(1), "22");
        assert_eq!(snap.row_text(0), "11111");
        assert_eq!(snap.row_text(2), "33333");

        screen.feed(b"\x1b[2;3H\x1b[1K");
        assert_eq!(screen.snapshot().row_text(1), "");
        screen.feed(b"\x1b[2;4H\x1b[2K");
        assert_eq!(screen.snapshot().row_text(1), "");
        assert_eq!(screen.snapshot().row_text(2), "33333");

        // ED 0: cursor to end of screen.
        screen.feed(b"\x1b[1;3H\x1b[J");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "11");
        assert_eq!(snap.row_text(1), "");
        assert_eq!(snap.row_text(2), "");
        assert_eq!((snap.cursor.row, snap.cursor.col), (0, 2));

        // ED 1: start of screen through the cursor.
        let mut screen = TerminalScreen::new(3, 6);
        screen.feed_str("11111\r\n22222\r\n33333");
        screen.feed(b"\x1b[2;3H\x1b[1J");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "");
        assert_eq!(snap.row_text(1), "   22");
        assert_eq!(snap.row_text(2), "33333");

        // ED 2: whole screen, cursor does not move.
        screen.feed(b"\x1b[3;4H\x1b[2J");
        let snap = screen.snapshot();
        assert!(snap.text().trim().is_empty());
        assert_eq!((snap.cursor.row, snap.cursor.col), (2, 3));

        // ECH and ED 3.
        screen.feed(b"\x1b[2;1HABCDEF\x1b[2;2H\x1b[2X");
        assert_eq!(screen.snapshot().row_text(1), "A  DEF");
    }

    #[test]
    fn sgr_basic_colors_and_attributes() {
        let mut screen = TerminalScreen::new(2, 10);
        screen.feed(b"\x1b[1;31;44mX\x1b[0mY");
        let snap = screen.snapshot();
        let x = snap.cell(0, 0).unwrap();
        assert_eq!(x.ch, 'X');
        assert!(x.attrs.bold);
        assert_eq!(x.fg, Color::Indexed(1));
        assert_eq!(x.bg, Color::Indexed(4));
        let y = snap.cell(0, 1).unwrap();
        assert_eq!(y.ch, 'Y');
        assert_eq!(y.fg, Color::Default);
        assert_eq!(y.bg, Color::Default);
        assert!(!y.attrs.bold);

        screen.feed(b"\x1b[3;4;7;9;2mA");
        let a = *screen.snapshot().cell(0, 2).unwrap();
        assert!(
            a.attrs.italic
                && a.attrs.underline
                && a.attrs.inverse
                && a.attrs.strikethrough
                && a.attrs.dim
        );
        screen.feed(b"\x1b[22;23;24;27;29mB");
        let b = *screen.snapshot().cell(0, 3).unwrap();
        assert!(
            !b.attrs.italic
                && !b.attrs.underline
                && !b.attrs.inverse
                && !b.attrs.strikethrough
                && !b.attrs.dim
        );
        screen.feed(b"\x1b[39mC");
        assert_eq!(screen.snapshot().cell(0, 4).unwrap().fg, Color::Default);
        screen.feed(b"\x1b[49mD");
        assert_eq!(screen.snapshot().cell(0, 5).unwrap().bg, Color::Default);
    }

    #[test]
    fn sgr_extended_colors() {
        let mut screen = TerminalScreen::new(3, 20);
        screen.feed(b"\x1b[38;5;196mA");
        screen.feed(b"\x1b[48;5;21mB");
        screen.feed(b"\x1b[38;2;10;20;30mC");
        screen.feed(b"\x1b[48;2;1;2;3mD");
        screen.feed(b"\x1b[38:2:40:50:60mE");
        screen.feed(b"\x1b[38:5:7mF");
        screen.feed(b"\x1b[91;102mG");
        let snap = screen.snapshot();
        assert_eq!(snap.cell(0, 0).unwrap().fg, Color::Indexed(196));
        assert_eq!(snap.cell(0, 1).unwrap().bg, Color::Indexed(21));
        assert_eq!(snap.cell(0, 2).unwrap().fg, Color::Rgb(10, 20, 30));
        assert_eq!(snap.cell(0, 3).unwrap().bg, Color::Rgb(1, 2, 3));
        assert_eq!(snap.cell(0, 4).unwrap().fg, Color::Rgb(40, 50, 60));
        assert_eq!(snap.cell(0, 5).unwrap().fg, Color::Indexed(7));
        let g = snap.cell(0, 6).unwrap();
        assert_eq!(g.fg, Color::Indexed(9));
        assert_eq!(g.bg, Color::Indexed(10));
    }

    #[test]
    fn autowrap_and_pending_wrap() {
        let mut screen = TerminalScreen::new(3, 5);
        screen.feed(b"abcdefg");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "abcde");
        assert_eq!(snap.row_text(1), "fg");
        assert_eq!((snap.cursor.row, snap.cursor.col), (1, 2));

        // Exactly filling a row does not wrap until the next printable character.
        let mut screen = TerminalScreen::new(3, 5);
        screen.feed(b"abcde");
        assert_eq!((screen.cursor().row, screen.cursor().col), (0, 4));
        assert!(screen.cursor().pending_wrap);
        screen.feed(b"\r\nX");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "abcde");
        assert_eq!(snap.row_text(1), "X");
        assert!(!snap.cursor.pending_wrap);

        // With autowrap off, characters overwrite the last column.
        let mut screen = TerminalScreen::new(2, 5);
        screen.feed(b"\x1b[?7labcdef");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "abcdf");
        assert_eq!(snap.row_text(1), "");
        assert!(!snap.modes.autowrap);
        // Re-enable wrapping.
        screen.feed(b"\x1b[?7h");
        assert!(screen.modes().autowrap);
    }

    #[test]
    fn scrollback_and_visible_scroll() {
        let mut screen = TerminalScreen::new(3, 10);
        screen.feed_str("1\r\n2\r\n3\r\n4\r\n5");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "3");
        assert_eq!(snap.row_text(1), "4");
        assert_eq!(snap.row_text(2), "5");
        assert_eq!(snap.scrollback_len, 2);
        let history = screen.scrollback(10);
        assert_eq!(history.len(), 2);
        assert_eq!(cells_to_text(&history[0]), "1");
        assert_eq!(cells_to_text(&history[1]), "2");
        // max_lines limits to the most recent lines.
        let history = screen.scrollback(1);
        assert_eq!(history.len(), 1);
        assert_eq!(cells_to_text(&history[0]), "2");
        assert_eq!(screen.scrollback_len(), 2);
    }

    #[test]
    fn scrollback_limit_is_enforced() {
        let mut screen = TerminalScreen::with_scrollback(2, 10, 2);
        screen.feed_str("1\r\n2\r\n3\r\n4\r\n5\r\n6");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "5");
        assert_eq!(snap.row_text(1), "6");
        assert_eq!(snap.scrollback_len, 2);
        let history = screen.scrollback(10);
        assert_eq!(cells_to_text(&history[0]), "3");
        assert_eq!(cells_to_text(&history[1]), "4");

        // Zero disables scrollback.
        let mut screen = TerminalScreen::with_scrollback(2, 10, 0);
        screen.feed_str("1\r\n2\r\n3\r\n4");
        assert_eq!(screen.scrollback_len(), 0);
        assert_eq!(screen.scrollback(10).len(), 0);

        // Lowering the limit trims immediately.
        let mut screen = TerminalScreen::with_scrollback(2, 10, 10);
        screen.feed_str("1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8");
        assert!(screen.scrollback_len() > 2);
        screen.set_scrollback_limit(2);
        assert_eq!(screen.scrollback_len(), 2);
    }

    #[test]
    fn reverse_index_pulls_scrollback_back() {
        let mut screen = TerminalScreen::new(2, 10);
        screen.feed_str("1\r\n2\r\n3");
        // rows: ["2", "3"], scrollback ["1"], cursor at (1, 1)
        assert_eq!(screen.scrollback_len(), 1);
        screen.feed(b"\x1b[1;1H\x1bM");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "1");
        assert_eq!(snap.row_text(1), "2");
        assert_eq!(screen.scrollback_len(), 0);
        assert_eq!((snap.cursor.row, snap.cursor.col), (0, 0));
    }

    #[test]
    fn scroll_region_limits_scrolling() {
        let mut screen = TerminalScreen::new(4, 10);
        screen.feed_str("A\r\nB\r\nC\r\nD");
        // Region is rows 2..=3 (zero-based 1..=2); cursor is on the last row of the region.
        screen.feed(b"\x1b[2;3r\x1b[3;1H\r\nE");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "A");
        assert_eq!(snap.row_text(1), "C");
        assert_eq!(snap.row_text(2), "E");
        assert_eq!(snap.row_text(3), "D");
        assert_eq!(snap.cursor.row, 2);
        assert_eq!(screen.scrollback_len(), 0);

        // CSI S / CSI T scroll within the region.
        screen.feed(b"\x1b[1S");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(1), "E");
        assert_eq!(snap.row_text(2), "");
        screen.feed(b"\x1b[1T");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(1), "");
        assert_eq!(snap.row_text(2), "E");

        // Resetting the region restores full-screen scrolling; out-of-region lines are untouched by IL/DL.
        screen.feed(b"\x1b[r\x1b[2;1H\x1b[1L");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "A");
        assert_eq!(snap.row_text(1), "");
        assert_eq!(snap.row_text(2), "");
        assert_eq!(snap.row_text(3), "E");
    }

    #[test]
    fn insert_delete_lines_and_chars() {
        let mut screen = TerminalScreen::new(3, 6);
        screen.feed_str("aaaaaa\r\nbbbbbb\r\ncccccc");
        screen.feed(b"\x1b[2;2H\x1b[1L");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "aaaaaa");
        assert_eq!(snap.row_text(1), "");
        assert_eq!(snap.row_text(2), "bbbbbb");
        // The last line scrolled off the bottom.
        screen.feed(b"\x1b[2;2H\x1b[1M");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(1), "bbbbbb");
        assert_eq!(snap.row_text(2), "");
        assert_eq!(screen.scrollback_len(), 0);

        screen.feed(b"\x1b[1;1H\x1b[2@");
        assert_eq!(screen.snapshot().row_text(0), "  aaaa");
        screen.feed(b"\x1b[1;2H\x1b[2P");
        assert_eq!(screen.snapshot().row_text(0), " aaa");
        screen.feed(b"\x1b[1;1H\x1b[4hXY\x1b[4l");
        assert_eq!(screen.snapshot().row_text(0), "XY aaa");
    }

    #[test]
    fn save_restore_cursor_and_pending_wrap_cancel() {
        let mut screen = TerminalScreen::new(3, 10);
        screen.feed(b"\x1b[2;5H\x1b[31m\x1b7\x1b[1;1H\x1b[0mZ\x1b8Q");
        let snap = screen.snapshot();
        assert_eq!(snap.cell(1, 4).unwrap().ch, 'Q');
        assert_eq!(snap.cell(1, 4).unwrap().fg, Color::Indexed(1));
        assert_eq!(snap.cell(0, 0).unwrap().ch, 'Z');
        assert_eq!(snap.cell(0, 0).unwrap().fg, Color::Default);
        assert_eq!((snap.cursor.row, snap.cursor.col), (1, 5));

        // Moving the cursor cancels a pending wrap.
        let mut screen = TerminalScreen::new(2, 4);
        screen.feed(b"abcd");
        assert!(screen.cursor().pending_wrap);
        screen.feed(b"\x1b[1;2HX");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "aXcd");
        assert_eq!(snap.row_text(1), "");
    }

    #[test]
    fn alternate_screen_roundtrip() {
        let mut screen = TerminalScreen::new(3, 10);
        screen.feed_str("MAIN");
        screen.feed(b"\x1b[?1049h");
        let snap = screen.snapshot();
        assert!(snap.alternate_screen);
        assert_eq!(snap.text().trim(), "");
        assert_eq!((snap.cursor.row, snap.cursor.col), (0, 0));
        screen.feed_str("ALT\r\nX");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "ALT");
        assert_eq!(snap.row_text(1), "X");
        screen.feed(b"\x1b[?1049l");
        let snap = screen.snapshot();
        assert!(!snap.alternate_screen);
        assert_eq!(snap.row_text(0), "MAIN");
        assert_eq!((snap.cursor.row, snap.cursor.col), (0, 4));

        // Scrolling on the alternate screen never adds scrollback.
        screen.feed(b"\x1b[?47h");
        screen.feed_str("a\r\nb\r\nc\r\nd\r\ne\r\nf");
        assert_eq!(screen.scrollback_len(), 0);
        screen.feed(b"\x1b[?47l");
        assert_eq!(screen.snapshot().row_text(0), "MAIN");
        assert_eq!((screen.cursor().row, screen.cursor().col), (0, 4));

        // The cursor position is preserved across a plain 47h/47l switch.
        screen.feed(b"\x1b[2;3H\x1b[?47h\x1b[?47l");
        assert_eq!((screen.cursor().row, screen.cursor().col), (1, 2));
    }

    #[test]
    fn origin_mode_and_scroll_region_home() {
        let mut screen = TerminalScreen::new(5, 10);
        screen.feed(b"\x1b[2;4r\x1b[?6h\x1b[1;1H");
        assert_eq!((screen.cursor().row, screen.cursor().col), (1, 0));
        screen.feed(b"\x1b[2;1H");
        assert_eq!(screen.cursor().row, 2);
        screen.feed(b"\x1b[99;1H");
        assert_eq!(screen.cursor().row, 3);
        // LF at the bottom margin scrolls the region.
        screen.feed_str("R1\x1b[4;1H\r\nR2");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "");
        assert_eq!(snap.row_text(1), "");
        assert_eq!(snap.row_text(2), "R1");
        assert_eq!(snap.row_text(3), "R2");
        assert_eq!(snap.row_text(4), "");
        screen.feed(b"\x1b[?6l");
        assert_eq!((screen.cursor().row, screen.cursor().col), (0, 0));
        assert_eq!(screen.scrollback_len(), 0);
    }

    #[test]
    fn wide_characters_occupy_two_cells() {
        let mut screen = TerminalScreen::new(3, 6);
        screen.feed_str("a中b");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "a中b");
        assert_eq!(snap.cell(0, 0).unwrap().ch, 'a');
        assert_eq!(snap.cell(0, 1).unwrap().ch, '中');
        assert!(!snap.cell(0, 1).unwrap().wide_tail);
        assert!(snap.cell(0, 2).unwrap().wide_tail);
        assert_eq!(snap.cell(0, 3).unwrap().ch, 'b');
        assert_eq!(snap.cursor.col, 4);

        // A wide glyph that does not fit at the end of a row wraps first.
        let mut screen = TerminalScreen::new(2, 3);
        screen.feed_str("ab中");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "ab");
        assert_eq!(snap.row_text(1), "中");
        assert_eq!(snap.cursor.row, 1);
        assert_eq!(snap.cursor.col, 2);

        // Overwriting the tail of a wide glyph clears the lead (no orphan tail).
        let mut screen = TerminalScreen::new(2, 6);
        screen.feed_str("中");
        screen.feed(b"\x1b[1;2HX");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), " X");
        assert!(!snap.cell(0, 1).unwrap().wide_tail);
        assert_eq!(snap.cell(0, 1).unwrap().ch, 'X');

        // UTF-8 split across feeds and cursor width accounting.
        let mut screen = TerminalScreen::new(2, 10);
        let bytes = "é中".as_bytes();
        for byte in bytes {
            screen.feed(&[*byte]);
        }
        assert_eq!(screen.snapshot().row_text(0), "é中");
        assert_eq!(screen.cursor().col, 3);
    }

    #[test]
    fn escape_sequences_split_across_feeds() {
        let mut screen = TerminalScreen::new(2, 10);
        screen.feed(b"\x1b[3");
        screen.feed(b"1");
        screen.feed(b"mRED");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "RED");
        assert_eq!(snap.cell(0, 0).unwrap().fg, Color::Indexed(1));
        // Complete a split OSC sequence.
        screen.feed(b"\x1b]0;split");
        screen.feed(b"-title\x07");
        assert_eq!(screen.title(), Some("split-title"));
    }

    #[test]
    fn terminal_queries_generate_replies() {
        let mut screen = TerminalScreen::new(24, 80);
        // Cursor position report requested by ConPTY at startup.
        screen.feed(b"\x1b[6n");
        assert_eq!(screen.take_replies(), b"\x1b[1;1R");
        assert!(!screen.has_pending_replies());
        assert_eq!(screen.take_replies(), b"");

        screen.feed(b"\x1b[5;10H\x1b[6n");
        assert_eq!(screen.take_replies(), b"\x1b[5;10R");
        screen.feed(b"\x1b[5n");
        assert_eq!(screen.take_replies(), b"\x1b[0n");
        screen.feed(b"\x1b[?6n");
        assert_eq!(screen.take_replies(), b"\x1b[?5;10R");
        screen.feed(b"\x1b[c");
        assert_eq!(screen.take_replies(), b"\x1b[?6c");
        screen.feed(b"\x1b[18t");
        assert_eq!(screen.take_replies(), b"\x1b[8;24;80t");
        // Unknown queries are not answered.
        screen.feed(b"\x1b[>c\x1b[14t\x1b[?999n");
        assert_eq!(screen.take_replies(), b"");

        // With origin mode the reported row is relative to the top margin.
        screen.feed(b"\x1b[3;6r\x1b[?6h\x1b[2;1H\x1b[6n");
        assert_eq!(screen.take_replies(), b"\x1b[2;1R");
        // Clearing discards stale replies.
        screen.feed(b"\x1b[6n");
        assert!(screen.has_pending_replies());
        screen.clear();
        assert!(!screen.has_pending_replies());
    }

    #[test]
    fn osc_title_and_ignored_strings() {
        let mut screen = TerminalScreen::new(2, 20);
        screen.feed(b"\x1b]0;My Title\x07");
        assert_eq!(screen.title(), Some("My Title"));
        screen.feed(b"\x1b]2;Other\x1b\\");
        assert_eq!(screen.title(), Some("Other"));
        screen.feed(b"\x1b]0;\x07");
        assert_eq!(screen.title(), None);
        // OSC 8 hyperlink is consumed and does not print text.
        screen.feed(b"\x1b]8;;https://example.com\x1b\\LINK\x1b]8;;\x1b\\");
        assert_eq!(screen.snapshot().row_text(0), "LINK");
        // DCS is consumed and does not print text.
        screen.feed(b"\x1bPq#0;2;0;0;0\x1b\\");
        assert_eq!(screen.snapshot().row_text(0), "LINK");
        screen.feed(b"!");
        assert_eq!(screen.snapshot().row_text(0), "LINK!");
    }

    #[test]
    fn modes_and_soft_reset() {
        let mut screen = TerminalScreen::new(3, 10);
        assert!(screen.modes().autowrap);
        assert!(screen.modes().cursor_visible);
        screen.feed(b"\x1b[?25l\x1b[?7l\x1b[?1h\x1b[?2004h\x1b[4h\x1b[?12h");
        let snap = screen.snapshot();
        assert!(!snap.cursor.visible);
        assert!(!snap.modes.autowrap);
        assert!(snap.modes.application_cursor_keys);
        assert!(snap.modes.bracketed_paste);
        assert!(snap.modes.insert);
        assert!(snap.modes.cursor_blink);
        screen.feed(b"\x1b[?25h\x1b[?7h\x1b[?1l\x1b[?2004l\x1b[4l\x1b[?12l");
        let snap = screen.snapshot();
        assert!(snap.cursor.visible && snap.modes.autowrap);
        assert!(
            !snap.modes.application_cursor_keys
                && !snap.modes.bracketed_paste
                && !snap.modes.insert
                && !snap.modes.cursor_blink
        );
        // DECRC without a prior DECSC homes the cursor and resets the pen.
        screen.feed(b"\x1b[2;3H\x1b[31m\x1b8");
        let snap = screen.snapshot();
        assert_eq!((snap.cursor.row, snap.cursor.col), (0, 0));
        assert!(snap.modes.autowrap);

        // Soft reset (CSI ! p) does not clear the screen.
        let mut screen = TerminalScreen::new(2, 10);
        screen.feed(b"keep\x1b[?25l\x1b[?7l\x1b[!p");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "keep");
        assert!(snap.cursor.visible);
        assert!(snap.modes.autowrap);
    }

    #[test]
    fn resize_preserves_top_left_and_clamps_cursor() {
        let mut screen = TerminalScreen::new(3, 6);
        screen.feed_str("abcdef\r\nghijkl\r\nmnopqr");
        screen.feed(b"\x1b[3;6H");
        screen.resize(2, 4);
        let snap = screen.snapshot();
        assert_eq!((snap.rows, snap.cols), (2, 4));
        assert_eq!(snap.row_text(0), "abcd");
        assert_eq!(snap.row_text(1), "ghij");
        assert_eq!((snap.cursor.row, snap.cursor.col), (1, 3));
        screen.resize(4, 8);
        let snap = screen.snapshot();
        assert_eq!((snap.rows, snap.cols), (4, 8));
        assert_eq!(snap.row_text(0), "abcd");
        assert_eq!(snap.row_text(1), "ghij");
        assert_eq!(snap.row_text(2), "");
        assert_eq!(snap.row_text(3), "");
    }

    #[test]
    fn resize_keeps_scrollback_and_wide_pairs_consistent() {
        let mut screen = TerminalScreen::new(2, 4);
        screen.feed_str("中a\r\nb\r\nc\r\nd");
        // Two lines scrolled into scrollback; widen the screen so they are padded.
        assert_eq!(screen.scrollback_len(), 2);
        screen.resize(3, 5);
        let history = screen.scrollback(5);
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].len(), 5);
        assert_eq!(cells_to_text(&history[0]), "中a");
        assert_eq!(cells_to_text(&history[1]), "b");
        assert_eq!(screen.snapshot().cols, 5);
        // Shrinking through a wide glyph removes the orphaned tail or lead.
        screen.resize(3, 1);
        let snap = screen.snapshot();
        assert_eq!(snap.cols, 1);
        for row in 0..snap.rows {
            let cell = snap.cell(row, 0).unwrap();
            assert!(
                !cell.wide_tail,
                "row {row} must not start with an orphan tail"
            );
        }
        assert_eq!(screen.scrollback(5)[0].len(), 1);
    }

    #[test]
    fn clear_and_reset() {
        let mut screen = TerminalScreen::new(2, 10);
        screen.feed(b"\x1b]0;A title\x07hello\r\nworld\r\nmore");
        screen.feed(b"\x1b[?25l");
        screen.clear();
        let snap = screen.snapshot();
        assert_eq!(snap.text().trim(), "");
        assert_eq!((snap.cursor.row, snap.cursor.col), (0, 0));
        assert_eq!(screen.scrollback_len(), 0);
        assert!(snap.cursor.visible);
        assert_eq!(screen.title(), Some("A title"));
        screen.feed(b"\x1b]0;Another\x07");
        screen.reset();
        assert_eq!(screen.title(), None);
        assert_eq!(screen.scrollback_len(), 0);
    }

    #[test]
    fn tabs_and_repeat_and_decaln() {
        let mut screen = TerminalScreen::new(2, 20);
        // Default stops are 8 and 16; add a custom stop at column 5 (zero-based).
        screen.feed(b"\x1b[1;6H\x1bH\x1b[1;1H\tX");
        assert_eq!(screen.snapshot().cell(0, 5).unwrap().ch, 'X');
        // Clear the custom stop, then the next tab from column 0 lands on column 8.
        screen.feed(b"\x1b[1;6H\x1b[g\x1b[1;1H\tY");
        assert_eq!(screen.snapshot().cell(0, 8).unwrap().ch, 'Y');
        // Backtab from column 18 lands on the previous stop, column 16.
        screen.feed(b"\x1b[19G\x1b[ZQ");
        assert_eq!(screen.snapshot().cell(0, 16).unwrap().ch, 'Q');
        // Clear all stops: a forward tab goes to the last column.
        screen.feed(b"\x1b[3g\x1b[1;1H\tZ");
        assert_eq!(screen.snapshot().cell(0, 19).unwrap().ch, 'Z');

        let mut screen = TerminalScreen::new(2, 10);
        screen.feed(b"A\x1b[3b");
        assert_eq!(screen.snapshot().row_text(0), "AAAA");

        // DECALN fills the screen with 'E'.
        screen.feed(b"\x1b#8");
        let snap = screen.snapshot();
        assert_eq!(snap.row_text(0), "EEEEEEEEEE");
        assert_eq!(snap.row_text(1), "EEEEEEEEEE");
        assert_eq!((snap.cursor.row, snap.cursor.col), (0, 0));

        // RIS hard reset.
        screen.feed(b"junk\x1bc");
        assert!(screen.snapshot().text().trim().is_empty());
    }
}
