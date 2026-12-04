#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod commands;
mod document;
mod editor;
mod find;
mod syntax;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;

#[cfg(windows)]
use cpui::FileDialog;
use cpui::{App, Appearance, Color, Key, Options, Sizing, Theme, Ui, Window};
use document::Document;
use editor::Editor;
use find::{Find, Step};
use winc_core::Lines;

const PATH_DIALOG: &str = "path";
const DISCARD_DIALOG: &str = "discard";
const JUMP_DIALOG: &str = "jump";
const ABOUT_DIALOG: &str = "about";
#[cfg(windows)]
const NATIVE_DIALOG: &str = "native-file";

enum Action {
    New,
    Open,
    Load(PathBuf),
    Quit,
}

#[derive(Clone, Copy)]
enum PathMode {
    Open,
    SaveAs,
}

struct Mempad {
    editor: Editor,
    find: Option<Find>,
    find_focus: bool,
    pending: Option<Action>,
    close_requested: bool,
    path_mode: Option<PathMode>,
    path: String,
    error: Option<String>,
    notice: Option<&'static str>,
    jump: Option<String>,
    masked: bool,
    fullscreen: bool,
    on_top: bool,
    appearance: Appearance,
    #[cfg(windows)]
    desktop: windows::Desktop,
    #[cfg(windows)]
    close_session_dialogs: bool,
}

impl Mempad {
    fn new(document: Document, error: Option<String>) -> Self {
        Self {
            editor: Editor::new(document),
            find: None,
            find_focus: false,
            pending: None,
            close_requested: false,
            path_mode: None,
            path: String::new(),
            error,
            notice: None,
            jump: None,
            masked: false,
            fullscreen: false,
            on_top: false,
            appearance: Appearance::System,
            #[cfg(windows)]
            desktop: windows::Desktop::default(),
            #[cfg(windows)]
            close_session_dialogs: false,
        }
    }

    fn request(&mut self, ui: &mut Ui<'_>, action: Action) {
        if self.editor.document.history.is_dirty() && !matches!(action, Action::Open) {
            self.pending = Some(action);
            ui.open_dialog(DISCARD_DIALOG);
        } else {
            self.perform(ui, action);
        }
    }

    fn perform(&mut self, ui: &mut Ui<'_>, action: Action) {
        match action {
            Action::New => self.replace(Document::default()),
            Action::Open => self.ask_path(ui, PathMode::Open),
            Action::Load(path) => match Document::open(&path) {
                Ok(document) => self.replace(document),
                Err(error) => self.error = Some(format!("打开失败 · {error}")),
            },
            Action::Quit => ui.quit(),
        }
    }

    fn replace(&mut self, document: Document) {
        self.editor.replace(document);
        self.find = None;
        self.error = None;
    }

    fn ask_path(&mut self, ui: &mut Ui<'_>, mode: PathMode) {
        self.path.clear();
        self.path_mode = Some(mode);
        self.error = None;
        #[cfg(windows)]
        {
            let mut dialog = match mode {
                PathMode::Open => FileDialog::open_file().title("打开文件"),
                PathMode::SaveAs => FileDialog::save_file()
                    .title("保存文件")
                    .file_name(self.editor.document.name()),
            }
            .without_recent()
            .report_cancellation();
            if let Some(parent) = self
                .editor
                .document
                .path
                .as_deref()
                .and_then(std::path::Path::parent)
                && !parent.as_os_str().is_empty()
            {
                dialog = dialog.directory(parent);
            }
            ui.show_file_dialog(NATIVE_DIALOG, dialog);
        }
        #[cfg(not(windows))]
        ui.open_dialog(PATH_DIALOG);
    }

    fn save(&mut self, ui: &mut Ui<'_>) {
        if let Some(path) = self.editor.document.path.clone() {
            if self.editor.document.history.is_dirty() {
                self.save_to(path, false);
            }
            self.editor.focus = true;
        } else {
            self.ask_path(ui, PathMode::SaveAs);
        }
    }

    fn save_to(&mut self, path: PathBuf, create_new: bool) -> bool {
        match self.editor.document.save(path, create_new) {
            Ok(()) => {
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(format!("保存失败 · {error}"));
                false
            }
        }
    }

    fn show_find(&mut self) {
        if self.find.is_none() {
            let doc = &self.editor.document;
            let range = doc.selection.range();
            let mut find = Find::default();
            if !range.is_empty() && range.len() <= 1024 {
                let selected = doc.text.slice(range).to_string();
                if !selected.contains(['\n', '\r']) {
                    find.query = selected;
                }
            }
            self.find = Some(find);
            self.find_step(Step::FromCaret);
        }
        self.find_focus = true;
    }

    fn find_step(&mut self, step: Step) {
        if let Some(find) = &mut self.find {
            let doc = &mut self.editor.document;
            if let Some(selection) = find.select(&doc.text, doc.selection, step) {
                doc.selection = selection;
                self.editor.reveal = true;
            }
        }
    }

    fn search_bar(&mut self, ui: &mut Ui<'_>) {
        let Some(find) = &mut self.find else { return };
        let mut close = false;
        let mut step = None;
        ui.row()
            .w_fill()
            .items_center()
            .px(12)
            .py(6)
            .gap(8)
            .children(|ui| {
                let response = ui
                    .text_input(&mut find.query)
                    .placeholder("查找（区分大小写）")
                    .max_length(1024)
                    .w_fill()
                    .response();
                if std::mem::take(&mut self.find_focus) {
                    ui.focus(&response);
                    ui.request_repaint();
                }
                if response.changed() {
                    step = Some(Step::FromCaret);
                } else if response.submitted() || ui.key_pressed_on(&response, Key::Enter) {
                    step = Some(if ui.input().shift {
                        Step::Previous
                    } else {
                        Step::Next
                    });
                }
                if !find.query.is_empty() && find.total == 0 {
                    ui.text("未找到").text_sm().muted();
                } else if find.total > 0 && find.current == 0 {
                    ui.text(format_args!("{} 处", find.total)).text_sm().muted();
                } else if find.total > 0 {
                    ui.text(format_args!("{} / {}", find.current, find.total))
                        .text_sm()
                        .muted();
                }
                if ui.button("上一个").small().clicked() {
                    step = Some(Step::Previous);
                    self.find_focus = true;
                }
                if ui.button("下一个").small().clicked() {
                    step = Some(Step::Next);
                    self.find_focus = true;
                }
                close = ui.button("关闭").small().clicked();
            });
        if close {
            self.find = None;
            self.editor.focus = true;
        } else if let Some(step) = step {
            self.find_step(step);
            ui.request_repaint();
        }
    }

    fn toolbar(&mut self, ui: &mut Ui<'_>) -> bool {
        let acted = ui
            .row()
            .w_fill()
            .items_center()
            .px(10)
            .py(5)
            .gap(2)
            .children(|ui| {
                let acted = self.menus(ui);
                ui.spacer();
                let title = if self.masked {
                    "正文已遮挡".to_owned()
                } else {
                    self.editor.document.name()
                };
                // Leave the menus available on narrow windows, even with a long CJK filename.
                let available = (ui.window_size().0 - 320.0).clamp(60.0, 240.0);
                ui.row()
                    .w(available)
                    .justify_end()
                    .items_center()
                    .gap(5)
                    .children(|ui| {
                        if self.editor.document.history.is_dirty() {
                            let accent = ui.theme().accent;
                            ui.text("●")
                                .text_size(10)
                                .text_color(accent)
                                .tooltip("有未保存修改");
                        }
                        ui.text(title).text_sm().font_medium().truncate();
                    });
                acted
            });
        ui.separator();
        acted
    }

    fn status(&mut self, ui: &mut Ui<'_>) {
        ui.separator();
        ui.row()
            .w_fill()
            .items_center()
            .gap(10)
            .px(10)
            .py(3)
            .children(|ui| {
                self.security_menu(ui);
                ui.text("仅手动保存")
                    .text_sm()
                    .muted()
                    .tooltip("编辑、查找和撤销在进程内存中进行");
                let doc = &self.editor.document;
                let (line, col) = doc.text.pos_to_line_col(doc.selection.head);
                ui.spacer();
                if self.masked {
                    return;
                }
                ui.text(format_args!("第 {} 行，第 {} 列", line + 1, col + 1))
                    .text_sm()
                    .muted();
                ui.text(doc.encoding_label()).text_sm().muted();
                ui.text(doc.ending.label()).text_sm().muted();
                ui.text(if self.editor.tab_indent {
                    "Tab 4"
                } else {
                    "空格 4"
                })
                .text_sm()
                .muted();
            });
    }

    #[cfg(not(windows))]
    fn path_dialog(&mut self, ui: &mut Ui<'_>) {
        if let Some(mode) = self.path_mode {
            let danger = ui.theme().danger;
            let mut submit = false;
            let title = match mode {
                PathMode::Open => "打开文件",
                PathMode::SaveAs => "另存为新文件",
            };
            ui.dialog(PATH_DIALOG).title(title).children(|ui| {
                let hint = match mode {
                    PathMode::Open => "输入文件路径，也可以把文件拖入编辑器。",
                    PathMode::SaveAs => "输入新文件的路径，保存时写入该文件。",
                };
                ui.text(hint).text_sm().muted();
                let path = ui
                    .text_input(&mut self.path)
                    .placeholder("文件路径")
                    .w_fill()
                    .autofocus()
                    .response();
                submit = path.submitted();
                if let Some(error) = &self.error {
                    ui.text(error).text_sm().text_color(danger);
                }
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.spacer();
                    if ui.button("取消").clicked() {
                        ui.close_dialog(PATH_DIALOG);
                    }
                    submit |= ui
                        .button(match mode {
                            PathMode::Open => "打开",
                            PathMode::SaveAs => "保存",
                        })
                        .clicked();
                });
            });
            if submit && !self.path.is_empty() {
                let path = PathBuf::from(&self.path);
                match mode {
                    PathMode::Open if self.editor.document.history.is_dirty() => {
                        self.finish_path(ui);
                        self.request(ui, Action::Load(path));
                    }
                    PathMode::Open => match Document::open(&path) {
                        Ok(document) => {
                            self.finish_path(ui);
                            self.replace(document);
                        }
                        Err(error) => self.error = Some(format!("打开失败 · {error}")),
                    },
                    PathMode::SaveAs => {
                        if self.save_to(path, true) {
                            self.finish_path(ui);
                            self.continue_after_save(ui);
                        }
                    }
                }
                ui.request_repaint();
            }
            if self.path_mode.is_some() && !ui.is_dialog_open(PATH_DIALOG) {
                self.finish_path(ui);
                self.error = None;
                self.pending = None;
            }
        }
    }

    #[cfg(windows)]
    fn path_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(paths) = ui.file_dialog_result(NATIVE_DIALOG) else {
            return;
        };
        let path = paths.first().cloned();
        let mode = self.path_mode;
        self.finish_path(ui);
        match (mode, path) {
            (Some(PathMode::Open), Some(path)) => self.request(ui, Action::Load(path)),
            (Some(PathMode::SaveAs), Some(path)) => {
                // The native picker confirms replacement of existing targets.
                let create_new = match path.try_exists() {
                    Ok(exists) => !exists,
                    Err(error) => {
                        self.error = Some(format!("无法检查保存目标 · {error}"));
                        self.pending = None;
                        return;
                    }
                };
                if self.save_to(path, create_new) {
                    self.continue_after_save(ui);
                } else {
                    self.pending = None;
                }
            }
            _ => self.pending = None,
        }
    }

    fn continue_after_save(&mut self, ui: &mut Ui<'_>) {
        if let Some(action) = self.pending.take() {
            self.perform(ui, action);
        }
    }

    fn dialogs(&mut self, ui: &mut Ui<'_>) {
        #[cfg(not(windows))]
        self.path_dialog(ui);
        if self.pending.is_some() && self.path_mode.is_none() {
            let choice = ui
                .dialog(DISCARD_DIALOG)
                .title("保存对当前文档的修改？")
                .children(|ui| {
                    ui.text("修改仍在内存中。");
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.spacer();
                        let cancel = ui.button("取消").clicked();
                        let discard = ui.button("不保存").clicked();
                        let save = ui.button("保存").primary().clicked();
                        (cancel, discard, save)
                    })
                });
            if let Some((cancel, discard, save)) = choice {
                if cancel {
                    ui.close_dialog(DISCARD_DIALOG);
                    self.pending = None;
                    self.editor.focus = true;
                } else if discard {
                    ui.close_dialog(DISCARD_DIALOG);
                    self.continue_after_save(ui);
                    self.editor.focus = true;
                } else if save {
                    ui.close_dialog(DISCARD_DIALOG);
                    if let Some(path) = self.editor.document.path.clone() {
                        if self.save_to(path, false) {
                            self.continue_after_save(ui);
                        } else {
                            self.pending = None;
                        }
                        self.editor.focus = true;
                    } else {
                        self.ask_path(ui, PathMode::SaveAs);
                    }
                }
            } else if !ui.is_dialog_open(DISCARD_DIALOG) {
                self.pending = None;
                self.editor.focus = true;
            }
        }

        if let Some(value) = &mut self.jump {
            let parsed = parse_position(value);
            let result = ui.dialog(JUMP_DIALOG).title("跳转到行").children(|ui| {
                let input = ui
                    .text_input(value)
                    .placeholder("行号，或 行:列")
                    .max_length(40)
                    .w_fill()
                    .autofocus()
                    .response();
                ui.row().w_fill().gap(8).children(|ui| {
                    ui.spacer();
                    let cancel = ui.button("取消").clicked();
                    let jump = ui
                        .button("跳转")
                        .primary()
                        .disabled(parsed.is_none())
                        .clicked();
                    (cancel, input.submitted() || jump)
                })
            });
            if let Some((cancel, submit)) = result {
                if submit && let Some((line, col)) = parse_position(value) {
                    self.editor.jump_to(line, col);
                    ui.close_dialog(JUMP_DIALOG);
                }
                if cancel {
                    ui.close_dialog(JUMP_DIALOG);
                }
            }
            if !ui.is_dialog_open(JUMP_DIALOG) {
                self.jump = None;
                self.editor.focus = true;
            }
        }

        if ui.is_dialog_open(ABOUT_DIALOG)
            && ui
                .alert_dialog(ABOUT_DIALOG, concat!("Mempad ", env!("CARGO_PKG_VERSION")))
                .description("基于 Winc 文本内核与 CPUI 的单文档内存编辑器。")
                .confirm("关闭")
                .confirmed()
        {
            self.editor.focus = true;
        }
    }

    fn modal(&self, ui: &Ui<'_>) -> bool {
        self.path_mode.is_some()
            || self.pending.is_some()
            || self.jump.is_some()
            || ui.is_dialog_open(ABOUT_DIALOG)
    }

    fn finish_path(&mut self, ui: &mut Ui<'_>) {
        ui.close_dialog(PATH_DIALOG);
        self.path_mode = None;
        self.path.clear();
        self.editor.focus = true;
    }
}

impl App for Mempad {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        #[cfg(windows)]
        {
            if std::mem::take(&mut self.close_session_dialogs) {
                ui.close_dialog(DISCARD_DIALOG);
                ui.close_dialog(JUMP_DIALOG);
                ui.close_dialog(ABOUT_DIALOG);
            }
            if ui.file_dialog_result(NATIVE_DIALOG).is_some() && self.path_mode.is_some() {
                self.path_dialog(ui);
            }
        }
        if std::mem::take(&mut self.close_requested) {
            self.request(ui, Action::Quit);
        }
        let version = self.editor.document.history.version();
        let blocked = self.modal(ui);
        let shortcut = if blocked { false } else { self.shortcuts(ui) };
        if !self.modal(ui)
            && let Some(path) = ui.dropped_files().first().cloned()
        {
            self.request(ui, Action::Load(path));
        }
        let menu_action = self.toolbar(ui);
        if !self.modal(ui) && !self.masked {
            self.search_bar(ui);
        }

        if self.path_mode.is_none()
            && let Some(error) = &self.error
        {
            let danger = ui.theme().danger;
            let dismiss = ui
                .row()
                .w_fill()
                .items_center()
                .gap(8)
                .px(12)
                .py(5)
                .children(|ui| {
                    ui.text(error).text_color(danger).text_sm();
                    ui.spacer();
                    ui.button("关闭").small().clicked()
                });
            if dismiss {
                self.error = None;
            }
        }
        if self.masked {
            ui.column()
                .w_fill()
                .h(Sizing::FILL)
                .center()
                .gap(10)
                .children(|ui| {
                    ui.text("正文已遮挡").font_medium();
                    if ui.button("恢复显示").clicked() {
                        self.masked = false;
                        self.editor.focus = true;
                        ui.request_repaint();
                    }
                });
        } else {
            self.editor
                .ui(ui, !self.modal(ui) && !shortcut && !menu_action);
        }
        if version != self.editor.document.history.version() {
            if let Some(find) = &mut self.find {
                let doc = &self.editor.document;
                if find.select(&doc.text, doc.selection, Step::FromCaret) != Some(doc.selection) {
                    find.current = 0;
                }
            }
            ui.request_repaint();
        }
        if let Some(notice) = self.notice {
            ui.row()
                .w_fill()
                .items_center()
                .px(12)
                .gap(8)
                .children(|ui| {
                    ui.text(notice).text_sm();
                    ui.spacer();
                    if ui.button("关闭").small().clicked() {
                        self.notice = None;
                    }
                });
        }
        self.status(ui);
        self.dialogs(ui);
    }

    #[cfg(windows)]
    fn window_created(
        &mut self,
        window: &std::sync::Arc<winit::window::Window>,
        waker: cpui::Waker,
    ) {
        if let Err(error) = self.desktop.attach(window, waker) {
            self.error = Some(format!("无法监视 Windows 会话变化 · {error}"));
        }
    }

    #[cfg(windows)]
    fn wake(&mut self) {
        if self.desktop.take_clear() {
            self.replace(Document::default());
            self.path_mode = None;
            self.pending = None;
            self.jump = None;
            self.path.clear();
            self.masked = true;
            self.close_session_dialogs = true;
            self.notice = Some("Windows 会话状态变化，已清除内存会话。");
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        self.close_requested = self.editor.document.history.is_dirty();
        !self.close_requested
    }
}

fn parse_position(value: &str) -> Option<(usize, usize)> {
    let (line, col) = value.split_once(':').unwrap_or((value, "1"));
    Some((
        line.trim().parse::<usize>().ok()?.checked_sub(1)?,
        col.trim().parse::<usize>().ok()?.checked_sub(1)?,
    ))
}

fn themes() -> (Theme, Theme) {
    // Winc's 晴空 and 墨蓝 palettes.
    let mut light = Theme::light().with_accent(Color::hex(0x3574f0)).compact();
    light.background = Color::hex(0xebecf0);
    light.surface = Color::hex(0xffffff);
    light.foreground = Color::hex(0x1e1f22);
    light.muted_foreground = Color::hex(0x6c707e);
    light.selection = Color::hex(0xa6d2ff);

    let mut dark = Theme::dark().with_accent(Color::hex(0x548af7)).compact();
    dark.background = Color::hex(0x101114);
    dark.surface = Color::hex(0x181a1e);
    dark.foreground = Color::hex(0xdfe1e5);
    dark.muted_foreground = Color::hex(0x8c9098);
    dark.selection = Color::hex(0x214283);
    (light, dark)
}

fn editor_fonts() -> cpui::FontSet {
    let mut fonts = cpui::FontSet::default();
    fonts.cjk_language = Some("zh-cn".into());
    #[cfg(windows)]
    for (names, mono) in [
        (&["Consolas", "DengXian"][..], true),
        (&["Consolas", "SimHei"][..], true),
        (&["DengXian"][..], false),
        (&["SimHei"][..], false),
    ] {
        let specs = names
            .iter()
            .map(|name| cpui::FontSpec::Name((*name).into()))
            .collect();
        let stack = if mono {
            cpui::FontStack::monospaced(specs)
        } else {
            cpui::FontStack::proportional(specs)
        };
        fonts.add(stack);
    }
    fonts
}

fn main() -> Result<(), cpui::Error> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next();
    let (document, error) = if args.next().is_some() {
        (Document::default(), Some("用法 · mempad [filename]".into()))
    } else if let Some(path) = path {
        match Document::open(&PathBuf::from(path)) {
            Ok(document) => (document, None),
            Err(error) => (Document::default(), Some(format!("打开失败 · {error}"))),
        }
    } else {
        (Document::default(), None)
    };
    let (light, dark) = themes();
    cpui::run(
        Options::new("Mempad")
            .icon(
                cpui::Bitmap::from_rgba(
                    64,
                    64,
                    &include_bytes!("../../resources/mempad-window-64.rgba")[..],
                )
                .expect("64x64 RGBA window icon"),
            )
            .size(1000, 680)
            .min_size(570, 340)
            .themes(light, dark)
            .fonts(editor_fonts()),
        Mempad::new(document, error),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Context, Offscreen, Shortcut};
    use std::{fs, path::Path};

    #[test]
    fn retained_text_stays_in_memory_until_explicit_save() {
        let folder = std::env::temp_dir().join(format!("mempad-test-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let source = folder.join("input.txt");
        let target = folder.join("output.txt");
        let input = [0xff, 0xfe, b'a', 0, b'\r', 0, b'\n', 0];
        fs::write(&source, input).unwrap();

        let mut app = Mempad::new(Document::open(&source).unwrap(), None);
        let mut ctx = Context::new(themes().0);
        let mut frame = Offscreen::new(800.0, 540.0, 1.0).unwrap();
        ctx.frame(&mut frame, &mut app);
        ctx.input.preedit.push_str("zhong");
        ctx.input.preedit_cursor = Some((5, 5));
        ctx.frame(&mut frame, &mut app);
        assert_eq!(app.editor.document.text.to_string(), "a\r\n");
        ctx.input.preedit.clear();
        ctx.input.preedit_cursor = None;
        ctx.input.text.push_str("中🙂");
        ctx.frame(&mut frame, &mut app);
        ctx.input.push_key(Key::Tab);
        ctx.frame(&mut frame, &mut app);
        ctx.input.text.push('!');
        ctx.frame(&mut frame, &mut app);
        assert_eq!(app.editor.document.text.to_string(), "中🙂    !a\r\n");
        assert_eq!(fs::read(&source).unwrap(), input);
        assert!(!target.exists());
        assert!(app.editor.document.history.is_dirty());

        ctx.input.shortcuts.push(Shortcut::command('z'));
        ctx.frame(&mut frame, &mut app);
        assert_eq!(app.editor.document.text.to_string(), "中🙂    a\r\n");

        app.editor.document.save(target.clone(), true).unwrap();
        let reopened = Document::open(&target).unwrap();
        assert_eq!(reopened.text, app.editor.document.text);
        assert_eq!(reopened.encoding_label(), "UTF-16 LE");
        assert!(!app.editor.document.history.is_dirty());
        assert!(app.editor.document.save(source.clone(), true).is_err());
        assert_eq!(fs::read(&source).unwrap(), input);
        assert!(app.close_requested(Window::named("main")));

        fs::remove_file(&source).unwrap();
        fs::remove_file(&target).unwrap();
        fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn large_documents_open_edit_and_save_without_truncation() {
        const SIZE: usize = 12 * 1024 * 1024;
        let folder = std::env::temp_dir().join(format!("mempad-large-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let source = folder.join("input.txt");
        let target = folder.join("output.txt");
        for multiline in [true, false] {
            let mut expected = vec![b'a'; SIZE];
            if multiline {
                for end in expected.chunks_exact_mut(64) {
                    end[63] = b'\n';
                }
            }
            expected.extend_from_slice("末尾🙂".as_bytes());
            fs::write(&source, &expected).unwrap();
            let mut app = Mempad::new(Document::open(&source).unwrap(), None);
            let mut ctx = Context::new(themes().0);
            let mut frame = Offscreen::new(800.0, 540.0, 1.0).unwrap();
            ctx.frame(&mut frame, &mut app);
            if cfg!(target_os = "macos") {
                let last_line = app.editor.document.text.len_lines() - 1;
                app.editor.jump_to(last_line, usize::MAX);
            } else {
                ctx.input.shortcuts.push(Shortcut::command(Key::End));
                ctx.input.push_key(Key::End);
            }
            ctx.frame(&mut frame, &mut app);
            ctx.frame(&mut frame, &mut app);
            ctx.input.text.push('!');
            ctx.frame(&mut frame, &mut app);
            assert_eq!(fs::read(&source).unwrap(), expected);
            expected.push(b'!');
            app.editor.document.save(target.clone(), true).unwrap();
            assert_eq!(fs::read(&target).unwrap(), expected);
            fs::remove_file(&target).unwrap();
        }
        fs::remove_file(&source).unwrap();
        fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn find_wraps_and_counts_overlaps() {
        let doc = ropey::Rope::from_str("中中中\n其他");
        let mut find = Find {
            query: "中中".into(),
            ..Find::default()
        };
        let first = find
            .select(&doc, Default::default(), Step::FromCaret)
            .unwrap();
        assert_eq!(first.range(), 0..2);
        assert_eq!(find.total, 2);
        let second = find.select(&doc, first, Step::Next).unwrap();
        assert_eq!(second.range(), 1..3);
        assert_eq!(find.select(&doc, second, Step::Next), Some(first));
        assert_eq!(find.select(&doc, first, Step::Previous), Some(second));
    }

    #[test]
    fn editor_commands_move_lines_and_mask_ignores_typing() {
        let mut document = Document::default();
        document.text = ropey::Rope::from_str("first\nsecond\nthird");
        let mut app = Mempad::new(document, None);
        let mut ctx = Context::new(themes().0);
        let mut frame = Offscreen::new(800.0, 540.0, 1.0).unwrap();
        ctx.frame(&mut frame, &mut app);

        ctx.input
            .shortcuts
            .push(Shortcut::command(Key::Down).shift());
        ctx.input.push_key(Key::Down);
        ctx.frame(&mut frame, &mut app);
        assert_eq!(app.editor.document.text.to_string(), "second\nfirst\nthird");
        assert_eq!(app.editor.document.selection.head, 7);

        ctx.input.shortcuts.push(Shortcut::command('d'));
        ctx.frame(&mut frame, &mut app);
        assert_eq!(
            app.editor.document.text.to_string(),
            "second\nfirst\nfirst\nthird"
        );

        ctx.input.shortcuts.push(Shortcut::command('l').shift());
        ctx.frame(&mut frame, &mut app);
        assert!(app.masked);
        ctx.input.text.push_str("ignored");
        ctx.frame(&mut frame, &mut app);
        assert_eq!(
            app.editor.document.text.to_string(),
            "second\nfirst\nfirst\nthird"
        );

        ctx.input.push_key(Key::Escape);
        ctx.frame(&mut frame, &mut app);
        assert!(!app.masked);
    }

    #[test]
    fn jump_accepts_positive_line_and_optional_column() {
        assert_eq!(parse_position("12"), Some((11, 0)));
        assert_eq!(parse_position(" 12 : 3 "), Some((11, 2)));
        assert_eq!(parse_position("0:1"), None);
        assert_eq!(parse_position("12:0"), None);
        assert_eq!(parse_position("12:3:2"), None);
    }

    #[test]
    fn directory_cannot_be_opened_as_text() {
        assert!(Document::open(Path::new(".")).is_err());
    }
}
