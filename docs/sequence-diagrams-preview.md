# ArkeQuickSwitch 时序图

- 版本基线：`v0.3.0`，构建号 `20261226.1`
- 代码：`src/main.rs`（92,065 B，SHA256 `1b9981a8…d7dd`）
- 用途：按**实际代码路径**记录启动、文件对话框、`Ctrl+G`、面板刷新、字体选择、终端、主题切换与退出时序；用于维护、审计和后续改动回归。
- 说明：Mermaid 源可直接在 GitHub/VS Code/Cherry Studio 渲染；同目录 `diagrams/` 下有渲染后的 SVG。

## 1. 参与者与代码锚点

| 参与者 | 说明 | 代码锚点 |
|---|---|---|
| `ArkeQuickSwitch` | 本工具主进程/消息循环 | `src/main.rs:2828` `main()` |
| `ArkeQSPanel` | 原生 Win32 面板（LISTBOX/STATIC/BUTTON，自绘按钮与自绘列表） | `src/main.rs:2902` 创建；`panel_wndproc` `:2589` |
| `ArkeQSReply` | `HWND_MESSAGE` 回复窗，接收 Arke 的 `WM_COPYDATA` 回复 | `src/main.rs:2928` 创建；`ask_copy_data` `src/main.rs:661` |
| `Arke` | Arke 主程序（`ArkeWindow`，integration API v1） | `WM_COPYDATA` / `arke.exe --api -` |
| 文件对话框 | 标准 Windows 打开/保存对话框（`#32770`） | `is_file_dialog` `src/main.rs:843` |
| WinEvent | `EVENT_SYSTEM_FOREGROUND` 前台切换事件 | `on_foreground` `src/main.rs:2065` |
| 托盘 | `Shell_NotifyIconW` 图标、右键菜单与状态指示（v0.2.2） | `add_tray` `:2220` / `apply_tray` `:2212` / `make_indicator_icon` `:2136` / `update_tray_status` `:2257` / `on_tray` `:2545` |
| 主题（v0.3.0） | 调色板、DWM 标题栏、uxtheme 应用模式、自绘控件 | `Palette` `:357` / `resolve_dark` `:333` / `system_uses_dark` `:410` / `apply_theme` `:1212` / `sync_theme` `:1286` / `draw_button_item` `:1331` / `draw_list_item` `:1374` |
| `settings.ini` | 同目录配置（含字体键、主题键 `Theme`） | `Settings::load/save` `src/main.rs:231/263` |

## 2. 启动与初始化

![启动与初始化](./diagrams/01_启动与初始化.svg)

要点：

- 单实例互斥体在进程生命周期内持有；第二个实例只弹提示，不创建面板。
- 面板创建后由 `WM_CREATE` 创建子控件；`ArkeQSReply` 是消息专用窗口，不显示。
- 启动时不主动显示面板，只创建托盘图标、WinEvent 钩子和 600 ms 定时器。
- v0.2.2：`NOTIFYICON_VERSION_4` 下不补发 `NIF_SHOWTIP` 时标准悬停提示不显示，因此 `NIM_SETVERSION` 后再发一次 `NIM_MODIFY`。
- v0.3.0：面板创建后立即 `sync_theme("startup")`（在托盘图标之前），保证首个对话框出现时已是正确配色；`apply_theme` 只在解析出的深/浅状态变化时执行。

## 3. 文件对话框出现 → 自动显示面板

![文件对话框与面板](./diagrams/02_文件对话框与面板.svg)

要点：

- `activate_dialog` 先查一次 `state` 判断是否有文件夹；`show_panel_for_dialog` 再查一次用于填充列表，因此一次显示会发两次 `WM_COPYDATA` 请求。
- `AutoPanel=0` 时面板不自动出现，但仍注册热键；之后可用 `Ctrl+Shift+G` 手动显示。
- `get_state(false)` 表示只走 `WM_COPYDATA`，不回退 CLI；这是为了避免在文件对话框前台时启动 `arke.exe --api` 造成干扰。

## 4. `Ctrl+G` 对话框跳转

![Ctrl+G 跳转](./diagrams/03_Ctrl+G跳转.svg)

要点：

- 外部进程不能使用 Listary 的跨进程 `IShellBrowser` 指针；这里用「`Ctrl+L` 聚焦地址栏 + 跨进程 `WM_SETTEXT` + `Enter`」。
- `GetGUIThreadInfo` 取的是对话框所属线程的焦点控件；若焦点不是 `Edit`，再按 `Address Band Root → ToolbarWindow32 → Edit` 查找。
- 面板双击/「跳转」按钮走 `jump_selected → jump_to_pane`，最终调用同一个 `jump_dialog`；上图以 `Ctrl+G` 为代表。
- 失败只写日志/状态，不尝试可能触发「保存」的兜底动作。

## 5. 面板刷新与自动隐藏

![面板刷新与隐藏](./diagrams/04_面板刷新与隐藏.svg)

要点：

- 面板可见时，每约 1.8 s 刷新 Arke 列表；文件对话框在前台时禁用 CLI 回退（`allow=false`）。
- 对话框移动/缩放会重新计算面板位置；对话框关闭或前台切走会 `clear_dialog`，注销热键并隐藏面板。
- 600 ms 定时器同时负责 `pending` 对话框的重试识别，避免某些对话框前台事件早于窗口初始化。
- v0.2.2：定时器每 5 tick（约 3 s）刷新托盘状态图标；判定条件为 JSON 可解析、`windows` 为数组、无 `error` 字段。
- v0.3.0：同一 5 tick 周期调用 `sync_theme("poll")` 复查系统主题；状态未变化时 `apply_theme` 立即返回。

## 6. 界面字体选择（v0.2.0）

![字体选择](./diagrams/05_字体选择.svg)

要点：

- `ChooseFontW` 的 owner 是面板；面板隐藏时先临时 `SW_SHOWNOACTIVATE`，否则字体对话框可能创建失败（v0.2.0 修复）。
- 选择结果同时写入 `settings.ini`（含 `Theme` 键）并立即应用，重启后由 `Settings::load` + `apply_font` 恢复。
- v0.3.0 列表为自绘（`LBS_OWNERDRAWFIXED | LBS_HASSTRINGS`），`apply_font` 末尾调用 `update_list_item_height` 发 `LB_SETITEMHEIGHT`，使行高跟随所选字体。
- 取消路径只写日志，不修改配置或控件字体。

## 7. 终端在此处

![终端在此处](./diagrams/06_终端在此处.svg)

要点：

- 面板路径优先使用当前选中项；列表无选中项时才回退到 Arke 活动文件夹。
- 热键路径直接取 Arke 活动文件夹，不依赖面板选中项。
- `TerminalCommand` 非空时：按 Windows 命令行规则拆分（支持引号），把 `{path}` 替换为文件夹；没有占位符时把路径追加为最后一个参数。第一项必须是可执行文件；不做 shell/环境变量展开。
- 自定义命令启动失败或命令行为空/无法拆分时，回退内置的 `wt.exe → powershell.exe → cmd.exe`，并写日志。自定义进程启动成功但自身立即退出时，不自动回退。

## 8. 主题切换（v0.3.0）

![主题切换](./diagrams/08_主题切换.svg)

要点：

- `settings.ini` 的 `Theme`：`auto`（默认，跟随系统）、`light`、`dark`。`auto` 向 uxtheme 传 `AllowDark`；`light`/`dark` 传 `ForceLight`/`ForceDark`，此时系统主题变化后 `resolve_dark` 结果不变，`apply_theme` 直接返回。
- 系统主题读取 `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`：`0` = 深色，`1` 或读取失败 = 浅色。
- 自绘控件：按钮使用 `BS_OWNERDRAW`，列表使用 `LBS_OWNERDRAWFIXED | LBS_HASSTRINGS`。`WM_DRAWITEM` 中按钮绘制按下偏移 1 px、聚焦时边框用 focus 色；列表项文本用 `LB_GETTEXT` 取回（`LB_ADDSTRING` 下 `itemData` 可能为 0，不作指针解引用）。
- 触发来源：启动 `sync_theme("startup")`、`WM_SETTINGCHANGE`、`WM_THEMECHANGED`、定时器 `sync_theme("poll")`；`applying_theme` 标志防止 `SetWindowTheme`/`RedrawWindow` 引出的消息重入。
- 已知限制：`DarkMode_Explorer` 与 uxtheme 序号 135/136 是 Windows 10 1809+ 未文档化接口，`GetProcAddress` 失败时跳过（面板调色板与 DWM 标题栏仍生效）；DWM 深色标题栏依赖 `app.manifest` 声明的 Windows 10/11 兼容性；`关于` 使用系统 `MessageBoxW`，正文由系统绘制。

## 9. 退出

![退出](./diagrams/07_退出.svg)

要点：

- `exit_app` 先置 `exiting` 防重入，再按「定时器 → 热键 → WinEvent → 字体 → 托盘 → 主题画刷 → 面板 → 消息循环」顺序清理。
- 退出不删除 `settings.ini` 和日志；卸载时手动删除整个目录。

## 10. 关键时序约束

| 约束 | 原因 | 代码位置 |
|---|---|---|
| 热键只在标准文件对话框/面板前台时注册 | 避免全局吞掉 `Ctrl+G`/`Ctrl+Alt+T` | `activate_dialog` / `clear_dialog` |
| 文件对话框前台时 `get_state(false)` | 避免启动 `arke.exe --api` 干扰对话框 | `get_state` / `show_panel_for_dialog` |
| 面板用 `SW_SHOWNOACTIVATE` + `TOPMOST` | 不抢对话框焦点，同时保持可见 | `position_and_show` |
| 跳转不用跨进程 COM 指针 | 跨进程 `IShellBrowser` 不能直接使用 | `jump_dialog` |
| 字体对话框 owner 必须先可见 | 隐藏 owner 会导致 `ChooseFontW` 失败 | `choose_font` |
| 退出前先注销热键/钩子/托盘 | 避免残留全局热键与托盘图标 | `exit_app` |
| 托盘 v4 下补发 `NIM_MODIFY` + `NIF_SHOWTIP` | 否则标准悬停提示不显示 | `add_tray` / `apply_tray` |
| 托盘轮询先确认 `arke.exe` 进程存在 | 避免 Arke 未运行时每 3 s 拉起 CLI 进程 | `poll_arke_state` / `arke_process_running` |
| 主题只在解析结果变化时重绘 | `WM_SETTINGCHANGE` 也会因字体/区域等变化广播 | `apply_theme` 的 `theme_initialized` / `theme_dark` 比较 |
| `applying_theme` 防重入 | `SetWindowTheme`/`RedrawWindow` 会引出 `WM_THEMECHANGED` 等消息 | `panel_wndproc` |
| 自绘列表项文本用 `LB_GETTEXT` 读取 | `LB_ADDSTRING` 时 `itemData` 可能为 0，解引用会崩溃 | `draw_list_item` |
| 主题依赖 Win10 1809+ 未文档化 uxtheme 导出 | 缺失时降级为调色板 + DWM 标题栏 | `uxtheme_ordinal` / `set_preferred_app_mode` |

## 11. 渲染

```powershell
# 在仓库根目录，渲染全部 Mermaid 图到 docs/diagrams/
mmdc -i docs/sequence-diagrams.md -o docs/sequence-diagrams-preview.md -a docs/diagrams -e svg
```

已落盘：

- `diagrams/01_启动与初始化.svg`
- `diagrams/02_文件对话框与面板.svg`
- `diagrams/03_Ctrl+G跳转.svg`
- `diagrams/04_面板刷新与隐藏.svg`
- `diagrams/05_字体选择.svg`
- `diagrams/06_终端在此处.svg`
- `diagrams/07_退出.svg`
- `diagrams/08_主题切换.svg`（v0.3.0）

（SVG 由上述 Markdown 中的 Mermaid 块渲染，文件名为渲染后重命名；重新生成时以实际输出名为准。）
