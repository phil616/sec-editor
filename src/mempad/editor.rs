use cpui::{Color, CursorIcon, Font, FontKind, Key, KeyCode, Painter, Rect, Shortcut, Sizing, Ui};
use cpui_render::{Direction, FontSystem};
use winc_core::{
    EditKind, Lines, Selection,
    edit::{self, EditOptions},
    movement,
};

use crate::document::Document;

const PAD: f32 = 10.0;
const SCROLLBAR: f32 = 10.0;
// Shape a bounded window of a long line. Keep pixel coordinates local to that window.
const WINDOW_CHARS: usize = 2048;
const DEFAULT_FONT_SIZE: f32 = 15.0;

#[derive(Clone, Copy)]
pub enum EditCommand {
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    SelectAll,
    DuplicateLines,
    DeleteLines,
    MoveUp,
    MoveDown,
}

#[derive(Default)]
pub struct Editor {
    pub document: Document,
    top: f64,
    first_col: usize,
    left: f32,
    font_size: f32,
    goal: Option<(usize, f32)>,
    drag: Option<Drag>,
    pub focus: bool,
    pub has_focus: bool,
    pub reveal: bool,
    pub syntax_colors: bool,
    pub tab_indent: bool,
    pub font_kind: Option<FontKind>,
}

#[derive(Clone, Copy)]
enum Drag {
    Selection(SelectionDrag),
    Scrollbar(f32),
}

#[derive(Clone, Copy)]
enum SelectionDrag {
    Character(usize),
    Word(Selection),
    Line(Selection),
}

impl SelectionDrag {
    fn line(text: &ropey::Rope, position: usize) -> Selection {
        let line = text.line_of(position);
        let end = if line + 1 < text.len_lines() {
            text.line_start(line + 1)
        } else {
            text.end_pos()
        };
        Selection::new(text.line_start(line), end)
    }

    fn word(text: &ropey::Rope, position: usize) -> Selection {
        let (start, end) = movement::word_at(text, position);
        Selection::new(start, end)
    }

    fn at(self, text: &ropey::Rope, position: usize) -> Selection {
        let (anchor, target) = match self {
            Self::Character(anchor) => return Selection::new(anchor, position),
            Self::Word(anchor) => (anchor, Self::word(text, position)),
            Self::Line(anchor) => (anchor, Self::line(text, position)),
        };
        if target.from() < anchor.from() {
            Selection::new(anchor.to(), target.from())
        } else {
            Selection::new(anchor.from(), target.to().max(anchor.to()))
        }
    }
}

impl Editor {
    pub fn new(document: Document) -> Self {
        Self {
            document,
            font_size: DEFAULT_FONT_SIZE,
            focus: true,
            ..Self::default()
        }
    }

    pub fn replace(&mut self, document: Document) {
        *self = Self {
            font_size: self.font_size,
            syntax_colors: self.syntax_colors,
            tab_indent: self.tab_indent,
            font_kind: self.font_kind,
            ..Self::new(document)
        };
    }

    pub fn zoom(&mut self, amount: f32) {
        self.font_size = (self.font_size + amount).clamp(10.0, 32.0);
        self.reveal = true;
    }

    pub fn reset_zoom(&mut self) {
        self.font_size = DEFAULT_FONT_SIZE;
        self.reveal = true;
    }

    pub fn jump_to(&mut self, line: usize, column: usize) {
        let text = &self.document.text;
        let line = line.min(text.len_lines() - 1);
        let col = column.min(text.line_len(line));
        let point = text.line_start(line) + col;
        self.document.selection = Selection::point(movement::snap_to_grapheme(text, point));
        self.goal = None;
        self.reveal = true;
        self.focus = true;
    }

    pub fn command(&mut self, ui: &mut Ui<'_>, command: EditCommand) {
        let doc = &mut self.document;
        let selection = doc.selection;
        let text = &doc.text;
        let transaction = match command {
            EditCommand::Undo | EditCommand::Redo => {
                let restored = if matches!(command, EditCommand::Undo) {
                    doc.history.undo(&mut doc.text)
                } else {
                    doc.history.redo(&mut doc.text)
                };
                if let Some(restored) = restored {
                    doc.selection = restored.selection;
                    self.reveal = true;
                }
                None
            }
            EditCommand::Copy | EditCommand::Cut if !selection.is_empty() => {
                let copied = text.slice(selection.range()).to_string();
                if matches!(command, EditCommand::Cut) {
                    if ui.try_copy_text(&copied) {
                        edit::delete_forward(text, selection, false)
                    } else {
                        ui.toast("剪贴板不可用，已保留选中的文字").warning();
                        None
                    }
                } else {
                    ui.copy_text(copied);
                    None
                }
            }
            EditCommand::Paste => {
                if let Some(text) = ui.clipboard_text() {
                    self.insert(&text, EditKind::Other);
                }
                None
            }
            EditCommand::SelectAll => {
                doc.selection = Selection::new(0, text.end_pos());
                self.reveal = true;
                None
            }
            EditCommand::DuplicateLines => Some(edit::copy_lines(
                text,
                selection,
                true,
                &options(doc, self.tab_indent),
            )),
            EditCommand::DeleteLines => edit::delete_lines(text, selection),
            EditCommand::MoveUp => edit::move_lines(text, selection, false),
            EditCommand::MoveDown => edit::move_lines(text, selection, true),
            _ => None,
        };
        if let Some(transaction) = transaction {
            self.document.apply(transaction);
            self.reveal = true;
        }
        self.goal = None;
        self.focus = true;
        ui.request_repaint();
    }

    fn insert(&mut self, input: &str, kind: EditKind) {
        let doc = &mut self.document;
        let normalized = input
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\0', "");
        if normalized.is_empty() {
            return;
        }
        let normalized = if doc.ending.as_str() == "\n" {
            normalized
        } else {
            normalized.replace('\n', doc.ending.as_str())
        };
        doc.apply(edit::replace_selection(
            &doc.text,
            doc.selection,
            &normalized,
            kind,
        ));
        self.goal = None;
        self.reveal = true;
    }

    pub fn ui(&mut self, ui: &mut Ui<'_>, active: bool) {
        let font = Font::new(self.font_kind.unwrap_or(FontKind::Mono), self.font_size);
        let fonts = ui.font_system().clone();
        let metrics = fonts.metrics(font);
        let row = ((metrics.ascent + metrics.descent).max(self.font_size) + 6.0).ceil();
        let digits = self.document.text.len_lines().to_string().len();
        let gutter = (fonts.measure(font, "0") * digits.max(3) as f32 + 26.0).ceil();

        let response = ui
            .canvas(Sizing::FILL, Sizing::FILL)
            .ime()
            .keys(&[Key::Tab, Key::PageUp, Key::PageDown])
            .aria_label("文档正文")
            .paint(|p| self.paint(p, &fonts, font, row, gutter));
        self.has_focus = response.focused();
        if !active {
            self.drag = None;
            return;
        }

        if std::mem::take(&mut self.focus) {
            ui.focus(&response);
            ui.request_repaint();
        }

        let rect = response.rect();
        if rect.h <= 0.0 {
            return;
        }

        let max_top = self.max_top(rect.h, row);
        self.top = self.top.min(max_top);
        let mut redraw = false;
        let input = ui.input();
        if response.hovered() && (input.scroll != 0.0 || input.scroll_x != 0.0) {
            let (dx, dy) = if input.shift {
                (input.scroll + input.scroll_x, 0.0)
            } else {
                (input.scroll_x, input.scroll)
            };
            self.top = (self.top + f64::from(dy)).clamp(0.0, max_top);
            if dx != 0.0 {
                let y = input.pointer.map_or(0.0, |(_, y)| y - rect.y);
                let line = self.line_at(y, row).min(self.document.text.len_lines() - 1);
                self.scroll_x(line, dx, &fonts, font);
            }
            redraw = true;
        }

        if let Some((x, y)) = input.pointer.map(|(x, y)| (x - rect.x, y - rect.y)) {
            if response.hovered() && x < rect.w - SCROLLBAR && x >= gutter {
                ui.set_cursor(CursorIcon::Text);
            }
            let input = ui.input();
            if response.hovered() && input.pressed {
                if x >= rect.w - SCROLLBAR && max_top > 0.0 {
                    let (start, height) = self.thumb(rect.h, row);
                    let offset = if (start..=start + height).contains(&y) {
                        y - start
                    } else {
                        height / 2.0
                    };
                    self.drag = Some(Drag::Scrollbar(offset));
                } else {
                    let pos = self.hit(x, y, &fonts, font, row, gutter);
                    let text = &self.document.text;
                    let selection = match ui.press_count_on(&response) {
                        2 if !input.shift => SelectionDrag::Word(SelectionDrag::word(text, pos)),
                        3 if !input.shift => SelectionDrag::Line(SelectionDrag::line(text, pos)),
                        _ => SelectionDrag::Character(if input.shift {
                            self.document.selection.anchor
                        } else {
                            pos
                        }),
                    };
                    self.document.selection = selection.at(text, pos);
                    self.goal = None;
                    self.drag = Some(Drag::Selection(selection));
                }
                ui.grab(&response);
                redraw = true;
            }
            let input = ui.input();
            if input.down || input.released {
                match self.drag {
                    Some(Drag::Selection(drag)) => {
                        let pos = self.hit(x, y, &fonts, font, row, gutter);
                        let selection = drag.at(&self.document.text, pos);
                        redraw |= self.document.selection != selection;
                        self.document.selection = selection;
                        if input.down && !(0.0..rect.h).contains(&y) {
                            self.top = (self.top + f64::from(if y < 0.0 { -row } else { row }))
                                .clamp(0.0, max_top);
                            if self.top > 0.0 && self.top < max_top {
                                ui.request_repaint();
                            }
                            redraw = true;
                        }
                    }
                    Some(Drag::Scrollbar(offset)) => {
                        let (_, height) = self.thumb(rect.h, row);
                        let top =
                            f64::from(((y - offset) / (rect.h - height).max(1.0)).clamp(0.0, 1.0))
                                * max_top;
                        redraw |= top != self.top;
                        self.top = top;
                    }
                    None => {}
                }
            }
        }
        if !ui.input().down {
            self.drag = None;
        }

        if response.focused() {
            let page = (rect.h / row).floor().max(1.0) as isize;
            self.keyboard(ui, &response, &fonts, font, page);
        }
        if std::mem::take(&mut self.reveal) {
            let (line, col) = self
                .document
                .text
                .pos_to_line_col(self.document.selection.head);
            let y = line as f64 * f64::from(row);
            self.top = self
                .top
                .clamp(y - f64::from((rect.h - row).max(0.0)), y)
                .clamp(0.0, max_top);
            let length = self.document.text.line_len(line);
            // Recenter before reaching a window edge. Absolute document columns remain integers
            // even when the full line would span more pixels than an f32 can represent.
            if length <= WINDOW_CHARS
                || (self.first_col > 0 && col < self.first_col + WINDOW_CHARS / 4)
                || col >= self.first_col + 3 * WINDOW_CHARS / 4
            {
                let first = col
                    .saturating_sub(WINDOW_CHARS / 2)
                    .min(length.saturating_sub(WINDOW_CHARS));
                if first != self.first_col {
                    self.first_col = first;
                    self.left = 0.0;
                }
            }
            let x = DisplayLine::new(&self.document, line, self.first_col).caret(&fonts, font, col);
            let width = (rect.w - gutter - PAD * 2.0 - SCROLLBAR).max(1.0);
            self.left = self.left.clamp(x - width, x).max(0.0);
            redraw = true;
        }
        if redraw {
            ui.request_repaint();
        }
        if let Some(Some(command)) = ui.context_menu(&response).children(|ui| {
            let items = [
                ("剪切", EditCommand::Cut),
                ("复制", EditCommand::Copy),
                ("粘贴", EditCommand::Paste),
                ("全选", EditCommand::SelectAll),
            ];
            let mut command = None;
            for (label, item) in items {
                let disabled = matches!(item, EditCommand::Cut | EditCommand::Copy)
                    && self.document.selection.is_empty();
                if ui.menu_item(label).disabled(disabled).clicked() {
                    command = Some(item);
                }
            }
            command
        }) {
            self.command(ui, command);
        }
    }

    fn keyboard(
        &mut self,
        ui: &mut Ui<'_>,
        response: &cpui::Response,
        fonts: &FontSystem,
        font: Font,
        page: isize,
    ) {
        let typed = ui.ime_on(response).map_or("", |ime| ime.text());
        if !typed.is_empty() {
            let kind = if ui.input().shortcuts.contains(&Shortcut::command('v')) {
                EditKind::Other
            } else {
                EditKind::Typing
            };
            self.insert(typed, kind);
        }

        // A fast Ctrl+End can be pressed and released between two frames. Keep the
        // modifiers recorded on each Home/End press, in the same order as the editing keys.
        let home_end: Vec<_> = ui
            .input()
            .shortcuts
            .iter()
            .filter(|press| matches!(press.key, KeyCode::Named(Key::Home | Key::End)))
            .map(|press| press.mods)
            .collect();
        let mut home_end = home_end.into_iter();
        let keys = ui.input().keys.clone();
        for key in keys {
            if !ui.key_pressed_on(response, key) {
                continue;
            }
            let mods = if matches!(key, Key::Home | Key::End) && !cfg!(target_os = "macos") {
                home_end.next()
            } else {
                None
            };
            let command = mods.map_or(ui.input().command, |mods| mods.ctrl);
            let extend = mods.map_or(ui.input().shift, |mods| mods.shift);
            let doc = &mut self.document;
            let text = &doc.text;
            let selection = doc.selection;
            let head = selection.head;
            let (line, col) = text.pos_to_line_col(head);
            let options = options(doc, self.tab_indent);
            let change = match key {
                Key::Backspace => edit::backspace(text, selection, command, &options),
                Key::Delete => edit::delete_forward(text, selection, command),
                Key::Enter => Some(edit::newline(text, selection, &options)),
                Key::Tab if extend => edit::outdent(text, selection, &options),
                Key::Tab => Some(edit::indent(text, selection, &options)),
                Key::Copy | Key::Cut => {
                    self.command(
                        ui,
                        if key == Key::Cut {
                            EditCommand::Cut
                        } else {
                            EditCommand::Copy
                        },
                    );
                    continue;
                }
                _ => None,
            };
            if let Some(change) = change {
                doc.apply(change);
                self.goal = None;
                self.reveal = true;
                continue;
            }

            let next = match key {
                Key::Left if !extend && !selection.is_empty() => selection.from(),
                Key::Right if !extend && !selection.is_empty() => selection.to(),
                Key::Left => movement::prev_grapheme(text, head),
                Key::Right => movement::next_grapheme(text, head),
                Key::WordLeft => movement::prev_word(text, head),
                Key::WordRight => movement::next_word(text, head),
                Key::Home if command && !cfg!(target_os = "macos") => 0,
                Key::End if command && !cfg!(target_os = "macos") => text.end_pos(),
                Key::Home => movement::smart_home(text, head),
                Key::End => text.line_end(line),
                Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                    let delta = match key {
                        Key::Up => -1,
                        Key::Down => 1,
                        Key::PageUp => -page,
                        _ => page,
                    };
                    let (first, x) = *self.goal.get_or_insert_with(|| {
                        let first = if col < self.first_col || col >= self.first_col + WINDOW_CHARS
                        {
                            col.saturating_sub(WINDOW_CHARS / 2)
                        } else {
                            self.first_col
                        };
                        (
                            first,
                            DisplayLine::new(doc, line, first).caret(fonts, font, col),
                        )
                    });
                    match line.checked_add_signed(delta) {
                        None => 0,
                        Some(target) if target >= text.len_lines() => text.end_pos(),
                        Some(target) => {
                            text.line_start(target)
                                + DisplayLine::new(doc, target, first).index(fonts, font, x)
                        }
                    }
                }
                Key::SelectAll => {
                    doc.selection = Selection::new(0, text.end_pos());
                    self.goal = None;
                    self.reveal = true;
                    continue;
                }
                _ => continue,
            };
            if !matches!(key, Key::Up | Key::Down | Key::PageUp | Key::PageDown) {
                self.goal = None;
            }
            doc.selection = selection.moved_to(next, extend);
            self.reveal = true;
        }

        if ui.shortcut_pressed(Shortcut::command('z').shift())
            || ui.shortcut_pressed(Shortcut::command('y'))
        {
            self.command(ui, EditCommand::Redo);
        } else if ui.shortcut_pressed(Shortcut::command('z')) {
            self.command(ui, EditCommand::Undo);
        }
    }

    fn scroll_x(&mut self, line: usize, dx: f32, fonts: &FontSystem, font: Font) {
        let length = self.document.text.line_len(line);
        let mut left = self.left + dx;
        if left < 0.0 && self.first_col > 0 {
            let previous = self.first_col;
            self.first_col = previous.min(length).saturating_sub(WINDOW_CHARS / 2);
            let display = DisplayLine::new(&self.document, line, self.first_col);
            left += display.caret(fonts, font, previous.min(length));
        } else if dx > 0.0 && self.first_col + WINDOW_CHARS < length {
            let display = DisplayLine::new(&self.document, line, self.first_col);
            let next = self.first_col + WINDOW_CHARS / 2;
            let offset = display.caret(fonts, font, next);
            if left >= offset {
                left -= offset;
                self.first_col = next;
            }
        }
        self.left = left.max(0.0);
    }

    fn line_at(&self, y: f32, row: f32) -> usize {
        ((self.top + f64::from(y)) / f64::from(row))
            .floor()
            .max(0.0) as usize
    }

    fn max_top(&self, height: f32, row: f32) -> f64 {
        (self.document.text.len_lines() as f64 * f64::from(row) - f64::from(height)).max(0.0)
    }

    fn thumb(&self, height: f32, row: f32) -> (f32, f32) {
        let total = self.document.text.len_lines() as f32 * row;
        let size = (height * height / total).max(24.0).min(height);
        let fraction = self.top / self.max_top(height, row).max(1.0);
        ((height - size) * fraction as f32, size)
    }

    fn hit(&self, x: f32, y: f32, fonts: &FontSystem, font: Font, row: f32, gutter: f32) -> usize {
        let line = self.line_at(y, row);
        let doc = &self.document;
        if line >= doc.text.len_lines() {
            return doc.text.end_pos();
        }
        let col = if x < gutter {
            0
        } else {
            DisplayLine::new(doc, line, self.first_col).index(
                fonts,
                font,
                x - gutter - PAD + self.left,
            )
        };
        doc.text.line_start(line) + col
    }

    fn paint(&self, p: &mut Painter<'_>, fonts: &FontSystem, font: Font, row: f32, gutter: f32) {
        let (w, h) = p.size();
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let theme = *p.theme();
        let doc = &self.document;
        let focused = p.response().focused();
        let colorize = self.syntax_colors && crate::syntax::applies(doc.path.as_deref());
        let (active_line, active_col) = doc.text.pos_to_line_col(doc.selection.head);
        let top = self.top.min(self.max_top(h, row));
        let first = (top / f64::from(row)).floor() as usize;
        let last =
            (((top + f64::from(h)) / f64::from(row)).ceil() as usize).min(doc.text.len_lines());
        let origin = gutter + PAD - self.left;
        let metrics = fonts.metrics(font);
        let offset = (row - metrics.ascent - metrics.descent) / 2.0;
        let active_bg = if theme.is_dark() {
            Color::hex(0x20232a)
        } else {
            Color::hex(0xf5f8fe)
        };
        p.rect(Rect::new(0.0, 0.0, w, h), theme.surface);
        p.opaque();

        for line in first..last {
            let y = (line as f64 * f64::from(row) - top) as f32;
            if line == active_line {
                p.rect(Rect::new(0.0, y, w, row), active_bg);
            }
            let display = DisplayLine::new(doc, line, self.first_col);
            let line_start = doc.text.line_start(line);
            let line_end = doc.text.line_end(line);
            let selection = doc.selection.range();
            let mut caret = None;
            if focused && line == active_line && display.contains(active_col) {
                caret = Some(origin + display.caret(fonts, font, active_col));
                if let Some(ime) = p.ime().filter(|ime| !ime.preedit().is_empty()) {
                    let composing = ime.preedit();
                    let cursor = ime
                        .preedit_cursor()
                        .map_or(composing.len(), |range| range.end);
                    let byte = display.byte(active_col);
                    let (start, end) = if selection.start >= line_start && selection.end <= line_end
                    {
                        (
                            display.byte(selection.start - line_start),
                            display.byte(selection.end - line_start),
                        )
                    } else {
                        (byte, byte)
                    };
                    let mut preview = display.text.clone();
                    preview.replace_range(start..end, composing);
                    let dir = Direction::of(&preview);
                    let x = origin + fonts.caret_x(font, &preview, dir, start + cursor);
                    p.text(font, (origin, y + offset), &preview, theme.foreground);
                    fonts.selection_spans(
                        font,
                        &preview,
                        dir,
                        start..start + composing.len(),
                        |a, b| {
                            p.line(
                                (origin + a, y + row - 2.0),
                                (origin + b, y + row - 2.0),
                                1.0,
                                theme.accent,
                            );
                        },
                    );
                    let x = x.clamp(gutter.min(w), (w - SCROLLBAR).max(gutter.min(w)));
                    p.rect(Rect::new(x, y + 3.0, 1.5, row - 6.0), theme.accent);
                    p.ime_caret(Rect::new(x, y, 2.0, row));
                    continue;
                }
            }
            if selection.start <= line_end && selection.end > line_start && !selection.is_empty() {
                let low = display.byte(selection.start.saturating_sub(line_start));
                let high = display.byte(selection.end - line_start);
                fonts.selection_spans(
                    font,
                    &display.text,
                    display.direction(),
                    low..high,
                    |a, b| {
                        p.rect(Rect::new(origin + a, y, b - a, row), theme.selection);
                    },
                );
                if selection.end > line_end
                    && line + 1 < doc.text.len_lines()
                    && display.contains(line_end - line_start)
                {
                    let x = origin + display.caret(fonts, font, line_end - line_start);
                    p.rect(
                        Rect::new(x, y, fonts.measure(font, " "), row),
                        theme.selection,
                    );
                }
            }
            if colorize && display.first == 0 && display.contains(line_end - line_start) {
                crate::syntax::paint(p, fonts, font, (origin, y + offset), &display.text);
            } else {
                p.text(font, (origin, y + offset), &display.text, theme.foreground);
            }
            if let Some(x) = caret.filter(|x| (gutter..w - SCROLLBAR).contains(x)) {
                p.rect(Rect::new(x, y + 3.0, 1.5, row - 6.0), theme.accent);
                p.ime_caret(Rect::new(x, y, 2.0, row));
            }
        }

        p.rect(Rect::new(0.0, 0.0, gutter, h), theme.surface);
        p.line((gutter, 0.0), (gutter, h), 1.0, theme.border);
        for line in first..last {
            let y = (line as f64 * f64::from(row) - top) as f32;
            if line == active_line {
                p.rect(Rect::new(0.0, y, gutter - 1.0, row), active_bg);
            }
            let number = (line + 1).to_string();
            let x = gutter - 13.0 - fonts.measure(font, &number);
            let color = if line == active_line {
                theme.foreground
            } else {
                theme.muted_foreground
            };
            p.text(font, (x, y + offset), number, color);
        }

        p.rect(Rect::new(w - SCROLLBAR, 0.0, SCROLLBAR, h), theme.surface);
        if self.max_top(h, row) > 0.0 {
            let (y, height) = self.thumb(h, row);
            p.rounded(Rect::new(w - 7.0, y, 5.0, height), 2.5, theme.border_strong);
        }
    }
}

fn options(doc: &Document, tab_indent: bool) -> EditOptions<'static> {
    EditOptions {
        tab_width: 4,
        indent_unit: if tab_indent { "\t" } else { "    " },
        line_ending: doc.ending.as_str(),
        indent_after: &[],
        tag_indent: false,
        line_comment: None,
        block_comment: None,
        single_quote_string: false,
    }
}

struct DisplayLine {
    first: usize,
    text: String,
    boundaries: Vec<usize>,
}

impl DisplayLine {
    fn new(document: &Document, line: usize, first_col: usize) -> Self {
        let rope = &document.text;
        let start = rope.line_start(line);
        let length = rope.line_len(line);
        let boundary = |col: usize| {
            if col == 0 || col >= length {
                length.min(col)
            } else {
                movement::snap_to_grapheme(rope, start + col) - start
            }
        };
        let first = boundary(first_col);
        let end = boundary(first_col + WINDOW_CHARS);
        let mut text = String::new();
        let mut boundaries = vec![0];
        let mut column = 0;
        for ch in rope.slice(start + first..start + end).chars() {
            if ch == '\t' {
                let spaces = 4 - column % 4;
                text.extend(std::iter::repeat_n(' ', spaces));
                column += spaces;
            } else {
                text.push(ch);
                column += winc_core::text::char_cells(ch, column, 4);
            }
            boundaries.push(text.len());
        }
        Self {
            first,
            text,
            boundaries,
        }
    }

    fn contains(&self, col: usize) -> bool {
        (self.first..self.first + self.boundaries.len()).contains(&col)
    }

    fn direction(&self) -> Direction {
        Direction::of(&self.text)
    }

    fn byte(&self, col: usize) -> usize {
        self.boundaries
            .get(col.saturating_sub(self.first))
            .copied()
            .unwrap_or(self.text.len())
    }

    fn caret(&self, fonts: &FontSystem, font: Font, col: usize) -> f32 {
        fonts.caret_x(font, &self.text, self.direction(), self.byte(col))
    }

    fn index(&self, fonts: &FontSystem, font: Font, x: f32) -> usize {
        let index = fonts.index_at(font, &self.text, self.direction(), x);
        self.first
            + match self.boundaries.binary_search(&index) {
                Ok(index) => index,
                Err(next) if next < self.boundaries.len() => {
                    let previous = next - 1;
                    if index - self.boundaries[previous] < self.boundaries[next] - index {
                        previous
                    } else {
                        next
                    }
                }
                Err(_) => self.boundaries.len() - 1,
            }
    }
}
