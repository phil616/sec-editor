use cpui::{Color, CursorIcon, Font, FontKind, Key, KeyCode, Painter, Rect, Shortcut, Sizing, Ui};
use cpui_render::{Direction, FontSystem};
use winc_core::{
    EditKind, Lines, Selection,
    edit::{self, EditOptions},
    movement,
};

use crate::document::Document;

mod layout;
use layout::{Layout, Track};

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
    layout: Layout,
    left: f64,
    pub wrap: bool,
    font_size: f32,
    goal: Option<f64>,
    // A soft break has two caret locations at the same document position.
    upstream: Option<usize>,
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
    Vertical(f32),
    Horizontal(f32),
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
            wrap: true,
            font_size: DEFAULT_FONT_SIZE,
            focus: true,
            ..Self::default()
        }
    }

    pub fn replace(&mut self, document: Document) {
        *self = Self {
            wrap: self.wrap,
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
        self.upstream = None;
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
        self.upstream = None;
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
        self.upstream = None;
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

        let width = Self::text_width(rect.w, gutter);
        let height = (rect.h - SCROLLBAR).max(0.0);
        let vertical = Track::new(height, self.layout.rows() as f64 * f64::from(row));
        let horizontal = Track::new(width, self.layout.width);
        let max_top = vertical.max;
        let mut redraw = false;
        let input = ui.input();
        if response.hovered() && (input.scroll != 0.0 || input.scroll_x != 0.0) {
            let (dx, dy) = if input.shift {
                (input.scroll + input.scroll_x, 0.0)
            } else {
                (input.scroll_x, input.scroll)
            };
            self.top = (self.top + f64::from(dy)).clamp(0.0, max_top);
            self.left = (self.left + f64::from(dx)).clamp(0.0, horizontal.max);
            redraw = true;
        }

        if let Some((x, y)) = input.pointer.map(|(x, y)| (x - rect.x, y - rect.y)) {
            if response.hovered() && x < rect.w - SCROLLBAR && x >= gutter && y < height {
                ui.set_cursor(CursorIcon::Text);
            }
            let input = ui.input();
            if response.hovered() && input.pressed {
                if y >= height {
                    if x >= gutter + PAD && x < rect.w - SCROLLBAR && horizontal.max > 0.0 {
                        self.drag = Some(Drag::Horizontal(
                            horizontal.grip(x - gutter - PAD, self.left),
                        ));
                    }
                } else if x >= rect.w - SCROLLBAR {
                    if max_top > 0.0 {
                        self.drag = Some(Drag::Vertical(vertical.grip(y, self.top)));
                    }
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
                        if input.down && !(0.0..height).contains(&y) {
                            self.top = (self.top + f64::from(if y < 0.0 { -row } else { row }))
                                .clamp(0.0, max_top);
                            if self.top > 0.0 && self.top < max_top {
                                ui.request_repaint();
                            }
                            redraw = true;
                        }
                    }
                    Some(Drag::Vertical(offset)) => {
                        self.top = vertical.offset(y - offset);
                        redraw = true;
                    }
                    Some(Drag::Horizontal(offset)) => {
                        self.left = horizontal.offset(x - gutter - PAD - offset);
                        redraw = true;
                    }
                    None => {}
                }
            }
        }
        if !ui.input().down {
            self.drag = None;
        }

        if response.focused() {
            let page = (height / row).floor().max(1.0) as isize;
            self.keyboard(ui, &response, &fonts, font, page, width);
        }
        if std::mem::take(&mut self.reveal) {
            let (line, col) = self
                .document
                .text
                .pos_to_line_col(self.document.selection.head);
            self.layout
                .update(&self.document, &fonts, font, width, self.wrap);
            let (visual, segment) = self.layout.locate(
                line,
                col,
                self.upstream == Some(self.document.selection.head),
            );
            let x = segment.caret(&self.document, line, col, &fonts, font);
            let y = visual as f64 * f64::from(row);
            self.top = self
                .top
                .clamp(y - f64::from((height - row).max(0.0)), y)
                .min((self.layout.rows() as f64 * f64::from(row) - f64::from(height)).max(0.0));
            self.left = self
                .left
                .clamp(x - f64::from(width), x)
                .max(0.0)
                .min((self.layout.width - f64::from(width)).max(0.0));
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
        width: f32,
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
                self.upstream = None;
                self.reveal = true;
                continue;
            }

            let mut upstream = None;
            let next = match key {
                Key::Left if !extend && !selection.is_empty() => selection.from(),
                Key::Right if !extend && !selection.is_empty() => selection.to(),
                Key::Left => movement::prev_grapheme(text, head),
                Key::Right => movement::next_grapheme(text, head),
                Key::WordLeft => movement::prev_word(text, head),
                Key::WordRight => movement::next_word(text, head),
                Key::Home if command && !cfg!(target_os = "macos") => 0,
                Key::End if command && !cfg!(target_os = "macos") => text.end_pos(),
                Key::Home | Key::End if self.wrap => {
                    self.layout.update(doc, fonts, font, width, self.wrap);
                    let (_, segment) = self.layout.locate(line, col, self.upstream == Some(head));
                    if key == Key::End {
                        let pos = text.line_start(line) + segment.end;
                        upstream = (segment.end < text.line_len(line)).then_some(pos);
                        pos
                    } else if segment.first == 0 {
                        movement::smart_home(text, head).min(text.line_start(line) + segment.end)
                    } else {
                        text.line_start(line) + segment.first
                    }
                }
                Key::Home => movement::smart_home(text, head),
                Key::End => text.line_end(line),
                Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                    let delta = match key {
                        Key::Up => -1,
                        Key::Down => 1,
                        Key::PageUp => -page,
                        _ => page,
                    };
                    self.layout.update(doc, fonts, font, width, self.wrap);
                    let (visual, segment) =
                        self.layout.locate(line, col, self.upstream == Some(head));
                    let x = segment.caret(doc, line, col, fonts, font);
                    let x = *self.goal.get_or_insert(x);
                    match visual.checked_add_signed(delta) {
                        None => 0,
                        Some(target) if target >= self.layout.rows() => text.end_pos(),
                        Some(target) => {
                            let (pos, affinity) = self.layout.hit(doc, target, x, fonts, font);
                            upstream = affinity;
                            pos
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
            self.upstream = upstream;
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

    fn text_width(w: f32, gutter: f32) -> f32 {
        (w - gutter - PAD * 2.0 - SCROLLBAR).max(1.0)
    }

    fn line_at(&self, y: f32, row: f32) -> usize {
        ((self.top + f64::from(y)) / f64::from(row))
            .floor()
            .max(0.0) as usize
    }

    fn hit(
        &mut self,
        x: f32,
        y: f32,
        fonts: &FontSystem,
        font: Font,
        row: f32,
        gutter: f32,
    ) -> usize {
        let visual = self.line_at(y, row);
        if visual >= self.layout.rows() {
            self.upstream = None;
            return self.document.text.end_pos();
        }
        let x = if x < gutter {
            0.0
        } else {
            self.left + f64::from(x - gutter - PAD)
        };
        let (pos, affinity) = self.layout.hit(&self.document, visual, x, fonts, font);
        self.upstream = affinity;
        pos
    }

    fn paint(
        &mut self,
        p: &mut Painter<'_>,
        fonts: &FontSystem,
        font: Font,
        row: f32,
        gutter: f32,
    ) {
        let (w, h) = p.size();
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let theme = *p.theme();
        let doc = &self.document;
        let focused = p.response().focused();
        let colorize = self.syntax_colors && crate::syntax::applies(doc.path.as_deref());
        let (active_line, active_col) = doc.text.pos_to_line_col(doc.selection.head);
        let width = Self::text_width(w, gutter);
        let height = (h - SCROLLBAR).max(0.0);
        // Anchor width-only reflow to the text the reader scrolled to.
        let anchor = self
            .layout
            .wrap_width()
            .filter(|&old| self.wrap && old != width)
            .and_then(|_| {
                let visual = self.line_at(0.0, row);
                if visual >= self.layout.rows() {
                    return None;
                }
                let (line, segments) = self.layout.row(visual);
                (line < doc.text.len_lines()).then_some((
                    line,
                    segments[0].first,
                    self.top % f64::from(row),
                ))
            });
        self.layout.update(doc, fonts, font, width, self.wrap);
        if let Some((line, col, offset)) = anchor {
            let (visual, _) = self.layout.locate(line, col, false);
            self.top = visual as f64 * f64::from(row) + offset;
        }
        let vertical = Track::new(height, self.layout.rows() as f64 * f64::from(row));
        let horizontal = Track::new(width, self.layout.width);
        self.top = self.top.min(vertical.max);
        self.left = self.left.min(horizontal.max);
        let (caret_row, caret_segment) = self.layout.locate(
            active_line,
            active_col,
            self.upstream == Some(doc.selection.head),
        );
        let first = self.line_at(0.0, row);
        let last = (((self.top + f64::from(height)) / f64::from(row)).ceil() as usize)
            .min(self.layout.rows());
        let metrics = fonts.metrics(font);
        let offset = (row - metrics.ascent - metrics.descent) / 2.0;
        let active_bg = if theme.is_dark() {
            Color::hex(0x20232a)
        } else {
            Color::hex(0xf5f8fe)
        };
        p.rect(Rect::new(0.0, 0.0, w, h), theme.surface);
        p.opaque();

        for visual in first..last {
            let (line, segments) = self.layout.row(visual);
            let y = (visual as f64 * f64::from(row) - self.top) as f32;
            if line == active_line {
                p.rect(Rect::new(0.0, y, w, row), active_bg);
            }
            let skip = segments.partition_point(|s| s.x + s.width < self.left);
            for segment in segments[skip..]
                .iter()
                .take_while(|s| s.x <= self.left + f64::from(width + PAD))
            {
                let origin = gutter + PAD + (segment.x - self.left) as f32;
                let display = segment.display(doc, line);
                let line_start = doc.text.line_start(line);
                let line_end = doc.text.line_end(line);
                let selection = doc.selection.range();
                let mut caret = None;
                if focused && visual == caret_row && segment.first == caret_segment.first {
                    caret = Some(origin + display.caret(fonts, font, active_col));
                    if let Some(ime) = p.ime().filter(|ime| !ime.preedit().is_empty()) {
                        let composing = ime.preedit();
                        let cursor = ime
                            .preedit_cursor()
                            .map_or(composing.len(), |range| range.end);
                        let byte = display.byte(active_col);
                        let (start, end) =
                            if selection.start >= line_start && selection.end <= line_end {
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
                if selection.start <= line_end
                    && selection.end > line_start
                    && !selection.is_empty()
                {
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
                if colorize && line_end - line_start <= WINDOW_CHARS {
                    let full;
                    let source = if segment.first == 0 && segment.end == line_end - line_start {
                        &display
                    } else {
                        full = DisplayLine::new(doc, line, 0, line_end - line_start, 0);
                        &full
                    };
                    crate::syntax::paint(
                        p,
                        fonts,
                        font,
                        (origin, y + offset),
                        &source.text,
                        source.byte(segment.first)..source.byte(segment.end),
                    );
                } else {
                    p.text(font, (origin, y + offset), &display.text, theme.foreground);
                }
                if let Some(x) = caret.filter(|x| (gutter..w - SCROLLBAR).contains(x)) {
                    p.rect(Rect::new(x, y + 3.0, 1.5, row - 6.0), theme.accent);
                    p.ime_caret(Rect::new(x, y, 2.0, row));
                }
            }
        }

        p.rect(Rect::new(0.0, 0.0, gutter, h), theme.surface);
        p.line((gutter, 0.0), (gutter, h), 1.0, theme.border);
        for visual in first..last {
            let (line, segments) = self.layout.row(visual);
            let y = (visual as f64 * f64::from(row) - self.top) as f32;
            if line == active_line {
                p.rect(Rect::new(0.0, y, gutter - 1.0, row), active_bg);
            }
            if segments[0].first != 0 {
                continue;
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
        p.rect(Rect::new(0.0, height, w, SCROLLBAR), theme.surface);
        let (y, length) = vertical.thumb(self.top);
        if vertical.max > 0.0 {
            p.rounded(
                Rect::new(w - 8.0, y, 6.0, length),
                3.0,
                theme.muted_foreground,
            );
        }
        if horizontal.max > 0.0 {
            let (x, length) = horizontal.thumb(self.left);
            p.rounded(
                Rect::new(gutter + PAD + x, height + 2.0, length, 6.0),
                3.0,
                theme.muted_foreground,
            );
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
    end_cell: usize,
}

impl DisplayLine {
    fn new(document: &Document, line: usize, first: usize, end: usize, mut column: usize) -> Self {
        let rope = &document.text;
        let start = rope.line_start(line);
        let mut text = String::new();
        let mut boundaries = vec![0];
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
            end_cell: column,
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

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Context, Offscreen};

    #[test]
    fn wrapped_rows_and_scrollbar_drags_in_rendered_editor() {
        let mut document = Document::default();
        let input = "中文🙂 A\tlong ".repeat(1000);
        document.text = ropey::Rope::from_str(&input);
        let mut app = crate::Mempad::new(document, None);
        let mut ctx = Context::new(crate::themes().0);
        let mut frame = Offscreen::new(800.0, 540.0, 1.0).unwrap();
        ctx.frame(&mut frame, &mut app);
        ctx.frame(&mut frame, &mut app);
        let rows = app.editor.layout.rows();
        assert!(rows > 20);
        ctx.input.push_key(Key::Down);
        ctx.frame(&mut frame, &mut app);
        assert!(app.editor.document.selection.head > 0);
        assert_eq!(app.editor.document.text.len_lines(), 1);

        // Locate the actual painted thumb, then drag it through normal input routing.
        let pixel = |target: &Offscreen, x, y| target.snapshot().pixels[y * 800 + x] & 0xffffffu32;
        let x = 795usize;
        let y = (0..510usize)
            .find(|&y| (0..12).all(|dy| pixel(&frame, x, y + dy) == 0x6c707e))
            .unwrap();
        ctx.input.push_key(Key::End);
        ctx.frame(&mut frame, &mut app);
        let selection = app.editor.document.selection;
        assert_eq!(app.editor.upstream, Some(selection.head));
        let second = app.editor.layout.row(1).1;
        assert_eq!(selection.head, second[0].end);
        ctx.input.pointer = Some((x as f32, y as f32 + 5.0));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut frame, &mut app);
        ctx.input.pointer = Some((x as f32, 260.0));
        ctx.frame(&mut frame, &mut app);
        assert!(app.editor.top > 100.0);
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(&mut frame, &mut app);

        let font = Font::mono(DEFAULT_FONT_SIZE);
        let fonts = FontSystem::new(&cpui::FontSet::default()).unwrap();
        let metrics = fonts.metrics(font);
        let row = ((metrics.ascent + metrics.descent).max(DEFAULT_FONT_SIZE) + 6.0).ceil();
        let old_top = app.editor.layout.row(app.editor.line_at(0.0, row)).1[0].first;
        let mut wider = Offscreen::new(1000.0, 540.0, 1.0).unwrap();
        ctx.frame(&mut wider, &mut app);
        ctx.frame(&mut wider, &mut app);
        assert!(app.editor.layout.rows() < rows);
        let new_top = &app.editor.layout.row(app.editor.line_at(0.0, row)).1[0];
        assert!((new_top.first..new_top.end).contains(&old_top));

        app.editor.wrap = false;
        ctx.frame(&mut frame, &mut app);
        ctx.frame(&mut frame, &mut app);
        assert_eq!(app.editor.layout.rows(), 1);
        assert_eq!(app.editor.top, 0.0);
        let (x, y) = (300..540usize)
            .find_map(|y| {
                (0..180usize)
                    .find(|&x| (0..15).all(|dx| pixel(&frame, x + dx, y) == 0x6c707e))
                    .map(|x| (x, y))
            })
            .unwrap();
        ctx.input.pointer = Some((x as f32 + 5.0, y as f32));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut frame, &mut app);
        ctx.input.pointer = Some((799.0, y as f32));
        ctx.frame(&mut frame, &mut app);
        assert!(app.editor.left > app.editor.layout.width - 800.0);
        assert_eq!(app.editor.document.selection, selection);
        assert_eq!(app.editor.document.text.to_string(), input);
    }
}
