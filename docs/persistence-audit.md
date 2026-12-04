# Mempad 敏感数据落盘审计

2026-12-04。范围为本工作区的 Cargo 版 Mempad、实际调用的 Winc 文本内核、CPUI 桌面窗口与渲染路径。检查的数据包括正文、选区、查找词、输入法组合文本、文件名和窗口像素。旧版 CMake 编辑器的锁页与错误报告策略单独见 [旧版安全说明](../SECURITY.md)。

**首轮结论**　在所查桌面代码中，正文文件写入集中在显式保存流程，未发现编辑、查找、撤销或退出时另建正文缓存、恢复文件或最近文档清单。打开磁盘文件后，原文件当然仍然存在。交换、转储、剪贴板历史和条件性诊断日志仍构成敏感数据离开进程的路径。

| 数据和触发条件 | 检查结果 |
| --- | --- |
| 正文及撤销历史 | 打开使用只读句柄。Winc 的编辑事务、Rope 和查找状态在进程堆上。保存和另存为经 `Mempad::save_to` 进入 `Document::save`，直接写目标、截断旧尾部并同步。关闭提示中选择“保存”也走此入口。写入中断后，目标可能同时包含新前缀和旧尾部。见 [文档读写](../src/mempad/document.rs) 和 [命令入口](../src/mempad/main.rs)。 |
| 系统交换、休眠及崩溃转储 | 新版的文档、历史记录及渲染缓冲使用普通内存，没有沿用 CMake 版的锁页、WER 排除及释放前清零。系统有机会把正文和已删除文字写入交换区、休眠文件或转储。遮挡、截屏保护和清空会话均不能撤回已有系统副本。 |
| 剪贴板 | 复制和剪切会把选区交给系统。Windows 路径提交 `CF_UNICODETEXT`，没有向系统声明排除历史与云同步。当系统历史、同步或第三方剪贴板管理器启用时，选区可能被持久化。见 [Windows 剪贴板实现](https://github.com/DEEIX-AI/cpui/blob/bcdaa13aae5301eb2964042f968a9532187f87b8/crates/cpui/src/platform/windows.rs)。 |
| 输入法和调试日志 | 修复前，共用 CPUI 的 iOS/Android 输入桥在开启 `CPUI_TRACE` 时将含正文的提交、预编辑事件完整写入 stderr。若启动器持久化 stderr，就会保存明文。该输入桥只在移动端编译。[Mempad 的 CPUI 补丁](../patches/cpui-mempad.patch)改为固定事件名，并从桌面剪贴板诊断删除字符数。见 [平台输入桥](https://github.com/DEEIX-AI/cpui/blob/bcdaa13aae5301eb2964042f968a9532187f87b8/crates/cpui/src/platform.rs) 和 [窗口诊断](https://github.com/DEEIX-AI/cpui/blob/bcdaa13aae5301eb2964042f968a9532187f87b8/crates/cpui/src/app/view.rs)。 |
| Linux Wayland 协议调试 | 锁定版本的 `wayland-backend 0.3.17` 在 `WAYLAND_DEBUG=1` 或 `client` 时可向 stderr 输出协议参数。Winit 的 Wayland 输入法路径接收带文本的预编辑和提交事件。两者组合且 stderr 被持久化时，日志可能含输入内容。这是依赖源码发现，本轮未在 Wayland 输入法上复现。CPUI 的日志修改不控制此开关。 |
| Windows 文件路径和扩展 | 原生文件对话框设置 `OFN_DONTADDTORECENT`。主动定位文件会将其路径交给 Explorer。系统对话框、Explorer 及命令行启动记录仍可能留下路径。显式安装扩展会向 HKCU 写入程序路径、启动命令和支持的后缀，所查注册代码没有把当前文档路径或正文作为注册值。见 [文件对话框](https://github.com/DEEIX-AI/cpui/blob/bcdaa13aae5301eb2964042f968a9532187f87b8/crates/cpui/src/platform/windows/file_dialog.rs) 和 [Shell 集成](../src/mempad/windows.rs)。 |

## Linux 窗口验证

在 Xvfb 的独立 X11 显示中启动空白 Mempad，开启 `CPUI_TRACE=1`，使用两个不同的合成标记输入正文和查找词。随后关闭查找、撤销、重做、遮挡和恢复正文、检查安全菜单，最后另存为并退出。测试目标、诊断输出、截图与跟踪数据均放在本机 tmpfs。

用 `strace -f -yy` 跟踪应用及其线程的路径访问、写入、截断、同步与内存映射，在发出保存快捷键前取一次跟踪快照，再与退出时的结果核对。

- 保存前观察到两个 `/dev/shm/softbuffer-x11-*` 共享绘图缓冲区，以及测试主动重定向的 stderr。共享缓冲区可含可见文字的像素。stderr 中未检出两个合成标记。
- 显式保存后新增的可写文件为选定目标，读回内容与正文完全一致。该流程未观察到应用打开其他可写正文文件。
- 此次跟踪覆盖应用进程和线程。Windows 原生运行、Wayland、内核交换、崩溃转储、外部输入法、文件管理器及剪贴板服务的磁盘行为未做动态取证。
