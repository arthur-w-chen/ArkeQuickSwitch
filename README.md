# ArkeQuickSwitch

在 Windows 标准“打开/保存”对话框中按 `Ctrl+G`，直接跳到 [Arke](https://github.com/Koimsurai/Arke) 当前打开的文件夹；同时提供文件夹面板和“终端在此处”。

独立工具，不依赖 Listary；通过 Arke integration API v1 读取状态，不注入 Arke 或文件对话框进程。

- 语言：Rust（windows-rs 0.62 + serde_json）
- 形态：单 exe，无安装、无服务、无驱动、无需管理员权限
- 版本：`0.3.0`（构建号 `20261226.1`）
- 许可：MIT

## 截图

![Arke QuickSwitch 面板（深色主题）](screenshots/panel-dark.png)

文件夹面板（深色主题）：列出 Arke 各窗口 / 标签 / 窗格的文件夹，`*` 为当前活动窗格；底部为 `跳转`、`终端在此处`、`字体`、`刷新`、`关闭` 按钮。默认 `Theme=auto` 跟随系统主题，浅色主题下为白色面板与蓝底白字选中项。

## 下载

最新版：**ArkeQuickSwitch v0.3.0（Build 20261226.1）**

- [下载 ArkeQuickSwitch-v0.3.0.exe](https://github.com/arthur-w-chen/ArkeQuickSwitch/releases/download/v0.3.0/ArkeQuickSwitch-v0.3.0.exe)
- 单文件，免安装；Windows 10/11 x64；422,400 B。
- SHA256：`49b5b562d283042d73fd4ba8ff24da4c3d7500389bbbbe793c11a00425fa758e`
- 未签名；SmartScreen 可能提示，源码可自行审计/重建。
- `settings.ini` 可选：需要改配置时，把 `settings.example.ini` 复制为 `settings.ini` 放在 exe 同目录。

## 功能

| 功能 | 操作 |
|---|---|
| 跳到 Arke 当前文件夹 | 在标准打开/保存对话框前台按 `Ctrl+G`（活动标签 → 活动窗格；只有 `kind=folder` 才跳） |
| 文件夹面板 | 标准对话框出现时自动显示在对话框下方/上方/右下；列出所有 Arke 窗口、标签、窗格的文件夹；单击/双击跳转；`Ctrl+Shift+G` 显示/隐藏 |
| 终端在此处 | 面板选中文件夹后点“终端在此处”；或 `Ctrl+Alt+T` 在 Arke 当前文件夹打开；可用 `TerminalCommand` 自定义终端命令 |
| 界面字体可选 | 面板按钮“字体”或托盘菜单“界面字体...”，打开系统字体对话框；选择后立即应用并持久化 |
| 深色 / 浅色主题 | 面板、列表、按钮、标题栏、托盘菜单跟随系统应用主题自动切换（默认 `Theme=auto`，也可在 `settings.ini` 指定 `light`/`dark`）；系统切换主题时立即刷新 |
| 版本号 | 面板标题、托盘菜单“关于 / 版本”、`--about`、`--version`、启动日志均显示版本/构建号 |
| 托盘 | 方形状态图标：绿色 = 能识别 Arke 状态，红色 = 无法识别（约 3 秒检测一次）；悬停提示 `ArkeQuickSwitch-快速跳转到Arke打开的文件夹` 及 `Arke 状态: 已识别/无法识别`；右键菜单含显示面板、自动显示、终端、字体、关于、退出 |
| 退出 | 托盘菜单“退出”，或 `Ctrl+Alt+Q`（对话框/面板前台时） |

面板按钮：`跳转`、`终端在此处`、`字体`、`刷新`、`关闭`。列表中的 `*` 表示 Arke 当前活动窗格。

> 热键只在标准文件对话框或面板前台时注册，离开即注销，避免全局吞掉 `Ctrl+G` 等组合键。没有对话框且面板隐藏时，请从托盘菜单打开面板。

## 运行要求

- Windows 10/11 x64
- Arke 0.8+ 正在运行（通过官方 `WM_COPYDATA` / `arke.exe --api -` 读取 `state`）
- 目标对话框是**标准 Windows 打开/保存对话框**（顶层类 `#32770`，含 `DUIViewWndClassName` 或 `SHELLDLL_DefView`）
- 非管理员权限即可；若 Arke 以管理员运行，读取可能受 UIPI 限制
- Windows Terminal 可选（没有时回退 PowerShell/cmd）
- 系统注册了 vcruntime140.dll，或在 ArkeQuickSwitch 文件夹里拷贝一份 vcruntime140.dll。

## 构建

需要 Rust 工具链（MSVC target）：

```powershell
git clone https://github.com/arthur-w-chen/ArkeQuickSwitch.git
cd ArkeQuickSwitch
cargo build --release
Copy-Item .\target\release\arke-quick-switch.exe .\ArkeQuickSwitch.exe
Copy-Item .\settings.example.ini .\settings.ini
```

`build.rs` 通过链接器参数 `/MANIFEST:EMBED` + `/MANIFESTINPUT:app.manifest` 嵌入应用清单（Common Controls v6 与 Windows 10/11 兼容性声明），不需要额外 crate 或资源编译器。

或使用：

```powershell
.\build.ps1
```

`Cargo.lock` 已锁定依赖；首次构建需要联网下载 crates，之后可加 `--offline` 复用缓存。

## 使用

1. 启动 `ArkeQuickSwitch.exe`，只显示托盘图标，不弹主窗口。
2. 打开任意标准“打开/保存”对话框，面板会自动出现；按 `Ctrl+G` 直接跳到 Arke 当前文件夹。
3. 在面板中双击某个文件夹，或选中后点“跳转”。
4. 点“终端在此处”或按 `Ctrl+Alt+T`，在该文件夹打开终端。
5. 退出：托盘图标右键 → 退出，或 `Ctrl+Alt+Q`。

未实现开机自启，不写注册表/启动项。需要自启时，自行把 exe 快捷方式放入启动文件夹。

## 配置

复制 `settings.example.ini` 为 `settings.ini`（与 exe 同目录），按需修改：

```ini
AutoPanel=1        # 1=对话框出现时自动显示面板；0=只用热键/托盘手动显示
PanelWidth=560
PanelHeight=300
ArkeExe=           # 留空自动查找：%ARKE_EXE% → ..\..\arke.exe → C:\tools\arke\arke.exe → PATH
TerminalCommand=   # 可选：自定义终端命令；{path} 替换为文件夹，无占位符则追加路径；留空用内置回退
FontName=          # 留空=系统默认 GUI 字体；选择字体后写入字体名
FontSize=0         # 0=跟随系统默认；选择字体后写入磅值
FontWeight=400     # 400=常规，700=粗体
FontItalic=0       # 1=斜体
Theme=auto         # auto=跟随系统（默认）；light=浅色；dark=深色
```

修改后重启工具生效；`AutoPanel` 也可在托盘菜单里切换，会写回本文件。字体也可在面板“字体”按钮或托盘“界面字体...”里选择，立即应用并保存。`Theme=auto` 时运行中随系统主题自动切换，无需重启；`light`/`dark` 为固定配色。

`TerminalCommand` 示例：

```ini
TerminalCommand=wt.exe -d "{path}"
TerminalCommand=powershell.exe -NoExit -Command "Set-Location -LiteralPath '{path}'"
```

命令按 Windows 命令行规则拆分（支持引号），第一项须是**可执行文件**；不做 shell 展开、环境变量展开或 `start` 等 cmd 内建命令。`{path}` 会原样替换为文件夹路径；若模板中没有 `{path}`，文件夹会作为最后一个参数追加。自定义命令启动失败时回退内置的 `wt.exe → powershell.exe → cmd.exe`。

## 工作方式

- `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` 监听前台窗口；判定 `#32770` + `DUIViewWndClassName`/`SHELLDLL_DefView`，排除自身窗口。
- 通过 `WM_COPYDATA`（`dwData=0x454B5241`）向 `ArkeWindow` 请求 `state`，消息专用 `ArkeQSReply` 窗口接收 JSON；失败时回退 `arke.exe --api -`。
- 托盘：`NIM_ADD` 后设 `NOTIFYICON_VERSION_4`，再以 `NIM_MODIFY` 携带 `NIF_ICON | NIF_TIP | NIF_SHOWTIP` 重发图标与提示（v4 下需 `NIF_SHOWTIP` 才显示标准悬停提示）。图标由 `CreateDIBSection`（32 bpp 带 alpha）+ `CreateIconIndirect` 生成方形色块（绿 `#22C55E` / 红 `#DC2626`）。
- 托盘状态：定时器每 5 tick（约 3 秒）检测一次。优先 `ArkeWindow` + `WM_COPYDATA`；无 `ArkeWindow` 时先确认存在 `arke.exe` 进程，再调用 `arke.exe --api -`。收到可解析 JSON 且 `windows` 为数组、无 `error` 字段判为“已识别”。
- 跳转不使用跨进程 `IShellBrowser` 指针：先 `Ctrl+L` 聚焦对话框地址栏，`GetGUIThreadInfo` 取焦点 `Edit`，跨进程 `WM_SETTEXT` 写入路径，再 `Enter` 导航。
- 面板是原生 Win32 窗口（LISTBOX/STATIC/BUTTON），`SW_SHOWNOACTIVATE + TOPMOST` 显示，不抢对话框焦点。
- 主题：`system_uses_dark()` 读取 `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`（0=深色，1 或缺失=浅色）；`resolve_dark(Theme, system_dark)` 得出实际模式。`apply_theme` 切换调色板与画刷、`DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)` 设置标题栏、`SetWindowTheme("DarkMode_Explorer")` 同步滚动条，并动态调用 `uxtheme.dll` 序号 135/136（`SetPreferredAppMode`/`FlushMenuThemes`）让托盘菜单与系统对话框跟随模式。按钮（`BS_OWNERDRAW`）与列表（`LBS_OWNERDRAWFIXED | LBS_HASSTRINGS`）在 `WM_DRAWITEM` 按调色板自绘。触发：启动、`WM_SETTINGCHANGE`、`WM_THEMECHANGED`、定时器每约 3 秒复查。
- 字体：`ChooseFontW` + `CreateFontIndirectW` + `WM_SETFONT`；面板隐藏时临时显示 owner，关闭后恢复隐藏。
- 终端：`TerminalCommand` 先按 `CommandLineToArgvW` 拆分并替换 `{path}`，直接 `CreateProcess` 启动；为空或启动失败时回退内置的 `wt → powershell → cmd` 链。

## 时序图

- [时序图源（Mermaid，8 图）](docs/sequence-diagrams.md)
- [带 SVG 的预览版](docs/sequence-diagrams-preview.md)
- `docs/diagrams/`：启动、文件对话框→面板、`Ctrl+G`、面板刷新/隐藏、字体、终端、主题切换、退出

## 已验证

- Windows 11 26300、Arke 0.12.2；标准“另存为”对话框端到端验证通过。
- 面板自动出现、列表填充、`Ctrl+G` 与面板双击均切换地址栏、关闭对话框自动隐藏、托盘退出正常。
- “终端在此处”成功启动 Windows Terminal；无 Terminal 时按代码回退 PowerShell/cmd。
- `TerminalCommand` 自定义命令已按实际进程启动验证（`cmd.exe /C` 写入测试文件，路径参数正确）；模板引号拆分与 `{path}` 替换有单元测试覆盖。
- 托盘悬停提示：`NIM_MODIFY` + `NIF_SHOWTIP` 补发提示，并显示 Arke 状态；右键“退出”结束进程。
- 托盘状态指示：Arke 运行中（0 窗口时 CLI 返回 `{"v":1,"windows":[]}`）启动日志为 `status=green`；状态判定、提示长度与图标创建有单元测试（`cargo test --release --offline` 7 passed）。
- 主题（v0.3.0）：`cargo test --release --offline` 11 passed（新增主题解析、自动跟随、调色板对比度、PreferredAppMode 4 个测试）；`Theme=light`/`Theme=dark` 截图确认面板、列表（含选中项）、状态/路径文本、按钮、标题栏配色；`Theme=auto` 下把系统 `AppsUseLightTheme` 由 1 改为 0 并广播 `WM_SETTINGCHANGE("ImmersiveColorSet")`，日志 `theme: dark (mode=auto system=dark reason=settingchange)`，改回后 `theme: light (mode=auto system=light reason=settingchange)`；深色模式下托盘菜单为深色；标准打开对话框出现时面板自动显示并可双击跳转，关闭后隐藏。
- 字体对话框在面板隐藏/可见时均可打开；选择后立即应用、写入 `settings.ini`，重启后加载。
- 定制的 Defender 定点扫描未发现威胁；exe 未签名，源码可审计/重建。

## 限制

- 只支持标准 Windows 打开/保存对话框；WPS、WinRAR、Bandizip 等自定义对话框不在范围。
- 管理员权限运行的对话框/Arke 受 UIPI 限制，`WM_SETTEXT`/合成按键可能失败（日志会记录）。
- 热键仅在标准文件对话框/面板前台时注册；没有对话框且面板隐藏时，`Ctrl+Shift+G` 不会触发，请用托盘菜单。
- 面板尺寸固定；字体过大（如 20pt 以上）可能截断，建议 9–14pt。
- `TerminalCommand` 不做 shell 展开；第一项必须是可执行文件，`start` 等 cmd 内建命令不适用。自定义进程启动成功但自身立即失败时不会自动回退。
- 未做多显示器/DPI 专项测试；未实现自动跳转（只在 `Ctrl+G`/双击时跳）。
- 主题使用 Windows 10 1809+ 的未文档化 uxtheme 接口（`DarkMode_Explorer`、序号 135/136）；这些接口不可用时面板调色板与 DWM 标题栏仍生效，托盘菜单/滚动条回退为系统样式。高对比度主题未做专项适配；“关于”使用系统 `MessageBoxW`，正文由系统绘制。
- 日志含本机路径；分享前请脱敏。

## 安全

- 不联网、不加载 DLL、不注入/hook 其他进程、不修改 Arke/Listary 配置或文件。
- 只读 Arke 官方 `state`（`WM_COPYDATA` / `arke.exe --api -`），请求带 `"selection":false`。
- 只对前台标准文件对话框发 `Ctrl+L`/`WM_SETTEXT`/`Enter`，不触碰其他窗口。
- 运行时写操作仅限自身目录的 `settings.ini`、`arke-quickswitch.log`。

## 许可与声明

- 本项目为 MIT 许可，见 [LICENSE](LICENSE)。
- [Arke](https://github.com/Koimsurai/Arke) 为 AGPL-3.0 项目；本工具只通过其文档化 JSON 接口通信，不复制 Arke 代码，属独立工具，与 Arke 维护者无隶属关系。
- [Listary](https://www.listary.com/) 是第三方软件；本工具不依赖、不修改 Listary。
