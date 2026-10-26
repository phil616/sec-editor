# 安全编辑器实现概要

## 数据流

打开路径：`CreateFileW` → 页保护的原始字节 `SecureAllocation` → 严格编码/换行分析 → 页保护的 UTF-16 解码区域 → `SecureGapBuffer`。原始和解码区域在返回前由 RAII 清零释放。

文档加载先完成长度校验和新安全缓冲区的分配、复制，再替换当前文档。校验或分配失败时保留当前正文、路径、编码、换行和 dirty 状态；提交替换时旧分配按安全释放流程清零。

Gap Buffer 移动允许源、目标区间重叠。搬移后只清零新空隙中腾出的范围，长度为 `min(移动距离, 空隙长度)`；向左移动清零新空隙头部，向右移动清零新空隙尾部。空隙长度为零时不清零正文。按原搬移距离清零旧源区间会破坏重叠目标中的有效正文。

保存路径：Gap Buffer → 页保护的连续 UTF-16 区域 → 页保护的编码输出区域 → `CreateFileW(CREATE_ALWAYS)` → 循环 `WriteFile` → `FlushFileBuffers`。编码成功后才截断目标文件，不使用临时替换策略。

复制路径：选区从 Gap Buffer 直接写入 Win32 `CF_UNICODETEXT` 所需的 `HGLOBAL`，内部 LF 转为 Windows CRLF，不建立普通堆正文字符串。`SetClipboardData` 成功后内存归 Windows 所有，超出现有安全内存模型；失败时尽力清零仍由应用持有的传输内存。

粘贴路径：Windows `CF_UNICODETEXT` → 有界 NUL 扫描与 UTF-16 校验 → CRLF/CR 规范化 → 临时 `SecureAllocation` → `SecureDocument::replace`。剪切仅在复制成功后删除选区。粘贴正文不进入普通堆，临时安全内存在返回时清零释放。

绘制路径：只把当前可见行的一部分复制到 64 KiB 安全 scratch，以 `GetTextExtentPoint32W` 测量 CJK、代理对和 Tab 的实际像素宽度，调用 `ExtTextOutW` 后立即清零已用范围。不建立完整文档字符串或离屏正文 bitmap。编辑区禁止背景擦除并按行覆盖，避免“先清空、后绘字”导致的频闪。

字体路径：正文使用“拉丁字体 + 中文字体”双字体绘制，按 Unicode 标量拆分绘制/测量片段（拉丁、CJK、全角与扩展 B 代理对使用中文字体，其余使用拉丁字体），行高取两者较大值。默认预设 Consolas + 等线，菜单可切换 Consolas + 黑体、等线、黑体；字体状态仅保存在当前实例，不写配置。

颜色渲染路径：默认关闭。开启时仅对 `.ini`/`.env` 文档逐行做无分配标记（注释、节名、键、操作符、字符串、数字），每种标记按浅色/深色主题映射前景色；选中文字保留标记前景色、仅换背景色。标记逻辑位于 `editor/ini_env_highlight` 纯函数模块，由单元测试覆盖，不缓存正文。

横向滚动使用像素坐标。布局只缓存每 8192 个 UTF-16 单元的文档偏移与累计像素宽度；命中测试在相邻检查点之间二分查找，不在普通内存中缓存正文。滚动范围、光标、选区和鼠标命中共享同一套测量结果。

查找路径：Ctrl+F / 编辑菜单 → 自绘查找栏 → 独立安全 Gap Buffer 关键词 → KMP 直接扫描正文 Gap Buffer → 匹配计数与正文选区。精确区分大小写，支持重叠匹配，单次扫描 O(正文 + 关键词)，辅助内存只含 O(关键词) 前缀长度。Enter / F3、Shift+Enter / Shift+F3 前后跳转并循环；Esc 清零关键词并关闭。查找栏复用正文的安全 scratch、双字体、标量导航和剪贴板流程；查找不改变文档 dirty 状态。

双击路径：窗口类 CS_DBLCLKS → WM_LBUTTONDBLCLK → 字符命中（不取最近插入点）→ Unicode 类别连续区间双向扩展 → 选区高亮。策略参考 Scintilla 的 word / whitespace / punctuation / line-end 分类；Unicode 17.0 的 L*、M*、N*、Pc 合并为词字符，横向空白与标点/符号各自成块，换行不选中。按标量移动，保留代理对；这是代码/配置编辑器的分类策略，不实现词典分词或完整 UAX #29。类别表可通过 `scripts/generate-word-ranges.py` 重建，程序运行不访问网络。

屏幕捕获保护路径：用户菜单开关 → 主顶层窗口 `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE/WDA_NONE)`。状态只保存在 `MainWindow` 当前实例中，每次启动默认关闭，不读取或写入任何配置；API 失败时保持原状态并报告不含正文的 Windows 错误码。

## 组件

- `security/SecureAllocation`：保护页、锁页、WER 注册、崩溃清零槽位和可靠释放；
- `document/SecureGapBuffer`：单一安全分配上的 UTF-16 Gap Buffer；
- `document/SecureDocument`：路径、编码、换行、dirty 状态和大小限制；
- `encoding`：严格 UTF-8、UTF-16 LE/BE、BOM、换行规范化和反向编码；
- `io`：Win32 直接文件读写与 COM 文件选择器；
- `editor`：行偏移索引、选择模型、Unicode 字形宽度命中、Tab 显示/插入策略、输入导航、系统色 GDI 自绘、双字体（拉丁/中文）绘制和 `.ini`/`.env` 语法着色；
- `app`：原生菜单、系统主题跟随、字体/颜色渲染开关、安全状态、关于窗口、Explorer 文件拖放、保存提示及锁屏/电源/会话策略。

## 固定限制

```text
输入文件       8 MiB
UTF-16 文档   16 MiB
单行           1 MiB UTF-16 code units
绘制 scratch  64 KiB
查找关键词    1024 UTF-16 code units（单行）
崩溃清零槽位  16
```

## 错误策略

核心接口使用 `bool`、`ErrorCode`、Windows 错误码和不含正文的偏移量。Release 使用 `-fno-exceptions -fno-rtti`。错误信息不包含正文、附近字节或当前行。安全 API 失败不降级到普通堆。
