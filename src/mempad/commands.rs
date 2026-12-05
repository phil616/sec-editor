use cpui::{Appearance, FontKind, Shortcut, Ui};

use crate::{Action, Mempad, PathMode, editor::EditCommand};

#[derive(Clone, Copy)]
enum Command {
    New,
    Open,
    Save,
    SaveAs,
    Reload,
    Close,
    Quit,
    Edit(EditCommand),
    Find,
    Next,
    Previous,
    GoTo,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Syntax,
    Font(FontKind),
    Wrap,
    TabIndent,
    Theme(Appearance),
    Fullscreen,
    OnTop,
    Mask,
    Help,
    #[cfg(windows)]
    Capture,
    #[cfg(windows)]
    Reveal,
    #[cfg(windows)]
    Install,
    #[cfg(windows)]
    Uninstall,
}

struct Item {
    label: &'static str,
    keys: &'static str,
    command: Command,
}

fn action(label: &'static str, keys: &'static str, command: Command) -> Item {
    Item {
        label,
        keys,
        command,
    }
}

fn file() -> [Item; if cfg!(windows) { 10 } else { 7 }] {
    use Command::*;
    [
        action("新建", "Mod-N", New),
        action("打开…", "Mod-O", Open),
        action("保存", "Mod-S", Save),
        action("另存为…", "Mod-Shift-S", SaveAs),
        action("从磁盘重新读取", "Mod-Shift-R", Reload),
        #[cfg(windows)]
        action("在资源管理器中显示", "Mod-Shift-E", Reveal),
        action("关闭文档", "Mod-W", Close),
        action("退出", "Mod-Q", Quit),
        #[cfg(windows)]
        action("安装 Windows 打开方式扩展", "", Install),
        #[cfg(windows)]
        action("卸载 Windows 打开方式扩展", "", Uninstall),
    ]
}

fn editing() -> [Item; 10] {
    use EditCommand::*;
    [
        action("撤销", "Mod-Z", Command::Edit(Undo)),
        action("重做", "Mod-Shift-Z", Command::Edit(Redo)),
        action("剪切", "Mod-X", Command::Edit(Cut)),
        action("复制", "Mod-C", Command::Edit(Copy)),
        action("粘贴", "Mod-V", Command::Edit(Paste)),
        action("全选", "Mod-A", Command::Edit(SelectAll)),
        action(
            "复制当前行 / 所选行",
            "Mod-D",
            Command::Edit(DuplicateLines),
        ),
        action(
            "删除当前行 / 所选行",
            "Mod-Shift-K",
            Command::Edit(DeleteLines),
        ),
        action("上移行", "Mod-Shift-Up", Command::Edit(MoveUp)),
        action("下移行", "Mod-Shift-Down", Command::Edit(MoveDown)),
    ]
}

fn navigation() -> [Item; 4] {
    use Command::*;
    [
        action("查找…", "Mod-F", Find),
        action("下一处", "F3", Next),
        action("上一处", "Shift-F3", Previous),
        action("跳转到行…", "Mod-G", GoTo),
    ]
}

fn view() -> [Item; 8] {
    use Command::*;
    [
        action("放大字号", "Mod-=", ZoomIn),
        action("缩小字号", "Mod--", ZoomOut),
        action("还原字号", "Mod-0", ZoomReset),
        action("跟随系统主题", "", Theme(Appearance::System)),
        action("浅色主题", "", Theme(Appearance::Light)),
        action("深色主题", "", Theme(Appearance::Dark)),
        action("全屏", "F11", Fullscreen),
        action("窗口置顶", "", OnTop),
    ]
}

fn format() -> [Item; if cfg!(windows) { 9 } else { 5 }] {
    use Command::*;
    [
        action("自动换行", "", Wrap),
        action("系统等宽字体", "", Font(FontKind::Mono)),
        action("系统界面字体", "", Font(FontKind::Ui)),
        #[cfg(windows)]
        action("Consolas + 等线", "", Font(FontKind::Custom(0))),
        #[cfg(windows)]
        action("Consolas + 黑体", "", Font(FontKind::Custom(1))),
        #[cfg(windows)]
        action("等线", "", Font(FontKind::Custom(2))),
        #[cfg(windows)]
        action("黑体", "", Font(FontKind::Custom(3))),
        action("语法着色（INI / ENV）", "", Syntax),
        action("缩进使用 Tab", "", TabIndent),
    ]
}

fn privacy() -> [Item; if cfg!(windows) { 2 } else { 1 }] {
    use Command::*;
    [
        action("遮挡正文", "Mod-Shift-L", Mask),
        #[cfg(windows)]
        action("屏幕捕获保护", "", Capture),
    ]
}

fn help() -> [Item; 1] {
    [action("关于 Mempad", "F1", Command::Help)]
}

impl Mempad {
    pub(crate) fn shortcuts(&mut self, ui: &mut Ui<'_>) -> bool {
        if ui.key_pressed(cpui::Key::Escape) {
            if self.masked {
                self.run_command(ui, Command::Mask);
                return true;
            }
            if self.find.take().is_some() {
                self.editor.focus = true;
                return true;
            }
        }

        let groups = [
            &file()[..],
            &editing(),
            &navigation(),
            &view(),
            &privacy(),
            &help(),
        ];
        for item in groups.into_iter().flatten() {
            if matches!(
                item.command,
                Command::Edit(
                    EditCommand::Copy
                        | EditCommand::Cut
                        | EditCommand::Paste
                        | EditCommand::SelectAll
                )
            ) {
                // Focused fields and the editor handle these keys directly.
                continue;
            }
            let pressed = Shortcut::parse(item.keys).is_some_and(|key| {
                if matches!(item.command, Command::Edit(_)) {
                    self.editor.has_focus && ui.input().shortcuts.contains(&key)
                } else {
                    ui.shortcut_pressed(key)
                }
            });
            if self.enabled(item.command) && pressed {
                self.run_command(ui, item.command);
                return true;
            }
        }
        false
    }

    pub(crate) fn menus(&mut self, ui: &mut Ui<'_>) -> bool {
        let mut acted = false;
        self.menu(ui, "文件", &file(), &mut acted);
        self.menu(ui, "编辑", &editing(), &mut acted);
        self.menu(ui, "查找", &navigation(), &mut acted);
        self.menu(ui, "视图", &view(), &mut acted);
        self.menu(ui, "格式", &format(), &mut acted);
        self.menu(ui, "帮助", &help(), &mut acted);
        acted
    }

    pub(crate) fn security_menu(&mut self, ui: &mut Ui<'_>) {
        #[cfg(windows)]
        let label = match self.desktop.capture {
            crate::windows::Capture::Off => "安全 · 截屏保护关",
            crate::windows::Capture::Monitor => "安全 · 截屏遮黑",
            crate::windows::Capture::Excluded => "安全 · 排除捕获",
        };
        #[cfg(not(windows))]
        let label = if self.masked {
            "安全 · 正文已遮挡"
        } else {
            "安全 · 正文可见"
        };
        let trigger = ui
            .button(label)
            .icon(cpui::IconName::Shield)
            .ghost()
            .small()
            .response();
        if let Some(Some(command)) = ui.dropdown_menu(&trigger).children(|ui| {
            ui.menu_label("编辑缓冲区使用普通内存");
            #[cfg(windows)]
            ui.menu_label(if self.desktop.session_registered {
                "锁屏清理已就绪"
            } else {
                "锁屏通知未注册"
            });
            #[cfg(not(windows))]
            ui.menu_label("此平台未提供截屏保护");
            ui.menu_separator();
            self.menu_items(ui, &privacy())
        }) {
            self.run_command(ui, command);
        }
    }

    fn menu(&mut self, ui: &mut Ui<'_>, label: &str, items: &[Item], acted: &mut bool) {
        let trigger = ui.button(label).ghost().small().response();
        if label == "文件" && ui.key_pressed(cpui::Key::F10) {
            ui.focus(&trigger);
        }
        if let Some(Some(command)) = ui
            .dropdown_menu(&trigger)
            .children(|ui| self.menu_items(ui, items))
        {
            self.run_command(ui, command);
            *acted = true;
        }
    }

    fn menu_items(&self, ui: &mut Ui<'_>, items: &[Item]) -> Option<Command> {
        let mut command = None;
        for item in items {
            let mut row = ui
                .menu_item(item.label)
                .disabled(!self.enabled(item.command));
            if let Some(shortcut) = Shortcut::parse(item.keys) {
                row = row.shortcut(shortcut);
            }
            if self.checked(item.command) {
                row = row.checked(true);
            }
            if row.clicked() {
                command = Some(item.command);
            }
        }
        command
    }

    fn enabled(&self, command: Command) -> bool {
        let doc = &self.editor.document;
        match command {
            Command::Edit(_) | Command::Find | Command::GoTo => !self.masked,
            Command::Next | Command::Previous => !self.masked && self.find.is_some(),
            Command::Reload => doc.path.is_some(),
            #[cfg(windows)]
            Command::Reveal => doc.path.is_some() && !self.masked,
            _ => true,
        }
    }

    fn checked(&self, command: Command) -> bool {
        match command {
            Command::Mask => self.masked,
            Command::Wrap => self.editor.wrap,
            Command::Syntax => self.editor.syntax_colors,
            Command::Font(font) => self.editor.font_kind.unwrap_or(FontKind::Mono) == font,
            Command::TabIndent => self.editor.tab_indent,
            Command::Fullscreen => self.fullscreen,
            Command::OnTop => self.on_top,
            Command::Theme(appearance) => self.appearance == appearance,
            #[cfg(windows)]
            Command::Capture => !matches!(self.desktop.capture, crate::windows::Capture::Off),
            _ => false,
        }
    }

    fn run_command(&mut self, ui: &mut Ui<'_>, command: Command) {
        match command {
            Command::New | Command::Close => self.request(ui, Action::New),
            Command::Open => self.request(ui, Action::Open),
            Command::Save => self.save(ui),
            Command::SaveAs => self.ask_path(ui, PathMode::SaveAs),
            Command::Reload => {
                if let Some(path) = self.editor.document.path.clone() {
                    self.request(ui, Action::Load(path));
                }
            }
            Command::Quit => self.request(ui, Action::Quit),
            Command::Edit(command) => self.editor.command(ui, command),
            Command::Find => self.show_find(),
            Command::Next => self.find_step(crate::find::Step::Next),
            Command::Previous => self.find_step(crate::find::Step::Previous),
            Command::GoTo => {
                self.jump = Some(String::new());
                ui.open_dialog(crate::JUMP_DIALOG);
            }
            Command::ZoomIn => self.editor.zoom(1.0),
            Command::ZoomOut => self.editor.zoom(-1.0),
            Command::ZoomReset => self.editor.reset_zoom(),
            Command::Syntax => self.editor.syntax_colors = !self.editor.syntax_colors,
            Command::Wrap => {
                self.editor.wrap = !self.editor.wrap;
                self.editor.reveal = true;
            }
            Command::Font(font) => {
                self.editor.font_kind = Some(font);
                self.editor.reveal = true;
            }
            Command::TabIndent => self.editor.tab_indent = !self.editor.tab_indent,
            Command::Theme(appearance) => {
                self.appearance = appearance;
                ui.set_appearance(appearance);
            }
            Command::Fullscreen => {
                self.fullscreen = !self.fullscreen;
                ui.set_fullscreen(self.fullscreen);
            }
            Command::OnTop => {
                self.on_top = !self.on_top;
                ui.set_always_on_top(self.on_top);
            }
            Command::Mask => {
                self.masked = !self.masked;
                self.find = None;
                self.editor.focus = !self.masked;
            }
            Command::Help => ui.open_dialog(crate::ABOUT_DIALOG),
            #[cfg(windows)]
            Command::Capture => {
                self.error = self
                    .desktop
                    .toggle_capture()
                    .err()
                    .map(|e| format!("无法更改屏幕捕获保护 · {e}"));
            }
            #[cfg(windows)]
            Command::Reveal => {
                if let Some(path) = &self.editor.document.path {
                    self.error = crate::windows::reveal(path)
                        .err()
                        .map(|e| format!("无法在资源管理器中显示 · {e}"));
                }
            }
            #[cfg(windows)]
            Command::Install | Command::Uninstall => {
                let (result, completed) = if matches!(command, Command::Install) {
                    (
                        crate::windows::install(),
                        "已安装当前用户的 Mempad 打开方式扩展。",
                    )
                } else {
                    (
                        crate::windows::uninstall(),
                        "已卸载当前用户的 Mempad 打开方式扩展。",
                    )
                };
                match result {
                    Ok(()) => {
                        self.error = None;
                        self.notice = Some(completed);
                    }
                    Err(e) => self.error = Some(format!("无法更新打开方式扩展 · {e}")),
                }
            }
        }
        ui.request_repaint();
    }
}
