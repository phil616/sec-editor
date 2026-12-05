# Mempad

Mempad 是基于 Winc 文本内核与 CPUI 的单文档纯文本编辑器。界面沿用 Winc 的晴空与墨蓝配色，包含单个文档标签、行号、当前行高亮、查找栏和状态栏。正文使用 CPUI 的等宽字体栈、系统字体回退及输入法接口，绘制限于视口中的行。

## 构建和运行

本目录用 Cargo 构建新版。首次构建时在 Bash（Windows 可用 Git Bash）中运行依赖准备脚本。它将固定版本的 Winc、CPUI 和 Mempad 的 CPUI 补丁安装到本地 `.deps/`。发布构建使用 Rust 1.94.0。

```sh
./scripts/prepare-deps.sh
cargo run --locked
cargo run --locked -- path/to/file.txt
cargo build --locked --release
cargo test --locked
```

发布产物位于 `target/release/mempad`（Windows 为 `mempad.exe`）。可从菜单、拖放或命令行打开文件。Windows 上的“打开”和“另存为”使用系统文件对话框。支持 UTF-8（有或无 BOM）和带 BOM 的 UTF-16 LE/BE。保存沿用原编码，保留已有换行，新增行使用检测到的主要换行格式。

Mempad 支持超过 10 MiB 的文本。打开文件时分块解码到内存，超长行分段测量，滚动时只绘制视口内的片段。文件大小受可用内存约束，编辑期间不创建临时文件。

## 编辑和窗口操作

| 操作 | 快捷键 |
| --- | --- |
| 新建 / 打开 / 关闭文档 / 退出 | Ctrl+N / Ctrl+O / Ctrl+W / Ctrl+Q |
| 保存 / 另存为 / 从磁盘重读 | Ctrl+S / Ctrl+Shift+S / Ctrl+Shift+R |
| 在资源管理器中显示（Windows） | Ctrl+Shift+E |
| 查找 / 下一处 / 上一处 | Ctrl+F / F3 / Shift+F3 |
| 跳到指定行或行列 | Ctrl+G，输入 `行` 或 `行:列` |
| 撤销 / 重做 | Ctrl+Z / Ctrl+Shift+Z 或 Ctrl+Y |
| 复制行 / 删除行 | Ctrl+D / Ctrl+Shift+K |
| 上移行 / 下移行 | Ctrl+Shift+↑ / Ctrl+Shift+↓ |
| 缩进 / 减少缩进 | Tab / Shift+Tab |
| 缩放字号 / 恢复默认 | Ctrl+=、Ctrl+- / Ctrl+0 |
| 全屏 / 遮挡正文 | F11 / Ctrl+Shift+L |
| 聚焦菜单栏 / 关于 | F10 / F1 |

macOS 使用 Command 代替表中的 Ctrl。查找框支持 Enter 和 Shift+Enter 切换结果，Esc 关闭查找。正文默认按可用宽度自动换行，续行沿用原行号，文件中的换行符保持原样。内容超出高度时，可拖动右侧窄滚动条。关闭「格式 → 自动换行」后，超宽文本可用底部滚动条或 Shift+滚轮横向浏览。双击按词选择，三击按行选择，按住拖动可扩展选区。编辑菜单和正文右键菜单提供剪贴板命令；格式菜单提供字体、Tab 缩进和 INI/ENV 着色；视图菜单提供主题、全屏和置顶。切换文档或退出时，可选择保存、放弃或取消。

## Windows 桌面集成

- **文件 → 在资源管理器中显示** 打开所在文件夹并选中当前文件。
- **文件 → 安装或卸载 Windows 打开方式扩展** 管理当前用户的打开方式与右键菜单。安装使用当前可执行文件的路径，可在移动程序后重新安装。注册项限定为 Mempad，自带的文件类型默认应用保持原样。
- **底部状态栏「安全」→ 屏幕捕获保护** 启用运行时保护。状态栏显示 Windows 接受的保护模式。较旧的 Windows 可能以遮黑方式处理兼容的捕获请求。设置仅作用于 Mempad 主窗口，操作系统、显卡驱动和其他捕获途径仍有各自的行为。
- Windows 会话锁定、挂起或结束会请求清除文档、查找和撤销历史。再次查看时需恢复显示。临时遮挡也可手动切换，手动遮挡会保留文档。
- Windows 文件对话框抑制将所选文件加入“最近文档”。系统文件对话框、资源管理器与剪贴板仍可能保留各自的使用记录。

## 内存和保存

状态栏常驻显示保存策略。点击盾牌可查看内存保护范围和当前平台支持的安全操作。正文、输入法、剪贴板与系统记录的检查结果见 [敏感数据落盘审计](docs/persistence-audit.md)。

打开、编辑、查找、撤销及切换主题都在进程内完成。正文只在用户主动保存时写入指定目标，无自动保存、恢复文件或持久化编辑历史。Windows 另存为使用系统的覆盖确认，其他平台的路径对话框只创建新文件。覆盖时直接写目标，因此写入中断可能使目标内容不完整。显式安装或卸载扩展会更新当前用户的注册表。

新版使用普通进程内存。锁屏清理和截图保护属于运行时应用行为，系统交换区、转储和内存残留仍受操作系统与分配器管理。需要原有的 Windows 锁页、WER 排除和清零机制时，使用 CMake 版及其 [安全说明](SECURITY.md)。

新版 Cargo 目标以 GPL-3.0-or-later 发布，使用 [Winc](https://github.com/DEEIX-AI/Winc/blob/5fd20a1d259be4a5ec79c241a7625160ae41bd11/LICENSE) 和 [CPUI](https://github.com/DEEIX-AI/cpui/blob/bcdaa13aae5301eb2964042f968a9532187f87b8/LICENSE) 依赖。下方保留以 CMake 构建的旧版说明。

# 旧版安全编辑器

安全编辑器是一个面向 Windows 10 1703 及更高版本、Windows 11 的小型原生纯文本编辑器。它用于查看和编辑私钥、Token 与配置密钥等敏感文本；界面完全使用 Win32/GDI 自绘，不使用 EDIT、RichEdit、Scintilla 或第三方文本控件。

## 功能

- 打开、编辑、保存、另存为、关闭文档和退出；
- 支持 `mempad.exe [filename]` 命令行启动，并支持从 Windows Explorer 把文件拖入窗口；
- 可从“文件”菜单按当前用户安装或卸载“使用 mempad 打开”右键菜单；支持 `.txt`、`.text`、`.md`、`.csv`、`.pem`、`.env`、`.ini`、`.yaml`、`.yml`、`.key`、`.json`、`.crt`、`.cer`、`.sig`、`.csr`、`.req`、`.conf`、`.inf`；
- 未保存修改的“保存 / 放弃 / 取消”提示；
- 严格识别 ASCII、UTF-8（有/无 BOM）、UTF-16 LE/BE（有 BOM）；
- 检测 CRLF、LF、CR 和混合换行，内部规范化为 LF，保存时恢复选定格式；
- Unicode 标量安全的左右移动、Backspace 和 Delete；绘制、命中、光标和横向滚动统一使用实际像素宽度，适配超长单行、CJK、代理对与 Tab；
- 鼠标/键盘选择、Ctrl+A 全选、Ctrl+C 复制选中、Ctrl+X 剪切选中、Ctrl+V 粘贴、Tab、翻页、水平/垂直滚动；Tab 可选择写入真实 `\t`（按四个字符宽度显示）或四个空格；
- Ctrl+F 打开自绘查找栏，支持区分大小写的实时字面量查找、匹配计数、Enter / F3 下一个、Shift+Enter / Shift+F3 上一个、首尾循环和 Esc 关闭；可从当前单行选区填入关键词，查找栏内支持选择、复制、剪切和粘贴，Tab 返回正文；
- 双击选择词块，并可继续拖动按词扩展选区。例如 `/etc/ssh/sshd_config` 中双击 `ssh` 只选择 `ssh`，双击 `sshd_config` 选择完整标识符；
- 原生 Windows 菜单栏与系统色外观，可选择浅色、深色或跟随系统；
- “格式”菜单提供字体切换（默认 Consolas + 等线，中文按等线/黑体渲染）与颜色渲染开关；
- 颜色渲染默认关闭；开启后对 `.ini` / `.env` 文件进行简单语法分析并着色（注释、节名、键、操作符、字符串、数字），其他文件保持纯文本；
- “安全状态”菜单可按需启用 Windows 屏幕捕获保护；该选项默认关闭、仅在本次运行中生效且不写入配置；
- 菜单栏实时显示当前文档安全状态，状态栏显示行列、编码、换行、修改状态和安全内存状态；
- “关于”对话框显示版本、作者、版权和许可证信息；
- 会话锁定、系统挂起、注销或关机时清空文档且不自动保存。

## 查找与双击选词

查找按原文精确匹配（区分大小写，不使用正则表达式），当前结果以正文选区高亮并自动滚动到可见位置。支持重叠匹配；没有结果时显示“未找到匹配项”。关键词限单行、1024 个 UTF-16 单元，关闭查找栏会清除关键词，不保留查找历史。

选词参考 [Scintilla 的字符分类策略](https://scintilla.org/ScintillaDoc.html#SCI_SETWORDCHARS)：连续 Unicode 字母、组合标记、数字和连接标点（含 `_`）组成词块；空白、标点/符号分别成块，换行永远作为边界。`/`、`\`、`.` 和 `-` 都会分隔标识符。使用 Unicode 17.0 静态类别表，按 Unicode 标量扩展，不拆开 UTF-16 代理对；连续中文按同类字符成块，不做词典分词，也不宣称实现完整 UAX #29 自然语言分词。双击命中实际字符，普通单击仍定位到最近光标位置。Unicode 类别数据使用 [Unicode License V3](UNICODE-LICENSE.txt)。

## 命令行启动

构建产物为 `mempad.exe`，只接受以下形式（方括号表示文件名可省略）：

```text
mempad.exe [filename]
```

不带文件名时打开空白文档；提供一个文件名时直接打开该文件。项目不负责把程序加入 `PATH` 或安装到系统目录，额外参数会被拒绝。

## Windows 右键菜单

在“文件”菜单中点击“安装打开方式拓展”，即可为当前 Windows 用户注册 mempad；不需要管理员权限，也不会改变任何后缀的默认打开程序。Windows 11 的现代菜单可通过“打开方式 → mempad”打开文件；点击“显示更多选项”后，也可直接选择“使用 mempad 打开”。Windows 10 的旧式右键菜单会直接显示“使用 mempad 打开”。

安装和卸载均为幂等操作，可以重复执行。安装操作会将已有的 mempad 菜单项更新为当前正在运行的 `mempad.exe` 路径，因此移动程序后只需再次点击安装。卸载只移除 mempad 自己的菜单项，不删除或修改其他程序的关联。`.crt` / `.cer` 等文件如果实际包含不受支持的二进制编码，编辑器会沿用普通文件打开流程并显示错误提示。

实现遵循 Microsoft 的 [Application Registration](https://learn.microsoft.com/en-us/windows/win32/shell/app-registration)、[Open With Registration](https://learn.microsoft.com/en-us/windows/win32/shell/how-to-include-an-application-on-the-open-with-dialog-box)、[File Types](https://learn.microsoft.com/en-us/windows/win32/shell/fa-file-types) 和 [Verb Selection Model](https://learn.microsoft.com/en-us/windows/win32/shell/how-to-employ-the-verb-selection-model) 文档：应用、ProgID、支持类型和 OpenWithProgids 均写入当前用户范围；静态 verb 使用单选模型，并在变更后通知 Windows Shell 刷新关联缓存。

## 测试

Linux 核心测试：运行 `scripts/test-linux.sh`，或使用 CMake 构建 `mempad_tests` 并运行 CTest。

数据完整性回归覆盖零宽度/小空隙的双向移动、远距离插入/删除/替换、扩容、6000 次固定种子编辑与字符串模型逐步比对、加载/编辑失败时保留旧内容，以及编辑后的 UTF-8/UTF-16 和换行格式往返。缺陷原因与审查记录见 [数据丢失问题审查](docs/data-loss-review.md)。

Windows 原生交互测试：CMake 配置时添加 `-DMEMPAD_BUILD_EDITOR_TESTS=ON`，构建后运行 `mempad_editor_tests.exe`。测试窗口保持隐藏，不发送全局键盘输入或操作系统剪贴板；覆盖查找导航、正文/查询焦点、Unicode 输入、双击字符边缘、按词拖选、查找栏绘制和文档清空。

原生测试还覆盖含 CJK、代理对、Tab 的 HTML/JSON 多行文档和超过 8192 UTF-16 单元布局检查点的长行，逐步核对编辑、滚动和绘制后的完整正文。

## Credits

GreenShadeCapital Sec Team
