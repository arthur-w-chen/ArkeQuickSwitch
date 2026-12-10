# ArkeQuickSwitch 时序图

- 版本基线：`v0.2.1`，构建号 `20261210.5`
- 代码：`src/main.rs`（62,763 B，SHA256 `938e158e…0185`）
- 用途：按**实际代码路径**记录启动、文件对话框、`Ctrl+G`、面板刷新、字体选择、终端与退出时序；用于维护、审计和后续改动回归。
- 说明：Mermaid 源可直接在 GitHub/VS Code/Cherry Studio 渲染；同目录 `diagrams/` 下有渲染后的 SVG。

## 1. 参与者与代码锚点

| 参与者 | 说明 | 代码锚点 |
|---|---|---|
| `ArkeQuickSwitch` | 本工具主进程/消息循环 | `src/main.rs:1899` `main()` |
| `ArkeQSPanel` | 原生 Win32 面板（LISTBOX/STATIC/BUTTON） | `src/main.rs:1968` 创建；`panel_wndproc` |
| `ArkeQSReply` | `HWND_MESSAGE` 回复窗，接收 Arke 的 `WM_COPYDATA` 回复 | `src/main.rs:1994` 创建；`ask_copy_data` `src/main.rs:355` |
| `Arke` | Arke 主程序（`ArkeWindow`，integration API v1） | `WM_COPYDATA` / `arke.exe --api -` |
| 文件对话框 | 标准 Windows 打开/保存对话框（`#32770`） | `is_file_dialog` `src/main.rs:474` |
| WinEvent | `EVENT_SYSTEM_FOREGROUND` 前台切换事件 | `on_foreground` `src/main.rs:1389` |
| 托盘 | `Shell_NotifyIconW` 图标与右键菜单 | `add_tray` / `on_tray` |
| `settings.ini` | 同目录配置（含字体键） | `Settings::load/save` `src/main.rs:152/183` |

## 2. 启动与初始化

![启动与初始化](./diagrams/01_启动与初始化.svg)

要点：

- 单实例互斥体在进程生命周期内持有；第二个实例只弹提示，不创建面板。
- 面板创建后由 `WM_CREATE` 创建子控件；`ArkeQSReply` 是消息专用窗口，不显示。
- 启动时不主动显示面板，只创建托盘图标、WinEvent 钩子和 600 ms 定时器。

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

## 6. 界面字体选择（v0.2.0）

![字体选择](./diagrams/05_字体选择.svg)

要点：

- `ChooseFontW` 的 owner 是面板；面板隐藏时先临时 `SW_SHOWNOACTIVATE`，否则字体对话框可能创建失败（v0.2.0 修复）。
- 选择结果同时写入 `settings.ini` 并立即应用，重启后由 `Settings::load` + `apply_font` 恢复。
- 取消路径只写日志，不修改配置或控件字体。

## 7. 终端在此处

![终端在此处](./diagrams/06_终端在此处.svg)

要点：

- 面板路径优先使用当前选中项；列表无选中项时才回退到 Arke 活动文件夹。
- 热键路径直接取 Arke 活动文件夹，不依赖面板选中项。
- `TerminalCommand` 非空时：按 Windows 命令行规则拆分（支持引号），把 `{path}` 替换为文件夹；没有占位符时把路径追加为最后一个参数。第一项必须是可执行文件；不做 shell/环境变量展开。
- 自定义命令启动失败或命令行为空/无法拆分时，回退内置的 `wt.exe → powershell.exe → cmd.exe`，并写日志。自定义进程启动成功但自身立即退出时，不自动回退。

## 8. 退出

![退出](./diagrams/07_退出.svg)

要点：

- `exit_app` 先置 `exiting` 防重入，再按「定时器 → 热键 → WinEvent → 字体 → 托盘 → 面板 → 消息循环」顺序清理。
- 退出不删除 `settings.ini` 和日志；卸载时手动删除整个目录。

## 9. 关键时序约束

| 约束 | 原因 | 代码位置 |
|---|---|---|
| 热键只在标准文件对话框/面板前台时注册 | 避免全局吞掉 `Ctrl+G`/`Ctrl+Alt+T` | `activate_dialog` / `clear_dialog` |
| 文件对话框前台时 `get_state(false)` | 避免启动 `arke.exe --api` 干扰对话框 | `get_state` / `show_panel_for_dialog` |
| 面板用 `SW_SHOWNOACTIVATE` + `TOPMOST` | 不抢对话框焦点，同时保持可见 | `position_and_show` |
| 跳转不用跨进程 COM 指针 | 跨进程 `IShellBrowser` 不能直接使用 | `jump_dialog` |
| 字体对话框 owner 必须先可见 | 隐藏 owner 会导致 `ChooseFontW` 失败 | `choose_font` |
| 退出前先注销热键/钩子/托盘 | 避免残留全局热键与托盘图标 | `exit_app` |

## 10. 渲染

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

（SVG 由上述 Markdown 中的 Mermaid 块渲染，文件名为渲染后重命名；重新生成时以实际输出名为准。）
