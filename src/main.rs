#![windows_subsystem = "windows"]
#![allow(static_mut_refs)]

use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use serde_json::Value;
use windows::core::{w, BOOL, PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, COLORREF, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE,
    HINSTANCE, HLOCAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, CreateFontIndirectW, CreateSolidBrush, DeleteObject,
    DrawFocusRect, DrawTextW, FillRect, FrameRect, GetDC, GetMonitorInfoW, GetObjectW,
    GetStockObject, GetSysColorBrush, GetTextMetricsW, InvalidateRect, MonitorFromWindow,
    RedrawWindow, ReleaseDC, SelectObject, SetBkColor, SetBkMode, SetTextColor, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, COLOR_WINDOW, DEFAULT_GUI_FONT, DIB_RGB_COLORS, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FONT_CHARSET, HBRUSH, HDC,
    HFONT, HGDIOBJ, LOGFONTW, MONITORINFO, MONITOR_DEFAULTTONEAREST, RDW_ALLCHILDREN, RDW_ERASE,
    RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, TEXTMETRICW, TRANSPARENT,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::Dialogs::{
    ChooseFontW, CF_EFFECTS, CF_FORCEFONTEXIST, CF_INITTOLOGFONTSTRUCT, CF_SCREENFONTS, CHOOSEFONTW,
};
use windows::Win32::UI::Controls::{
    SetWindowTheme, DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED,
    ODT_BUTTON,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, EnableWindow, RegisterHotKey, UnregisterHotKey, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_CONTROL, VK_G, VK_L, VK_Q,
    VK_RETURN, VK_T,
};
use windows::Win32::UI::Shell::{
    CommandLineToArgvW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const BUILD_ID: &str = "20261226.1";
const TRAY_TIP: &str = "ArkeQuickSwitch-快速跳转到Arke打开的文件夹";
/// uxtheme.dll undocumented exports (Windows 10 1809+): SetPreferredAppMode / FlushMenuThemes.
const UXT_SET_PREFERRED_APP_MODE: usize = 135;
const UXT_FLUSH_MENU_THEMES: usize = 136;
/// Timer tick (600 ms) cadence for re-checking Arke for the tray status icon.
const TRAY_POLL_TICKS: u32 = 5;
// Indicator colours, RGB.
const ICON_GREEN_FILL: [u8; 3] = [34, 197, 94];
const ICON_GREEN_EDGE: [u8; 3] = [21, 128, 61];
const ICON_RED_FILL: [u8; 3] = [220, 38, 38];
const ICON_RED_EDGE: [u8; 3] = [153, 27, 27];
const REQUEST: &str = "{\"v\":1,\"cmd\":\"state\",\"selection\":false}";
const ARKE_TAG: usize = 0x454B5241;

const HOTKEY_JUMP: i32 = 1;
const HOTKEY_PANEL: i32 = 2;
const HOTKEY_TERMINAL: i32 = 3;
const HOTKEY_EXIT: i32 = 4;

const ID_LIST: i32 = 100;
const ID_JUMP: i32 = 101;
const ID_TERMINAL: i32 = 102;
const ID_REFRESH: i32 = 103;
const ID_CLOSE: i32 = 104;
const ID_STATUS: i32 = 105;
const ID_PATH: i32 = 106;
const ID_FONT: i32 = 107;

const MENU_SHOW: usize = 2001;
const MENU_AUTO: usize = 2002;
const MENU_TERMINAL: usize = 2003;
const MENU_EXIT: usize = 2004;
const MENU_FONT: usize = 2005;
const MENU_ABOUT: usize = 2006;

const WM_TRAY: u32 = WM_APP + 1;

static mut APP: Option<AppState> = None;
static mut REPLY_BUF: Option<Vec<u8>> = None;

unsafe fn app() -> &'static mut AppState {
    APP.as_mut().expect("app state not initialized")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Split a Windows command line into executable + arguments, honoring quotes.
/// Returns None for an empty or unparsable command line.
unsafe fn split_command_line(cmd: &str) -> Option<Vec<String>> {
    let w = wide(cmd);
    let mut argc = 0i32;
    let argv = CommandLineToArgvW(PCWSTR(w.as_ptr()), &mut argc);
    if argv.is_null() {
        return None;
    }

    let mut out = Vec::new();
    for i in 0..argc.max(0) as usize {
        let p = *argv.add(i);
        if p.0.is_null() {
            continue;
        }
        let mut len = 0usize;
        while *p.0.add(len) != 0 {
            len += 1;
        }
        out.push(from_wide(std::slice::from_raw_parts(p.0, len)));
    }
    let _ = LocalFree(Some(HLOCAL(argv as *mut c_void)));
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Expand `{path}` in every argument; if the template has no placeholder,
/// append the path as the final argument. No shell expansion is performed.
unsafe fn expand_terminal_args(template: &str, path: &str) -> Option<Vec<String>> {
    let mut args = split_command_line(template)?;
    let mut replaced = false;
    for arg in &mut args {
        if arg.contains("{path}") {
            *arg = arg.replace("{path}", path);
            replaced = true;
        }
    }
    if !replaced {
        args.push(path.to_string());
    }
    if args.is_empty() {
        None
    } else {
        Some(args)
    }
}

fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn log(msg: &str) {
    let dir = app_dir();
    let path = dir.join("arke-quickswitch.log");
    let _ = fs::create_dir_all(&dir);
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 1024 * 1024 {
            let old = dir.join("arke-quickswitch.log.old");
            let _ = fs::remove_file(&old);
            let _ = fs::rename(&path, &old);
        }
    }
    let st = unsafe { GetLocalTime() };
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}  {}\r\n",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds, msg
    );
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
}

#[derive(Clone)]
struct Settings {
    auto_panel: bool,
    panel_width: i32,
    panel_height: i32,
    arke_exe: String,
    terminal_command: String,
    font_name: String,
    font_size: i32,
    font_weight: i32,
    font_italic: bool,
    theme: ThemeMode,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_panel: true,
            panel_width: 560,
            panel_height: 300,
            arke_exe: String::new(),
            terminal_command: String::new(),
            font_name: String::new(),
            font_size: 0,
            font_weight: 400,
            font_italic: false,
            theme: ThemeMode::Auto,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        app_dir().join("settings.ini")
    }

    fn load() -> Settings {
        let path = Settings::path();
        match fs::read_to_string(&path) {
            Ok(t) => Settings::parse(&t),
            Err(_) => Settings::default(),
        }
    }

    fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let mut parts = line.splitn(2, '=');
            let key = parts.next().unwrap_or("").trim();
            let val = parts.next().unwrap_or("").trim();
            match key.to_ascii_lowercase().as_str() {
                "autopanel" => s.auto_panel = parse_bool(val, s.auto_panel),
                "panelwidth" => s.panel_width = parse_i32(val, s.panel_width),
                "panelheight" => s.panel_height = parse_i32(val, s.panel_height),
                "arkeexe" | "arkexe" => s.arke_exe = val.to_string(),
                "terminalcommand" => s.terminal_command = val.to_string(),
                "fontname" => s.font_name = val.to_string(),
                "fontsize" => s.font_size = parse_i32(val, s.font_size),
                "fontweight" => s.font_weight = parse_i32(val, s.font_weight),
                "fontitalic" => s.font_italic = parse_bool(val, s.font_italic),
                "theme" => s.theme = parse_theme(val),
                _ => {}
            }
        }
        s
    }

    fn save(&self) {
        let mut text = String::new();
        text.push_str("# Arke Quick Switch settings\r\n");
        text.push_str(&format!(
            "AutoPanel={}\r\n",
            if self.auto_panel { 1 } else { 0 }
        ));
        text.push_str(&format!("PanelWidth={}\r\n", self.panel_width));
        text.push_str(&format!("PanelHeight={}\r\n", self.panel_height));
        text.push_str(&format!("ArkeExe={}\r\n", self.arke_exe));
        text.push_str(&format!("TerminalCommand={}\r\n", self.terminal_command));
        text.push_str(&format!("FontName={}\r\n", self.font_name));
        text.push_str(&format!("FontSize={}\r\n", self.font_size));
        text.push_str(&format!("FontWeight={}\r\n", self.font_weight));
        text.push_str(&format!(
            "FontItalic={}\r\n",
            if self.font_italic { 1 } else { 0 }
        ));
        text.push_str(&format!("Theme={}\r\n", self.theme.as_str()));
        let _ = fs::write(Settings::path(), text);
    }
}

fn parse_bool(s: &str, fallback: bool) -> bool {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => fallback,
    }
}

fn parse_i32(s: &str, fallback: i32) -> i32 {
    s.trim().parse::<i32>().unwrap_or(fallback)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ThemeMode {
    Auto,
    Light,
    Dark,
}

fn parse_theme(s: &str) -> ThemeMode {
    match s.trim().to_ascii_lowercase().as_str() {
        "light" | "浅色" => ThemeMode::Light,
        "dark" | "深色" => ThemeMode::Dark,
        _ => ThemeMode::Auto,
    }
}

impl ThemeMode {
    fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Auto => "auto",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    fn label(self) -> &'static str {
        match self {
            ThemeMode::Auto => "跟随系统",
            ThemeMode::Light => "浅色",
            ThemeMode::Dark => "深色",
        }
    }
}

/// Resolve the effective theme: `auto` follows the system app theme,
/// `light`/`dark` force the palette regardless of the system setting.
fn resolve_dark(mode: ThemeMode, system_dark: bool) -> bool {
    match mode {
        ThemeMode::Auto => system_dark,
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
    }
}

/// uxtheme `PreferredAppMode` values passed to ordinal 135.
fn preferred_app_mode(mode: ThemeMode) -> i32 {
    match mode {
        // Default=0, AllowDark=1 (follow system), ForceDark=2, ForceLight=3.
        ThemeMode::Auto => 1,
        ThemeMode::Dark => 2,
        ThemeMode::Light => 3,
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

/// Colours used by the owner-drawn panel, list box and buttons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Palette {
    dark: bool,
    panel_bg: COLORREF,
    list_bg: COLORREF,
    list_text: COLORREF,
    list_sel_bg: COLORREF,
    list_sel_text: COLORREF,
    btn_bg: COLORREF,
    btn_pressed: COLORREF,
    btn_border: COLORREF,
    btn_text: COLORREF,
    btn_disabled_text: COLORREF,
    focus: COLORREF,
}

impl Palette {
    fn for_mode(dark: bool) -> Palette {
        if dark {
            Palette {
                dark,
                panel_bg: rgb(0x20, 0x20, 0x20),
                list_bg: rgb(0x2B, 0x2B, 0x2B),
                list_text: rgb(0xE6, 0xE6, 0xE6),
                list_sel_bg: rgb(0x26, 0x4F, 0x78),
                list_sel_text: rgb(0xFF, 0xFF, 0xFF),
                btn_bg: rgb(0x3A, 0x3A, 0x3A),
                btn_pressed: rgb(0x2A, 0x2A, 0x2A),
                btn_border: rgb(0x5A, 0x5A, 0x5A),
                btn_text: rgb(0xE6, 0xE6, 0xE6),
                btn_disabled_text: rgb(0x8C, 0x8C, 0x8C),
                focus: rgb(0x60, 0xA5, 0xFA),
            }
        } else {
            Palette {
                dark,
                panel_bg: rgb(0xFF, 0xFF, 0xFF),
                list_bg: rgb(0xFF, 0xFF, 0xFF),
                list_text: rgb(0x1F, 0x1F, 0x1F),
                list_sel_bg: rgb(0x00, 0x78, 0xD7),
                list_sel_text: rgb(0xFF, 0xFF, 0xFF),
                btn_bg: rgb(0xF3, 0xF3, 0xF3),
                btn_pressed: rgb(0xD6, 0xD6, 0xD6),
                btn_border: rgb(0xAD, 0xAD, 0xAD),
                btn_text: rgb(0x1F, 0x1F, 0x1F),
                btn_disabled_text: rgb(0x6D, 0x6D, 0x6D),
                focus: rgb(0x00, 0x78, 0xD7),
            }
        }
    }
}

/// Read HKCU\...\Themes\Personalize\AppsUseLightTheme. Returns true when the
/// user has selected the dark app theme (value 0); missing value = light.
fn system_uses_dark() -> bool {
    unsafe {
        let mut light: u32 = 1;
        let mut size = size_of::<u32>() as u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light as *mut u32 as *mut c_void),
            Some(&mut size),
        );
        r == ERROR_SUCCESS && light == 0
    }
}

unsafe fn uxtheme_ordinal(ordinal: usize) -> Option<unsafe extern "system" fn() -> isize> {
    let module = match GetModuleHandleW(w!("uxtheme.dll")) {
        Ok(m) => m,
        Err(_) => match LoadLibraryW(w!("uxtheme.dll")) {
            Ok(m) => m,
            Err(_) => return None,
        },
    };
    GetProcAddress(module, PCSTR(ordinal as *const u8))
}

/// uxtheme ordinal 135: let menus / common dialogs follow the chosen app mode.
unsafe fn set_preferred_app_mode(mode: ThemeMode) {
    type Fn = unsafe extern "system" fn(i32) -> i32;
    if let Some(f) = uxtheme_ordinal(UXT_SET_PREFERRED_APP_MODE) {
        let f: Fn = std::mem::transmute(f);
        let _ = f(preferred_app_mode(mode));
    }
}

/// uxtheme ordinal 136: flush cached menu themes after a mode change.
unsafe fn flush_menu_themes() {
    type Fn = unsafe extern "system" fn();
    if let Some(f) = uxtheme_ordinal(UXT_FLUSH_MENU_THEMES) {
        let f: Fn = std::mem::transmute(f);
        f();
    }
}

/// Dark title bar via DWM; attribute 19 for Windows 10 1809-1903, 20 for 2004+.
unsafe fn set_dark_titlebar(hwnd: HWND, dark: bool) {
    if hwnd.0.is_null() {
        return;
    }
    let value = BOOL(if dark { 1 } else { 0 });
    let ptr = &value as *const BOOL as *const c_void;
    let size = size_of::<BOOL>() as u32;
    if DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, ptr, size).is_err() {
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(19), ptr, size);
    }
}

unsafe fn fill_rect_color(hdc: HDC, rc: &RECT, color: COLORREF) {
    let brush = CreateSolidBrush(color);
    if !brush.0.is_null() {
        let _ = FillRect(hdc, rc, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

unsafe fn frame_rect_color(hdc: HDC, rc: &RECT, color: COLORREF) {
    let brush = CreateSolidBrush(color);
    if !brush.0.is_null() {
        let _ = FrameRect(hdc, rc, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

#[derive(Clone, Default)]
struct Pane {
    window_active: bool,
    tab_active: bool,
    pane_active: bool,
    win_idx: usize,
    tab_idx: usize,
    pane_idx: usize,
    kind: String,
    path: String,
}

impl Pane {
    fn is_folder(&self) -> bool {
        self.kind == "folder" && !self.path.is_empty()
    }

    fn is_current(&self) -> bool {
        self.window_active && self.tab_active && self.pane_active
    }

    fn display(&self) -> String {
        if self.is_current() {
            format!("* {}  (当前)", self.path)
        } else {
            format!(
                "  {}  [窗口 {}/标签 {}/窗格 {}]",
                self.path,
                self.win_idx + 1,
                self.tab_idx + 1,
                self.pane_idx + 1
            )
        }
    }
}

#[derive(Clone, Default)]
struct Snapshot {
    panes: Vec<Pane>,
    windows: usize,
    error: Option<String>,
}

impl Snapshot {
    fn active_folder(&self) -> Option<&Pane> {
        self.panes
            .iter()
            .find(|p| p.is_folder() && p.window_active && p.tab_active && p.pane_active)
    }

    fn has_folders(&self) -> bool {
        self.panes.iter().any(|p| p.is_folder())
    }
}

fn parse_state(json: &str) -> Snapshot {
    let mut snap = Snapshot::default();
    let v: Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(e) => {
            snap.error = Some(e.to_string());
            return snap;
        }
    };
    if let Some(code) = v
        .get("error")
        .and_then(|e| e.get("code"))
        .and_then(|x| x.as_str())
    {
        snap.error = Some(code.to_string());
    }
    if let Some(ws) = v.get("windows").and_then(|x| x.as_array()) {
        snap.windows = ws.len();
        for (wi, w) in ws.iter().enumerate() {
            let wa = w.get("active").and_then(|x| x.as_bool()).unwrap_or(false);
            if let Some(tabs) = w.get("tabs").and_then(|x| x.as_array()) {
                for (ti, t) in tabs.iter().enumerate() {
                    let ta = t.get("active").and_then(|x| x.as_bool()).unwrap_or(false);
                    if let Some(panes) = t.get("panes").and_then(|x| x.as_array()) {
                        for (pi, p) in panes.iter().enumerate() {
                            let pa = p.get("active").and_then(|x| x.as_bool()).unwrap_or(false);
                            let loc = p.get("location");
                            let kind = loc
                                .and_then(|l| l.get("kind"))
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .to_string();
                            let path = loc
                                .and_then(|l| l.get("path"))
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .to_string();
                            snap.panes.push(Pane {
                                window_active: wa,
                                tab_active: ta,
                                pane_active: pa,
                                win_idx: wi,
                                tab_idx: ti,
                                pane_idx: pi,
                                kind,
                                path,
                            });
                        }
                    }
                }
            }
        }
    }
    snap
}

fn find_arke_exe(settings: &Settings) -> Option<String> {
    if !settings.arke_exe.is_empty() && Path::new(&settings.arke_exe).is_file() {
        return Some(settings.arke_exe.clone());
    }
    if let Ok(env) = std::env::var("ARKE_EXE") {
        if Path::new(&env).is_file() {
            return Some(env);
        }
    }
    let base = app_dir();
    let p1 = base.join("..").join("..").join("arke.exe");
    if p1.is_file() {
        return p1.to_str().map(|s| s.to_string());
    }
    let p2 = PathBuf::from(r"C:\tools\arke\arke.exe");
    if p2.is_file() {
        return p2.to_str().map(|s| s.to_string());
    }
    if let Ok(path) = std::env::var("PATH") {
        for part in path.split(';') {
            let dir = part.trim();
            if dir.is_empty() {
                continue;
            }
            let c = Path::new(dir).join("arke.exe");
            if c.is_file() {
                return c.to_str().map(|s| s.to_string());
            }
        }
    }
    None
}

unsafe fn ask_copy_data_hwnd(arke: HWND) -> Option<String> {
    if arke.0.is_null() {
        return None;
    }
    let reply = app().reply;
    if reply.0.is_null() {
        return None;
    }
    let bytes = REQUEST.as_bytes();
    let mut cds = COPYDATASTRUCT {
        dwData: ARKE_TAG,
        cbData: bytes.len() as u32,
        lpData: bytes.as_ptr() as *mut c_void,
    };
    let mut result: usize = 0;
    let ok = SendMessageTimeoutW(
        arke,
        WM_COPYDATA,
        WPARAM(reply.0 as usize),
        LPARAM(&mut cds as *mut _ as isize),
        SMTO_ABORTIFHUNG,
        1500,
        Some(&mut result),
    );
    if ok.0 == 0 {
        log(&format!("WM_COPYDATA failed err={}", GetLastError().0));
        return None;
    }
    let buf = REPLY_BUF.take()?;
    String::from_utf8(buf).ok()
}

unsafe fn ask_copy_data() -> Option<String> {
    let arke = FindWindowW(w!("ArkeWindow"), PCWSTR::null()).ok()?;
    ask_copy_data_hwnd(arke)
}

fn ask_cli(settings: &Settings) -> Option<String> {
    let exe = find_arke_exe(settings)?;
    let mut cmd = Command::new(exe);
    cmd.arg("--api")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000);
    let mut child = cmd.spawn().ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(REQUEST.as_bytes());
    }
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        log(&format!("arke --api exit={:?}", out.status.code()));
        return None;
    }
    String::from_utf8(out.stdout)
        .ok()
        .map(|s| s.trim().to_string())
}

unsafe fn get_state(allow_cli: bool) -> Snapshot {
    let json = match ask_copy_data() {
        Some(j) => Some(j),
        None => {
            if allow_cli {
                let settings = app().settings.clone();
                ask_cli(&settings)
            } else {
                None
            }
        }
    };
    match json {
        Some(j) => parse_state(&j),
        None => Snapshot::default(),
    }
}

/// A state reply counts as recognized only when it is a JSON object with a
/// `windows` array and no `error` field.
fn is_recognized_state(json: &str) -> bool {
    match serde_json::from_str::<Value>(json) {
        Ok(v) => {
            v.get("error").is_none()
                && v.get("windows").map(|w| w.is_array()).unwrap_or(false)
        }
        Err(_) => false,
    }
}

struct ArkeProcCtx {
    found: bool,
}

unsafe extern "system" fn enum_arke_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut ArkeProcCtx);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != 0 && pid != GetCurrentProcessId() {
        if let Ok(proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(
                proc,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
            {
                let name = from_wide(&buf[..len as usize]);
                let is_arke = Path::new(&name)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| s.eq_ignore_ascii_case("arke.exe"))
                    .unwrap_or(false);
                if is_arke {
                    ctx.found = true;
                }
            }
            let _ = CloseHandle(proc);
        }
    }
    if ctx.found {
        BOOL(0)
    } else {
        BOOL(1)
    }
}

/// True when any top-level window belongs to an `arke.exe` process. Arke keeps
/// hidden top-level windows while running, so this also detects a minimized or
/// empty Arke whose `ArkeWindow` is not exposed.
unsafe fn arke_process_running() -> bool {
    let mut ctx = ArkeProcCtx { found: false };
    let _ = EnumWindows(
        Some(enum_arke_proc),
        LPARAM(&mut ctx as *mut _ as isize),
    );
    ctx.found
}

/// Tray polling: prefer `WM_COPYDATA`; fall back to `arke.exe --api -` only
/// when Arke is actually running, so a closed Arke never causes periodic
/// process spawns.
unsafe fn poll_arke_state() -> bool {
    let arke = match FindWindowW(w!("ArkeWindow"), PCWSTR::null()) {
        Ok(h) if !h.0.is_null() => Some(h),
        _ => None,
    };
    let json = match arke {
        Some(h) => match ask_copy_data_hwnd(h) {
            Some(j) => Some(j),
            None => {
                let settings = app().settings.clone();
                ask_cli(&settings)
            }
        },
        None => {
            if !arke_process_running() {
                return false;
            }
            let settings = app().settings.clone();
            ask_cli(&settings)
        }
    };
    match json {
        Some(j) => is_recognized_state(&j),
        None => false,
    }
}

fn class_name(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    if n <= 0 {
        String::new()
    } else {
        from_wide(&buf[..n as usize])
    }
}

struct FindCtx {
    class: Vec<u16>,
    found: HWND,
}

unsafe extern "system" fn find_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut FindCtx);
    let mut buf = [0u16; 256];
    let n = GetClassNameW(hwnd, &mut buf);
    if n > 0 && buf[..n as usize] == ctx.class[..] {
        ctx.found = hwnd;
        return BOOL(0);
    }
    BOOL(1)
}

unsafe fn find_child_by_class(parent: HWND, class: &str) -> HWND {
    let mut ctx = FindCtx {
        class: class.encode_utf16().collect(),
        found: HWND(null_mut()),
    };
    let _ = EnumChildWindows(
        Some(parent),
        Some(find_child_proc),
        LPARAM(&mut ctx as *mut _ as isize),
    );
    ctx.found
}

unsafe fn is_file_dialog(hwnd: HWND) -> bool {
    if hwnd.0.is_null() || !IsWindowVisible(hwnd).as_bool() {
        return false;
    }
    if class_name(hwnd) != "#32770" {
        return false;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == GetCurrentProcessId() {
        return false;
    }
    !find_child_by_class(hwnd, "DUIViewWndClassName").0.is_null()
        || !find_child_by_class(hwnd, "SHELLDLL_DefView").0.is_null()
}

unsafe fn focused_edit(dialog: HWND) -> HWND {
    let mut pid = 0u32;
    let tid = GetWindowThreadProcessId(dialog, Some(&mut pid));
    if tid == 0 {
        return HWND(null_mut());
    }
    let mut gti = GUITHREADINFO::default();
    gti.cbSize = size_of::<GUITHREADINFO>() as u32;
    if GetGUIThreadInfo(tid, &mut gti).is_ok()
        && !gti.hwndFocus.0.is_null()
        && class_name(gti.hwndFocus).eq_ignore_ascii_case("Edit")
    {
        gti.hwndFocus
    } else {
        HWND(null_mut())
    }
}

unsafe fn find_address_edit(dialog: HWND) -> HWND {
    let band = find_child_by_class(dialog, "Address Band Root");
    if band.0.is_null() {
        return HWND(null_mut());
    }
    let toolbar = find_child_by_class(band, "ToolbarWindow32");
    if toolbar.0.is_null() {
        return HWND(null_mut());
    }
    find_child_by_class(toolbar, "Edit")
}

unsafe fn jump_dialog(dialog: HWND, path: &str) -> Result<String, String> {
    if !is_file_dialog(dialog) {
        return Err("not a standard file dialog".to_string());
    }
    let _ = SetForegroundWindow(dialog);
    thread::sleep(Duration::from_millis(120));

    keybd_event(VK_CONTROL.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
    keybd_event(VK_L.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
    keybd_event(VK_L.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    keybd_event(VK_CONTROL.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    thread::sleep(Duration::from_millis(300));

    let mut edit = focused_edit(dialog);
    if edit.0.is_null() {
        edit = find_address_edit(dialog);
    }
    if edit.0.is_null() {
        return Err("address edit not found".to_string());
    }

    let w = wide(path);
    let r = SendMessageW(
        edit,
        WM_SETTEXT,
        Some(WPARAM(0)),
        Some(LPARAM(w.as_ptr() as isize)),
    );
    if r.0 == 0 {
        return Err(format!("WM_SETTEXT failed err={}", GetLastError().0));
    }
    thread::sleep(Duration::from_millis(120));
    keybd_event(VK_RETURN.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
    keybd_event(VK_RETURN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    thread::sleep(Duration::from_millis(450));
    Ok(format!("edit=0x{:X} settext=1", edit.0 as usize))
}

unsafe fn work_area(hwnd: HWND) -> RECT {
    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(mon, &mut mi).as_bool() {
        return mi.rcWork;
    }
    RECT {
        left: 0,
        top: 0,
        right: GetSystemMetrics(SM_CXSCREEN),
        bottom: GetSystemMetrics(SM_CYSCREEN),
    }
}

fn clamp(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

struct AppState {
    settings: Settings,
    panel: HWND,
    list: HWND,
    status: HWND,
    path_label: HWND,
    btn_jump: HWND,
    btn_term: HWND,
    btn_refresh: HWND,
    btn_close: HWND,
    btn_font: HWND,
    reply: HWND,
    watched: HWND,
    dismissed_dialog: HWND,
    pending: HWND,
    pending_ticks: u32,
    refresh_ticks: u32,
    hotkeys: bool,
    auto_panel: bool,
    tray_added: bool,
    tray_icon: HICON,
    icon_green: HICON,
    icon_red: HICON,
    arke_ok: Option<bool>,
    tray_tick: u32,
    entries: Vec<Pane>,
    last_sig: String,
    last_rect: RECT,
    hook: HWINEVENTHOOK,
    exiting: bool,
    font: HFONT,
    font_owned: bool,
    palette: Palette,
    theme_dark: bool,
    theme_initialized: bool,
    applying_theme: bool,
    bg_brush: HBRUSH,
    list_brush: HBRUSH,
}

impl AppState {
    fn new(settings: Settings) -> AppState {
        let auto = settings.auto_panel;
        AppState {
            settings,
            panel: HWND(null_mut()),
            list: HWND(null_mut()),
            status: HWND(null_mut()),
            path_label: HWND(null_mut()),
            btn_jump: HWND(null_mut()),
            btn_term: HWND(null_mut()),
            btn_refresh: HWND(null_mut()),
            btn_close: HWND(null_mut()),
            btn_font: HWND(null_mut()),
            reply: HWND(null_mut()),
            watched: HWND(null_mut()),
            dismissed_dialog: HWND(null_mut()),
            pending: HWND(null_mut()),
            pending_ticks: 0,
            refresh_ticks: 0,
            hotkeys: false,
            auto_panel: auto,
            tray_added: false,
            tray_icon: HICON(null_mut()),
            icon_green: HICON(null_mut()),
            icon_red: HICON(null_mut()),
            arke_ok: None,
            tray_tick: 0,
            entries: Vec::new(),
            last_sig: String::new(),
            last_rect: RECT::default(),
            hook: HWINEVENTHOOK(null_mut()),
            exiting: false,
            font: HFONT(null_mut()),
            font_owned: false,
            palette: Palette::for_mode(false),
            theme_dark: false,
            theme_initialized: false,
            applying_theme: false,
            bg_brush: HBRUSH(null_mut()),
            list_brush: HBRUSH(null_mut()),
        }
    }
}

unsafe fn set_text(hwnd: HWND, text: &str) {
    if hwnd.0.is_null() {
        return;
    }
    let w = wide(text);
    let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
}

unsafe fn create_controls(hwnd: HWND) {
    app().panel = hwnd;
    log(&format!("WM_CREATE panel=0x{:X}", hwnd.0 as usize));
    let hinst = match GetModuleHandleW(None) {
        Ok(h) => HINSTANCE(h.0),
        Err(_) => HINSTANCE(null_mut()),
    };
    let list_style = WINDOW_STYLE(
        WS_CHILD.0
            | WS_VISIBLE.0
            | WS_VSCROLL.0
            | WS_HSCROLL.0
            | WS_BORDER.0
            | LBS_NOTIFY as u32
            | LBS_NOINTEGRALHEIGHT as u32
            | LBS_OWNERDRAWFIXED as u32
            | LBS_HASSTRINGS as u32,
    );
    let list = match CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("LISTBOX"),
        w!(""),
        list_style,
        0,
        0,
        0,
        0,
        Some(hwnd),
        Some(HMENU(ID_LIST as *mut c_void)),
        Some(hinst),
        None,
    ) {
        Ok(h) => h,
        Err(e) => {
            log(&format!("listbox create failed: {}", e));
            HWND(null_mut())
        }
    };
    log(&format!("listbox=0x{:X}", list.0 as usize));

    let child = WS_CHILD | WS_VISIBLE;
    let status = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("STATIC"),
        w!(""),
        child,
        0,
        0,
        0,
        0,
        Some(hwnd),
        Some(HMENU(ID_STATUS as *mut c_void)),
        Some(hinst),
        None,
    )
    .unwrap_or(HWND(null_mut()));

    let path_label = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("STATIC"),
        w!(""),
        child,
        0,
        0,
        0,
        0,
        Some(hwnd),
        Some(HMENU(ID_PATH as *mut c_void)),
        Some(hinst),
        None,
    )
    .unwrap_or(HWND(null_mut()));

    let btn_style = WINDOW_STYLE(
        WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | BS_OWNERDRAW as u32,
    );
    let btn_jump = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        w!("跳转"),
        btn_style,
        0,
        0,
        0,
        0,
        Some(hwnd),
        Some(HMENU(ID_JUMP as *mut c_void)),
        Some(hinst),
        None,
    )
    .unwrap_or(HWND(null_mut()));
    let btn_term = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        w!("终端在此处"),
        btn_style,
        0,
        0,
        0,
        0,
        Some(hwnd),
        Some(HMENU(ID_TERMINAL as *mut c_void)),
        Some(hinst),
        None,
    )
    .unwrap_or(HWND(null_mut()));
    let btn_refresh = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        w!("刷新"),
        btn_style,
        0,
        0,
        0,
        0,
        Some(hwnd),
        Some(HMENU(ID_REFRESH as *mut c_void)),
        Some(hinst),
        None,
    )
    .unwrap_or(HWND(null_mut()));
    let btn_close = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        w!("关闭"),
        btn_style,
        0,
        0,
        0,
        0,
        Some(hwnd),
        Some(HMENU(ID_CLOSE as *mut c_void)),
        Some(hinst),
        None,
    )
    .unwrap_or(HWND(null_mut()));

    let btn_font = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        w!("字体"),
        btn_style,
        0,
        0,
        0,
        0,
        Some(hwnd),
        Some(HMENU(ID_FONT as *mut c_void)),
        Some(hinst),
        None,
    )
    .unwrap_or(HWND(null_mut()));

    let st = app();
    st.list = list;
    st.status = status;
    st.path_label = path_label;
    st.btn_jump = btn_jump;
    st.btn_term = btn_term;
    st.btn_refresh = btn_refresh;
    st.btn_close = btn_close;
    st.btn_font = btn_font;
    apply_font(st);
}

/// Apply the effective theme (palette, brushes, title bar, control themes).
/// Re-applies only when the resolved dark/light state changes or on first call.
unsafe fn apply_theme(st: &mut AppState, system_dark: bool, reason: &str) {
    let mode = st.settings.theme;
    let dark = resolve_dark(mode, system_dark);
    if st.theme_initialized && st.theme_dark == dark {
        return;
    }
    st.applying_theme = true;
    st.theme_dark = dark;
    st.theme_initialized = true;
    st.palette = Palette::for_mode(dark);

    // Menus and common dialogs: auto follows the system, light/dark force the mode.
    set_preferred_app_mode(mode);
    flush_menu_themes();

    // Keep control themes (scroll bars, menu look) in sync; DarkMode_Explorer is an
    // undocumented uxtheme theme name that only exists on Windows 10 1809+.
    let sub_app = if dark {
        w!("DarkMode_Explorer")
    } else {
        PCWSTR::null()
    };
    let _ = SetWindowTheme(st.panel, sub_app, PCWSTR::null());
    let _ = SetWindowTheme(st.list, sub_app, PCWSTR::null());
    for button in [
        st.btn_jump,
        st.btn_term,
        st.btn_font,
        st.btn_refresh,
        st.btn_close,
    ] {
        let _ = SetWindowTheme(button, sub_app, PCWSTR::null());
    }

    set_dark_titlebar(st.panel, dark);

    let new_bg = CreateSolidBrush(st.palette.panel_bg);
    if !new_bg.0.is_null() {
        let old = st.bg_brush;
        st.bg_brush = new_bg;
        if !old.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(old.0));
        }
    }
    let new_list = CreateSolidBrush(st.palette.list_bg);
    if !new_list.0.is_null() {
        let old = st.list_brush;
        st.list_brush = new_list;
        if !old.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(old.0));
        }
    }

    st.applying_theme = false;
    let panel = st.panel;
    if !panel.0.is_null() {
        let _ = InvalidateRect(Some(panel), None, true);
        let _ = RedrawWindow(
            Some(panel),
            None,
            None,
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW | RDW_FRAME,
        );
    }
    log(&format!(
        "theme: {} (mode={} system={} reason={})",
        if dark { "dark" } else { "light" },
        mode.as_str(),
        if system_dark { "dark" } else { "light" },
        reason
    ));
}

/// Re-read the system app theme and apply it when it resolves differently.
unsafe fn sync_theme(reason: &str) {
    let system_dark = system_uses_dark();
    let st = app();
    apply_theme(st, system_dark, reason);
}

/// Row height for the owner-drawn list box based on its current font.
unsafe fn list_item_height(list: HWND) -> i32 {
    let hdc = GetDC(Some(list));
    if hdc.0.is_null() {
        return 22;
    }
    let font = HFONT(
        SendMessageW(list, WM_GETFONT, Some(WPARAM(0)), Some(LPARAM(0))).0 as *mut c_void,
    );
    let old = if !font.0.is_null() {
        SelectObject(hdc, HGDIOBJ(font.0))
    } else {
        HGDIOBJ(null_mut())
    };
    let mut tm = TEXTMETRICW::default();
    let height = if GetTextMetricsW(hdc, &mut tm).as_bool() {
        tm.tmHeight + 8
    } else {
        22
    };
    if !old.0.is_null() {
        SelectObject(hdc, old);
    }
    ReleaseDC(Some(list), hdc);
    height.max(18)
}

unsafe fn update_list_item_height(st: &AppState) {
    if !st.list.0.is_null() {
        let height = list_item_height(st.list);
        let _ = SendMessageW(
            st.list,
            LB_SETITEMHEIGHT,
            Some(WPARAM(0)),
            Some(LPARAM(height as isize)),
        );
    }
}

unsafe fn draw_button_item(dis: &DRAWITEMSTRUCT) {
    let pal = app().palette;
    let hdc = dis.hDC;
    let pressed = dis.itemState.0 & ODS_SELECTED.0 != 0;
    let disabled = dis.itemState.0 & ODS_DISABLED.0 != 0;
    let focused = dis.itemState.0 & ODS_FOCUS.0 != 0;

    fill_rect_color(hdc, &dis.rcItem, if pressed { pal.btn_pressed } else { pal.btn_bg });
    let border = if focused { pal.focus } else { pal.btn_border };
    frame_rect_color(hdc, &dis.rcItem, border);

    let mut buf = [0u16; 128];
    let n = GetWindowTextW(dis.hwndItem, &mut buf);
    let mut text: Vec<u16> = if n > 0 {
        buf[..n as usize].to_vec()
    } else {
        Vec::new()
    };
    if text.is_empty() {
        return;
    }
    let mut rc = dis.rcItem;
    if pressed {
        rc.left += 1;
        rc.top += 1;
    }
    let _ = SetBkMode(hdc, TRANSPARENT);
    SetTextColor(
        hdc,
        if disabled {
            pal.btn_disabled_text
        } else {
            pal.btn_text
        },
    );
    DrawTextW(
        hdc,
        &mut text,
        &mut rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
}

unsafe fn draw_list_item(dis: &DRAWITEMSTRUCT) {
    let pal = app().palette;
    let hdc = dis.hDC;
    let selected = dis.itemState.0 & ODS_SELECTED.0 != 0;
    let focused = dis.itemState.0 & ODS_FOCUS.0 != 0;
    let bg = if selected {
        pal.list_sel_bg
    } else {
        pal.list_bg
    };
    fill_rect_color(hdc, &dis.rcItem, bg);
    if dis.itemID == u32::MAX {
        return;
    }
    let fg = if selected {
        pal.list_sel_text
    } else {
        pal.list_text
    };
    // LBS_HASSTRINGS: read the item text back from the list box. itemData may be
    // null for items added with LB_ADDSTRING, so it is not used.
    let len = SendMessageW(
        dis.hwndItem,
        LB_GETTEXTLEN,
        Some(WPARAM(dis.itemID as usize)),
        Some(LPARAM(0)),
    )
    .0;
    if len > 0 {
        let mut buf = vec![0u16; len as usize + 1];
        let n = SendMessageW(
            dis.hwndItem,
            LB_GETTEXT,
            Some(WPARAM(dis.itemID as usize)),
            Some(LPARAM(buf.as_mut_ptr() as isize)),
        )
        .0;
        if n > 0 {
            let mut text: Vec<u16> = buf[..n as usize].to_vec();
            let mut rc = dis.rcItem;
            rc.left += 8;
            rc.right -= 4;
            let _ = SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, fg);
            DrawTextW(
                hdc,
                &mut text,
                &mut rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }
    if focused {
        let _ = DrawFocusRect(hdc, &dis.rcItem);
    }
}

unsafe fn layout(hwnd: HWND) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() {
        return;
    }
    let pad = 8;
    let btn_h = 30;
    let path_h = 20;
    let status_h = 20;
    let bottom = rc.bottom - pad;
    let buttons_y = bottom - btn_h;
    let path_y = buttons_y - 4 - path_h;
    let status_y = path_y - 4 - status_h;
    let list_h = status_y - 4 - pad;
    let list_h = if list_h < 40 { 40 } else { list_h };

    let st = app();
    let _ = MoveWindow(st.list, pad, pad, rc.right - pad * 2, list_h, true);
    let _ = MoveWindow(st.status, pad, status_y, rc.right - pad * 2, status_h, true);
    let _ = MoveWindow(st.path_label, pad, path_y, rc.right - pad * 2, path_h, true);

    let close_w = 64;
    let refresh_w = 64;
    let font_w = 64;
    let term_w = 110;
    let jump_w = 64;
    let gap = 6;
    let close_x = rc.right - pad - close_w;
    let refresh_x = close_x - gap - refresh_w;
    let font_x = refresh_x - gap - font_w;
    let term_x = font_x - gap - term_w;
    let jump_x = term_x - gap - jump_w;
    let _ = MoveWindow(st.btn_close, close_x, buttons_y, close_w, btn_h, true);
    let _ = MoveWindow(st.btn_refresh, refresh_x, buttons_y, refresh_w, btn_h, true);
    let _ = MoveWindow(st.btn_font, font_x, buttons_y, font_w, btn_h, true);
    let _ = MoveWindow(st.btn_term, term_x, buttons_y, term_w, btn_h, true);
    let _ = MoveWindow(st.btn_jump, jump_x, buttons_y, jump_w, btn_h, true);
}

unsafe fn update_path_label(st: &mut AppState) {
    let sel = SendMessageW(st.list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
    let text = if sel >= 0 {
        st.entries
            .get(sel as usize)
            .map(|p| p.path.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    set_text(st.path_label, &text);
}

unsafe fn update_snapshot(st: &mut AppState, snap: Snapshot) {
    let folders: Vec<Pane> = snap
        .panes
        .iter()
        .filter(|p| p.is_folder())
        .cloned()
        .collect();
    let mut sig = String::new();
    sig.push_str(&format!("{}|", st.watched.0 as usize));
    for p in &folders {
        sig.push_str(&p.path);
        sig.push_str(if p.is_current() { "1|" } else { "0|" });
    }
    if sig == st.last_sig {
        return;
    }
    st.last_sig = sig;
    st.entries = folders;
    log(&format!(
        "update_snapshot folders={} list=0x{:X} watched=0x{:X}",
        st.entries.len(),
        st.list.0 as usize,
        st.watched.0 as usize
    ));

    let _ = SendMessageW(st.list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
    let mut active_idx: i32 = -1;
    for (i, p) in st.entries.iter().enumerate() {
        let w = wide(&p.display());
        let add = SendMessageW(
            st.list,
            LB_ADDSTRING,
            Some(WPARAM(0)),
            Some(LPARAM(w.as_ptr() as isize)),
        );
        if i == 0 {
            log(&format!("LB_ADDSTRING ret={}", add.0));
        }
        if p.is_current() {
            active_idx = i as i32;
        }
    }

    let has = !st.entries.is_empty();
    if !has {
        let w = wide("未发现 Arke 文件夹（Arke 未运行，或当前只有主页/搜索/回收站）");
        let _ = SendMessageW(
            st.list,
            LB_ADDSTRING,
            Some(WPARAM(0)),
            Some(LPARAM(w.as_ptr() as isize)),
        );
        let _ = EnableWindow(st.btn_jump, false);
        let _ = EnableWindow(st.btn_term, false);
        let status_text = if let Some(err) = &snap.error {
            format!("Arke: {}", err)
        } else {
            "Arke: 无可用文件夹".to_string()
        };
        set_text(st.status, &status_text);
    } else {
        let can_jump = !st.watched.0.is_null();
        let _ = EnableWindow(st.btn_jump, can_jump);
        let _ = EnableWindow(st.btn_term, true);
        let sel = if active_idx >= 0 { active_idx } else { 0 };
        let _ = SendMessageW(
            st.list,
            LB_SETCURSEL,
            Some(WPARAM(sel as usize)),
            Some(LPARAM(0)),
        );
        set_text(
            st.status,
            &format!(
                "Arke: {} 个窗口 / {} 个文件夹",
                snap.windows,
                st.entries.len()
            ),
        );
    }
    update_path_label(st);
}

unsafe fn selected_pane(st: &AppState) -> Option<Pane> {
    let sel = SendMessageW(st.list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
    if sel < 0 {
        return None;
    }
    st.entries.get(sel as usize).cloned()
}

unsafe fn set_status(text: &str) {
    let status = app().status;
    set_text(status, text);
}

unsafe fn hide_panel() {
    let panel = app().panel;
    if !panel.0.is_null() {
        let _ = ShowWindow(panel, SW_HIDE);
    }
}

/// Hide the panel on an explicit user close/toggle action and remember the
/// currently watched file dialog so returning foreground focus to that dialog
/// does not immediately auto-show the panel again.
unsafe fn dismiss_panel() {
    let watched = app().watched;
    if !watched.0.is_null() {
        app().dismissed_dialog = watched;
    }
    hide_panel();
}

fn should_auto_show_panel(auto_panel: bool, dialog: HWND, dismissed_dialog: HWND) -> bool {
    auto_panel && (dismissed_dialog.0.is_null() || dismissed_dialog != dialog)
}

unsafe fn position_and_show(panel: HWND, dialog: HWND, width: i32, height: i32) {
    log(&format!(
        "position_and_show panel=0x{:X} dialog=0x{:X}",
        panel.0 as usize, dialog.0 as usize
    ));
    let mut r = RECT::default();
    if GetWindowRect(dialog, &mut r).is_err() {
        return;
    }
    let wa = work_area(dialog);
    let w = clamp(width, 360, (wa.right - wa.left - 16).max(360));
    let h = clamp(height, 180, (wa.bottom - wa.top - 16).max(180));
    let mut x = r.left;
    if x + w > wa.right {
        x = wa.right - w;
    }
    if x < wa.left {
        x = wa.left;
    }
    let mut y = r.bottom + 6;
    if y + h > wa.bottom {
        let above = r.top - h - 6;
        if above >= wa.top {
            y = above;
        } else {
            y = clamp(r.bottom - h - 44, wa.top + 8, wa.bottom - h - 8);
            let mut nx = r.right - w - 12;
            if nx < wa.left + 8 {
                nx = wa.left + 8;
            }
            if nx + w > wa.right - 8 {
                nx = wa.right - w - 8;
            }
            x = nx;
        }
    }
    if y < wa.top {
        y = wa.top;
    }
    let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
    let _ = SetWindowPos(
        panel,
        Some(HWND_TOPMOST),
        x,
        y,
        w,
        h,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    app().last_rect = r;
}

unsafe fn show_panel_for_dialog_with_snapshot(dialog: HWND, snap: Snapshot) {
    log(&format!(
        "show_panel_for_dialog folders={} panel=0x{:X}",
        snap.panes.iter().filter(|p| p.is_folder()).count(),
        app().panel.0 as usize
    ));
    let st = app();
    st.watched = dialog;
    st.dismissed_dialog = HWND(null_mut());
    update_snapshot(st, snap);
    let (w, h) = (st.settings.panel_width, st.settings.panel_height);
    position_and_show(st.panel, dialog, w, h);
}

unsafe fn show_panel_for_dialog(dialog: HWND) {
    let snap = get_state(true);
    show_panel_for_dialog_with_snapshot(dialog, snap);
}

unsafe fn show_standalone() {
    let snap = get_state(true);
    let st = app();
    st.watched = HWND(null_mut());
    update_snapshot(st, snap);
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let wa = work_area(st.panel);
    let w = clamp(
        st.settings.panel_width,
        360,
        (wa.right - wa.left - 16).max(360),
    );
    let h = clamp(
        st.settings.panel_height,
        180,
        (wa.bottom - wa.top - 16).max(180),
    );
    let mut x = pt.x - w / 2;
    if x + w > wa.right {
        x = wa.right - w;
    }
    if x < wa.left {
        x = wa.left;
    }
    let mut y = pt.y + 16;
    if y + h > wa.bottom {
        y = wa.bottom - h;
    }
    if y < wa.top {
        y = wa.top;
    }
    let _ = ShowWindow(st.panel, SW_SHOWNOACTIVATE);
    let _ = SetWindowPos(
        st.panel,
        Some(HWND_TOPMOST),
        x,
        y,
        w,
        h,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
}

unsafe fn jump_to_pane(pane: &Pane) {
    if !pane.is_folder() {
        return;
    }
    let mut dialog = app().watched;
    if !is_file_dialog(dialog) {
        dialog = GetForegroundWindow();
    }
    if !is_file_dialog(dialog) {
        set_status("当前前台不是标准文件对话框");
        log(&format!("jump skipped: no dialog, path={}", pane.path));
        return;
    }
    set_status(&format!("跳转中: {}", pane.path));
    match jump_dialog(dialog, &pane.path) {
        Ok(detail) => {
            log(&format!("jump path={} ok detail={}", pane.path, detail));
            set_status(&format!("已跳转: {}", pane.path));
        }
        Err(e) => {
            log(&format!("jump path={} failed: {}", pane.path, e));
            set_status(&format!("跳转失败: {}", e));
        }
    }
    let _ = SetForegroundWindow(dialog);
}

unsafe fn run_custom_terminal(template: &str, path: &str) -> bool {
    match expand_terminal_args(template, path) {
        Some(args) => {
            let mut command = Command::new(&args[0]);
            command.args(&args[1..]);
            match command.spawn() {
                Ok(_) => {
                    log(&format!("terminal custom: {} path={}", args[0], path));
                    true
                }
                Err(e) => {
                    log(&format!("terminal custom failed: {} err={}", args[0], e));
                    false
                }
            }
        }
        None => {
            log("terminal custom failed: empty or invalid command line");
            false
        }
    }
}

unsafe fn open_terminal(path: &str) {
    if path.is_empty() {
        return;
    }

    let template = app().settings.terminal_command.trim().to_string();
    if !template.is_empty() && run_custom_terminal(&template, path) {
        return;
    }

    match Command::new("wt.exe").arg("-d").arg(path).spawn() {
        Ok(_) => {
            log(&format!("terminal wt: {}", path));
            return;
        }
        Err(e) => log(&format!("wt failed: {}", e)),
    }
    let ps = format!(
        "-NoExit -Command \"Set-Location -LiteralPath '{}'\"",
        path.replace('\'', "''")
    );
    if Command::new("powershell.exe").arg(ps).spawn().is_ok() {
        log(&format!("terminal powershell: {}", path));
        return;
    }
    let _ = Command::new("cmd.exe")
        .arg("/K")
        .arg(format!("cd /d \"{}\"", path))
        .spawn();
    log(&format!("terminal cmd: {}", path));
}

unsafe fn jump_selected() {
    let pane = {
        let st = app();
        selected_pane(st)
    };
    if let Some(p) = pane {
        jump_to_pane(&p);
    } else {
        set_status("请先选择一个文件夹");
    }
}

unsafe fn terminal_selected() {
    let pane = {
        let st = app();
        selected_pane(st)
    };
    let pane = match pane {
        Some(p) => Some(p),
        None => {
            let snap = get_state(true);
            snap.active_folder().cloned()
        }
    };
    if let Some(p) = pane {
        open_terminal(&p.path);
    } else {
        set_status("没有可用的 Arke 文件夹");
    }
}

unsafe fn refresh_panel() {
    let snap = get_state(true);
    let st = app();
    update_snapshot(st, snap);
}

unsafe fn jump_active() {
    let snap = get_state(true);
    match snap.active_folder() {
        Some(p) => {
            let pane = p.clone();
            jump_to_pane(&pane);
        }
        None => {
            show_panel();
            set_status("Arke 活动窗格不是文件夹，请从面板选择");
            log("jump active: no active folder");
        }
    }
}

unsafe fn terminal_active() {
    let snap = get_state(true);
    match snap.active_folder() {
        Some(p) => {
            let path = p.path.clone();
            open_terminal(&path);
        }
        None => set_status("没有可用的 Arke 文件夹"),
    }
}

unsafe fn show_panel() {
    let mut dialog = app().watched;
    if !is_file_dialog(dialog) {
        let fg = GetForegroundWindow();
        if is_file_dialog(fg) {
            activate_dialog(fg);
            dialog = fg;
        }
    }
    if is_file_dialog(dialog) {
        show_panel_for_dialog(dialog);
    } else {
        show_standalone();
    }
}

unsafe fn toggle_panel() {
    let panel = app().panel;
    if IsWindowVisible(panel).as_bool() {
        dismiss_panel();
    } else {
        show_panel();
    }
}

unsafe fn register_hotkeys() {
    if app().hotkeys {
        return;
    }
    let panel = app().panel;
    let mut ok = true;
    if RegisterHotKey(
        Some(panel),
        HOTKEY_JUMP,
        MOD_CONTROL | MOD_NOREPEAT,
        VK_G.0 as u32,
    )
    .is_err()
    {
        ok = false;
        log("Ctrl+G unavailable");
    }
    if RegisterHotKey(
        Some(panel),
        HOTKEY_PANEL,
        MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
        VK_G.0 as u32,
    )
    .is_err()
    {
        ok = false;
        log("Ctrl+Shift+G unavailable");
    }
    if RegisterHotKey(
        Some(panel),
        HOTKEY_TERMINAL,
        MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
        VK_T.0 as u32,
    )
    .is_err()
    {
        ok = false;
        log("Ctrl+Alt+T unavailable");
    }
    if RegisterHotKey(
        Some(panel),
        HOTKEY_EXIT,
        MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
        VK_Q.0 as u32,
    )
    .is_err()
    {
        ok = false;
        log("Ctrl+Alt+Q unavailable");
    }
    app().hotkeys = true;
    if ok {
        log("hotkeys registered");
    }
}

unsafe fn unregister_hotkeys() {
    if !app().hotkeys {
        return;
    }
    let panel = app().panel;
    let _ = UnregisterHotKey(Some(panel), HOTKEY_JUMP);
    let _ = UnregisterHotKey(Some(panel), HOTKEY_PANEL);
    let _ = UnregisterHotKey(Some(panel), HOTKEY_TERMINAL);
    let _ = UnregisterHotKey(Some(panel), HOTKEY_EXIT);
    app().hotkeys = false;
    log("hotkeys unregistered");
}

unsafe fn activate_dialog(dialog: HWND) {
    let (auto, dismissed) = {
        let st = app();
        st.watched = dialog;
        if st.dismissed_dialog != dialog {
            st.dismissed_dialog = HWND(null_mut());
        }
        st.pending = HWND(null_mut());
        st.pending_ticks = 0;
        (st.auto_panel, st.dismissed_dialog)
    };
    register_hotkeys();
    log(&format!("file dialog 0x{:X}", dialog.0 as usize));
    if !should_auto_show_panel(auto, dialog, dismissed) {
        return;
    }
    let snap = get_state(arke_process_running());
    log(&format!(
        "activate_dialog snap_folders={} windows={}",
        snap.panes.iter().filter(|p| p.is_folder()).count(),
        snap.windows
    ));
    if snap.has_folders() {
        show_panel_for_dialog_with_snapshot(dialog, snap);
    } else {
        hide_panel();
    }
}

unsafe fn clear_dialog() {
    {
        let st = app();
        st.watched = HWND(null_mut());
        st.dismissed_dialog = HWND(null_mut());
        st.pending = HWND(null_mut());
        st.pending_ticks = 0;
    }
    unregister_hotkeys();
    hide_panel();
}

unsafe fn handle_hotkey(id: i32) {
    match id {
        HOTKEY_JUMP => jump_active(),
        HOTKEY_PANEL => toggle_panel(),
        HOTKEY_TERMINAL => terminal_active(),
        HOTKEY_EXIT => exit_app(),
        _ => {}
    }
}

unsafe fn on_command(wparam: usize) {
    let id = (wparam & 0xFFFF) as i32;
    let code = ((wparam >> 16) & 0xFFFF) as u32;
    if id == ID_LIST {
        if code == LBN_DBLCLK {
            jump_selected();
        } else if code == LBN_SELCHANGE {
            let st = app();
            update_path_label(st);
        }
        return;
    }
    match id {
        ID_JUMP => jump_selected(),
        ID_TERMINAL => terminal_selected(),
        ID_REFRESH => refresh_panel(),
        ID_CLOSE => dismiss_panel(),
        ID_FONT => choose_font(),
        _ => {}
    }
}

unsafe fn on_timer() {
    app().tray_tick += 1;
    if app().tray_tick >= TRAY_POLL_TICKS {
        app().tray_tick = 0;
        refresh_tray_status();
        // Fallback for missed WM_SETTINGCHANGE broadcasts: re-check system theme.
        sync_theme("poll");
    }

    let pending = app().pending;
    if !pending.0.is_null() {
        app().pending_ticks += 1;
        if is_file_dialog(pending) {
            activate_dialog(pending);
        } else if app().pending_ticks > 6 {
            app().pending = HWND(null_mut());
            app().pending_ticks = 0;
        }
    }

    let watched = app().watched;
    if !watched.0.is_null() && !IsWindow(Some(watched)).as_bool() {
        clear_dialog();
        return;
    }

    let panel = app().panel;
    if !IsWindowVisible(panel).as_bool() {
        return;
    }

    if is_file_dialog(watched) {
        let mut r = RECT::default();
        if GetWindowRect(watched, &mut r).is_ok() {
            let last = app().last_rect;
            if r.left != last.left
                || r.top != last.top
                || r.right != last.right
                || r.bottom != last.bottom
            {
                let (w, h) = {
                    let st = app();
                    (st.settings.panel_width, st.settings.panel_height)
                };
                position_and_show(panel, watched, w, h);
            }
        }
    }

    app().refresh_ticks += 1;
    if app().refresh_ticks >= 3 {
        app().refresh_ticks = 0;
        if is_file_dialog(watched) {
            if let Some(json) = ask_copy_data() {
                let snap = parse_state(&json);
                let st = app();
                update_snapshot(st, snap);
            } else if !arke_process_running() {
                let st = app();
                update_snapshot(st, Snapshot::default());
            }
        } else {
            let snap = get_state(arke_process_running());
            let st = app();
            update_snapshot(st, snap);
        }
    }
}

unsafe fn on_foreground(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let self_pid = GetCurrentProcessId();
    let panel = app().panel;
    if pid == self_pid && hwnd != panel {
        return;
    }

    if is_file_dialog(hwnd) {
        activate_dialog(hwnd);
        return;
    }

    if !panel.0.is_null() && hwnd == panel {
        return;
    }

    let watched = app().watched;
    if !watched.0.is_null() {
        let mut wpid = 0u32;
        GetWindowThreadProcessId(watched, Some(&mut wpid));
        if pid == wpid {
            return;
        }
        clear_dialog();
    } else if IsWindowVisible(panel).as_bool() {
        hide_panel();
    }

    if class_name(hwnd) == "#32770" {
        let st = app();
        st.pending = hwnd;
        st.pending_ticks = 0;
    }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event == EVENT_SYSTEM_FOREGROUND {
        on_foreground(hwnd);
    }
}

fn tray_tip_text(ok: bool) -> String {
    format!(
        "{}\nArke 状态: {}",
        TRAY_TIP,
        if ok { "已识别" } else { "无法识别" }
    )
}

unsafe fn fill_tip(nid: &mut NOTIFYICONDATAW, text: &str) {
    let w = wide(text);
    for (i, c) in w.iter().take(127).enumerate() {
        nid.szTip[i] = *c;
    }
}

/// Build a square tray icon with a 32 bpp alpha bitmap: transparent margin,
/// 1-2 px darker edge, solid fill.
unsafe fn make_indicator_icon(size: i32, fill: [u8; 3], edge: [u8; 3]) -> HICON {
    let s = size.max(8);
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = s;
    bmi.bmiHeader.biHeight = -s; // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;
    let mut bits: *mut c_void = null_mut();
    let color = match CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
        Ok(b) => b,
        Err(_) => return HICON(null_mut()),
    };
    if bits.is_null() {
        let _ = DeleteObject(HGDIOBJ(color.0));
        return HICON(null_mut());
    }
    let margin = if s >= 24 { 2 } else { 1 };
    let border = if s >= 24 { 2 } else { 1 };
    let px = bits as *mut u8;
    for y in 0..s {
        for x in 0..s {
            if x < margin || x >= s - margin || y < margin || y >= s - margin {
                continue; // stays transparent (alpha 0)
            }
            let on_edge = x < margin + border
                || x >= s - margin - border
                || y < margin + border
                || y >= s - margin - border;
            let c = if on_edge { edge } else { fill };
            let off = ((y * s + x) * 4) as usize;
            *px.add(off) = c[2]; // B
            *px.add(off + 1) = c[1]; // G
            *px.add(off + 2) = c[0]; // R
            *px.add(off + 3) = 255; // A
        }
    }
    let mask_stride = ((s as usize + 15) / 16) * 2;
    let mask_bits = vec![0u8; mask_stride * s as usize];
    let mask = CreateBitmap(s, s, 1, 1, Some(mask_bits.as_ptr() as *const c_void));
    let info = ICONINFO {
        fIcon: BOOL(1),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: color,
    };
    let icon = CreateIconIndirect(&info).unwrap_or(HICON(null_mut()));
    if !mask.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(mask.0));
    }
    let _ = DeleteObject(HGDIOBJ(color.0));
    icon
}

unsafe fn ensure_tray_icons() {
    let st = app();
    if !st.icon_green.0.is_null() && !st.icon_red.0.is_null() {
        return;
    }
    let size = GetSystemMetrics(SM_CXSMICON).max(16);
    if st.icon_green.0.is_null() {
        st.icon_green = make_indicator_icon(size, ICON_GREEN_FILL, ICON_GREEN_EDGE);
    }
    if st.icon_red.0.is_null() {
        st.icon_red = make_indicator_icon(size, ICON_RED_FILL, ICON_RED_EDGE);
    }
    log(&format!(
        "tray icons created size={} green=0x{:X} red=0x{:X}",
        size, st.icon_green.0 as usize, st.icon_red.0 as usize
    ));
}

/// NIM_MODIFY carrying the icon, tip and NIF_SHOWTIP. With NOTIFYICON_VERSION_4
/// the shell does not show the standard hover tooltip until NIF_SHOWTIP is sent.
unsafe fn apply_tray(nid: &mut NOTIFYICONDATAW, icon: HICON, tip: &str) {
    nid.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    nid.hIcon = icon;
    nid.szTip = [0; 128];
    fill_tip(nid, tip);
    let _ = Shell_NotifyIconW(NIM_MODIFY, nid);
}

unsafe fn add_tray(hwnd: HWND) {
    ensure_tray_icons();
    let ok = poll_arke_state();
    let icon = if ok {
        app().icon_green
    } else {
        app().icon_red
    };
    app().arke_ok = Some(ok);
    app().tray_icon = icon;
    let tip_text = tray_tip_text(ok);

    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    fill_tip(&mut nid, &tip_text);
    log(&format!(
        "tray tip: {} (status={})",
        TRAY_TIP,
        if ok { "green" } else { "red" }
    ));
    let ok_add = Shell_NotifyIconW(NIM_ADD, &nid);
    if ok_add.as_bool() {
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
        app().tray_added = true;
        apply_tray(&mut nid, icon, &tip_text);
        log("tray icon added");
    } else {
        log("Shell_NotifyIcon NIM_ADD failed");
    }
}

unsafe fn update_tray_status(ok: bool) {
    let st = app();
    if !st.tray_added || st.arke_ok == Some(ok) {
        return;
    }
    let icon = if ok { st.icon_green } else { st.icon_red };
    if icon.0.is_null() {
        return;
    }
    st.arke_ok = Some(ok);
    st.tray_icon = icon;
    let tip_text = tray_tip_text(ok);
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = st.panel;
    nid.uID = 1;
    nid.uCallbackMessage = WM_TRAY;
    apply_tray(&mut nid, icon, &tip_text);
    log(&format!(
        "tray status: {}",
        if ok { "green (arke recognized)" } else { "red (unrecognized)" }
    ));
}

unsafe fn refresh_tray_status() {
    let ok = poll_arke_state();
    update_tray_status(ok);
}

unsafe fn delete_tray() {
    let st = app();
    if st.tray_added {
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = st.panel;
        nid.uID = 1;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        st.tray_added = false;
    }
    for icon in [st.tray_icon, st.icon_green, st.icon_red] {
        if !icon.0.is_null() {
            let _ = DestroyIcon(icon);
        }
    }
    st.tray_icon = HICON(null_mut());
    st.icon_green = HICON(null_mut());
    st.icon_red = HICON(null_mut());
}

unsafe fn apply_font(st: &mut AppState) {
    let mut new_font = HFONT(null_mut());
    let mut owned = false;

    if !st.settings.font_name.is_empty() && st.settings.font_size > 0 {
        let mut lf = LOGFONTW::default();
        lf.lfHeight = -(st.settings.font_size * 96 / 72);
        lf.lfWeight = st.settings.font_weight;
        lf.lfItalic = if st.settings.font_italic { 1 } else { 0 };
        lf.lfCharSet = FONT_CHARSET(1);
        for (i, c) in st.settings.font_name.encode_utf16().take(31).enumerate() {
            lf.lfFaceName[i] = c;
        }
        new_font = CreateFontIndirectW(&lf);
        if !new_font.0.is_null() {
            owned = true;
        }
    }

    if new_font.0.is_null() {
        let stock = GetStockObject(DEFAULT_GUI_FONT);
        new_font = HFONT(stock.0);
        owned = false;
    }

    let controls = [
        st.panel,
        st.list,
        st.status,
        st.path_label,
        st.btn_jump,
        st.btn_term,
        st.btn_refresh,
        st.btn_close,
        st.btn_font,
    ];
    for hwnd in controls {
        if !hwnd.0.is_null() && !new_font.0.is_null() {
            let _ = SendMessageW(
                hwnd,
                WM_SETFONT,
                Some(WPARAM(new_font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
    }
    update_list_item_height(st);

    let old = st.font;
    let old_owned = st.font_owned;
    st.font = new_font;
    st.font_owned = owned;
    if old_owned && !old.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(old.0));
    }
    log(&format!(
        "font applied name={} size={} weight={} italic={} owned={}",
        st.settings.font_name,
        st.settings.font_size,
        st.settings.font_weight,
        st.settings.font_italic,
        owned
    ));
}

unsafe fn choose_font() {
    let panel = app().panel;
    let was_visible = IsWindowVisible(panel).as_bool();
    let show_owner = !was_visible && !panel.0.is_null();
    if show_owner {
        let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
        log("font dialog owner shown temporarily");
    }
    let mut lf = LOGFONTW::default();
    {
        let st = app();
        if !st.settings.font_name.is_empty() && st.settings.font_size > 0 {
            lf.lfHeight = -(st.settings.font_size * 96 / 72);
            lf.lfWeight = st.settings.font_weight;
            lf.lfItalic = if st.settings.font_italic { 1 } else { 0 };
            lf.lfCharSet = FONT_CHARSET(1);
            for (i, c) in st.settings.font_name.encode_utf16().take(31).enumerate() {
                lf.lfFaceName[i] = c;
            }
        } else {
            let stock = GetStockObject(DEFAULT_GUI_FONT);
            let _ = GetObjectW(
                stock,
                size_of::<LOGFONTW>() as i32,
                Some(&mut lf as *mut _ as *mut c_void),
            );
        }
    }

    let mut cf = CHOOSEFONTW::default();
    cf.lStructSize = size_of::<CHOOSEFONTW>() as u32;
    cf.hwndOwner = panel;
    cf.lpLogFont = &mut lf;
    cf.iPointSize = {
        let st = app();
        if st.settings.font_size > 0 {
            st.settings.font_size * 10
        } else {
            90
        }
    };
    cf.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_EFFECTS | CF_FORCEFONTEXIST;
    cf.nSizeMin = 8;
    cf.nSizeMax = 16;

    log("font dialog opening");
    let chosen = ChooseFontW(&mut cf).as_bool();
    if show_owner {
        let _ = ShowWindow(panel, SW_HIDE);
        log("font dialog owner hidden again");
    }
    if !chosen {
        log("font dialog cancelled");
        return;
    }

    let face = from_wide(&lf.lfFaceName);
    let size = if cf.iPointSize > 0 {
        cf.iPointSize / 10
    } else {
        9
    };
    {
        let st = app();
        st.settings.font_name = face.clone();
        st.settings.font_size = size;
        st.settings.font_weight = lf.lfWeight;
        st.settings.font_italic = lf.lfItalic != 0;
        st.settings.save();
        apply_font(st);
        set_text(
            st.status,
            &format!(
                "字体: {} {}pt",
                st.settings.font_name, st.settings.font_size
            ),
        );
    }
    log(&format!("font chosen {} {}pt", face, size));
}

unsafe fn show_about() {
    let settings = Settings::load();
    let arke = find_arke_exe(&settings).unwrap_or_else(|| "<未找到 arke.exe>".to_string());
    let font = if settings.font_name.is_empty() || settings.font_size <= 0 {
        "系统默认".to_string()
    } else {
        format!("{} {}pt", settings.font_name, settings.font_size)
    };
    let effective_dark = resolve_dark(settings.theme, system_uses_dark());
    let current_theme = if effective_dark { "深色" } else { "浅色" };
    let theme = format!("{}（当前{}）", settings.theme.label(), current_theme);
    let msg = format!(
        "ArkeQuickSwitch v{}\r\nBuild {}\r\n\r\nArke: {}\r\n界面字体: {}\r\n界面主题: {}\r\n日志: {}\r\n\r\nCtrl+G          跳到 Arke 当前文件夹\r\nCtrl+Shift+G    显示/隐藏文件夹面板\r\nCtrl+Alt+T      终端在此处\r\nCtrl+Alt+Q      退出",
        APP_VERSION,
        BUILD_ID,
        arke,
        font,
        theme,
        app_dir().join("arke-quickswitch.log").display()
    );
    let text = wide(&msg);
    let title = wide("关于 ArkeQuickSwitch");
    set_preferred_app_mode(settings.theme);
    flush_menu_themes();
    MessageBoxW(
        None,
        PCWSTR(text.as_ptr()),
        PCWSTR(title.as_ptr()),
        MB_OK | MB_ICONINFORMATION,
    );
}

unsafe fn show_tray_menu() {
    let menu = match CreatePopupMenu() {
        Ok(m) => m,
        Err(_) => return,
    };
    let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW, w!("显示文件夹面板"));
    let auto = app().auto_panel;
    let flags = if auto {
        MF_STRING | MF_CHECKED
    } else {
        MF_STRING
    };
    let _ = AppendMenuW(menu, flags, MENU_AUTO, w!("自动显示文件夹面板"));
    let _ = AppendMenuW(menu, MF_STRING, MENU_FONT, w!("界面字体..."));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, MENU_TERMINAL, w!("终端在此处"));
    let about_text = wide(&format!(
        "关于 / 版本 v{} (build {})",
        APP_VERSION, BUILD_ID
    ));
    let _ = AppendMenuW(menu, MF_STRING, MENU_ABOUT, PCWSTR(about_text.as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("退出"));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let panel = app().panel;
    let _ = SetForegroundWindow(panel);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        None,
        panel,
        None,
    )
    .0 as usize;
    let _ = DestroyMenu(menu);
    let _ = PostMessageW(Some(panel), WM_NULL, WPARAM(0), LPARAM(0));

    log(&format!("tray command={}", cmd));
    match cmd {
        MENU_SHOW => show_panel(),
        MENU_AUTO => {
            let auto = !app().auto_panel;
            app().auto_panel = auto;
            app().settings.auto_panel = auto;
            app().settings.save();
            if !auto {
                hide_panel();
            }
            log(&format!("AutoPanel={}", auto));
        }
        MENU_TERMINAL => terminal_active(),
        MENU_FONT => choose_font(),
        MENU_ABOUT => show_about(),
        MENU_EXIT => exit_app(),
        _ => {}
    }
}

unsafe fn on_tray(event_raw: u32) {
    // NOTIFYICON_VERSION_4 packs the event in LOWORD and the icon id in HIWORD.
    let event = event_raw & 0xFFFF;
    if event == WM_CONTEXTMENU || event == WM_RBUTTONUP {
        show_tray_menu();
    } else if event == WM_LBUTTONDBLCLK {
        show_panel();
    }
}

unsafe fn exit_app() {
    if app().exiting {
        return;
    }
    app().exiting = true;
    let panel = app().panel;
    let _ = KillTimer(Some(panel), 1);
    unregister_hotkeys();
    let hook = app().hook;
    if !hook.0.is_null() {
        let _ = UnhookWinEvent(hook);
        app().hook = HWINEVENTHOOK(null_mut());
    }
    let font = app().font;
    let font_owned = app().font_owned;
    if font_owned && !font.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(font.0));
        app().font = HFONT(null_mut());
        app().font_owned = false;
    }
    delete_tray();
    let st = app();
    for brush in [st.bg_brush, st.list_brush] {
        if !brush.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
    }
    st.bg_brush = HBRUSH(null_mut());
    st.list_brush = HBRUSH(null_mut());
    let _ = DestroyWindow(panel);
    PostQuitMessage(0);
    log("exit");
}

unsafe extern "system" fn panel_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            create_controls(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            layout(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            let st = app();
            if !st.bg_brush.0.is_null() {
                let mut rc = RECT::default();
                if GetClientRect(hwnd, &mut rc).is_ok() {
                    let _ = FillRect(HDC(wparam.0 as *mut c_void), &rc, st.bg_brush);
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => {
            let st = app();
            let hdc = HDC(wparam.0 as *mut c_void);
            let control = HWND(lparam.0 as *mut c_void);
            let is_list = control == st.list;
            let bg = if is_list {
                st.palette.list_bg
            } else {
                st.palette.panel_bg
            };
            SetTextColor(hdc, st.palette.list_text);
            SetBkColor(hdc, bg);
            let brush = if is_list && !st.list_brush.0.is_null() {
                st.list_brush
            } else if !st.bg_brush.0.is_null() {
                st.bg_brush
            } else {
                GetSysColorBrush(COLOR_WINDOW)
            };
            LRESULT(brush.0 as isize)
        }
        WM_MEASUREITEM => {
            let mis = &mut *(lparam.0 as *mut MEASUREITEMSTRUCT);
            if mis.CtlID == ID_LIST as u32 {
                mis.itemHeight = 22;
                mis.itemWidth = 0;
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DRAWITEM => {
            let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
            if dis.CtlID == ID_LIST as u32 {
                draw_list_item(dis);
                LRESULT(1)
            } else if dis.CtlType == ODT_BUTTON {
                draw_button_item(dis);
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_SETTINGCHANGE => {
            if !app().applying_theme {
                sync_theme("settingchange");
            }
            LRESULT(0)
        }
        WM_THEMECHANGED => {
            if !app().applying_theme {
                sync_theme("themechanged");
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            on_command(wparam.0);
            LRESULT(0)
        }
        WM_HOTKEY => {
            handle_hotkey(wparam.0 as i32);
            LRESULT(0)
        }
        WM_TIMER => {
            on_timer();
            LRESULT(0)
        }
        WM_CLOSE => {
            dismiss_panel();
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        x if x == WM_TRAY => {
            on_tray(lparam.0 as u32);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn reply_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_COPYDATA {
        let cds = &*(lparam.0 as *const COPYDATASTRUCT);
        if cds.dwData == ARKE_TAG
            && !cds.lpData.is_null()
            && cds.cbData > 0
            && cds.cbData <= 8 * 1024 * 1024
        {
            let slice = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
            REPLY_BUF = Some(slice.to_vec());
            return LRESULT(1);
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn register_window_class(
    name: PCWSTR,
    proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    background: HBRUSH,
) -> bool {
    let hinst = match GetModuleHandleW(None) {
        Ok(h) => HINSTANCE(h.0),
        Err(_) => HINSTANCE(null_mut()),
    };
    let icon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
    let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon,
        hCursor: cursor,
        hbrBackground: background,
        lpszMenuName: PCWSTR::null(),
        lpszClassName: name,
        hIconSm: icon,
    };
    RegisterClassExW(&wc) != 0
}

fn run_probe(args: &[String]) -> i32 {
    let settings = Settings::load();
    unsafe {
        APP = Some(AppState::new(settings.clone()));
        let _ = register_window_class(w!("ArkeQSReply"), reply_wndproc, HBRUSH(null_mut()));
        let hinst = match GetModuleHandleW(None) {
            Ok(h) => HINSTANCE(h.0),
            Err(_) => HINSTANCE(null_mut()),
        };
        let reply = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("ArkeQSReply"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinst),
            None,
        )
        .unwrap_or(HWND(null_mut()));
        app().reply = reply;
        let snap = get_state(true);
        let mut text = String::new();
        let folders = snap.panes.iter().filter(|p| p.is_folder()).count();
        text.push_str(&format!("windows={}\r\n", snap.windows));
        text.push_str(&format!("panes={}\r\n", snap.panes.len()));
        text.push_str(&format!("folders={}\r\n", folders));
        match snap.active_folder() {
            Some(p) => text.push_str(&format!("active={}\r\n", p.path)),
            None => text.push_str("active=<none>\r\n"),
        }
        if let Some(err) = &snap.error {
            text.push_str(&format!("error={}\r\n", err));
        }
        for p in &snap.panes {
            text.push_str(&format!(
                "{} {} kind={} current={}\r\n",
                if p.is_folder() { "F" } else { "-" },
                p.path,
                p.kind,
                if p.is_current() { 1 } else { 0 }
            ));
        }
        let mut out = app_dir().join("arke-quickswitch-probe.txt");
        for i in 0..args.len() {
            if args[i].eq_ignore_ascii_case("--probe")
                && i + 1 < args.len()
                && !args[i + 1].starts_with("--")
            {
                out = PathBuf::from(&args[i + 1]);
            }
        }
        let _ = fs::write(&out, text);
        log(&format!(
            "probe windows={} panes={} folders={}",
            snap.windows,
            snap.panes.len(),
            folders
        ));
        if folders > 0 {
            0
        } else {
            1
        }
    }
}

fn show_help() {
    unsafe {
        MessageBoxW(
            None,
            w!("Arke 快速切换\r\n\r\nCtrl+G          跳到 Arke 当前文件夹（标准打开/保存对话框）\r\nCtrl+Shift+G    显示/隐藏文件夹面板\r\nCtrl+Alt+T      在 Arke 当前文件夹打开终端\r\nCtrl+Alt+Q      退出\r\n\r\n面板：单击/双击文件夹跳转；\"终端在此处\" 打开终端。\r\n仅支持标准 Windows 对话框；不注入、不联网。"),
            w!("Arke 快速切换"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a.eq_ignore_ascii_case("--probe")) {
        std::process::exit(run_probe(&args));
    }
    if args.iter().any(|a| a.eq_ignore_ascii_case("--version")) {
        let text = format!(
            "ArkeQuickSwitch v{}
Build {}
",
            APP_VERSION, BUILD_ID
        );
        let _ = fs::write(app_dir().join("version.txt"), text);
        log(&format!("version={} build={}", APP_VERSION, BUILD_ID));
        return;
    }
    if args.iter().any(|a| a.eq_ignore_ascii_case("--about")) {
        unsafe {
            show_about();
        }
        return;
    }
    if args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("--help") || a.eq_ignore_ascii_case("-h"))
    {
        show_help();
        return;
    }

    unsafe {
        let _mutex = match CreateMutexW(None, true, w!("Local\\ArkeQuickSwitch.SingleInstance")) {
            Ok(h) => h,
            Err(_) => HANDLE(null_mut()),
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            MessageBoxW(
                None,
                w!("Arke Quick Switch 已在运行（托盘图标）。"),
                w!("Arke 快速切换"),
                MB_OK | MB_ICONINFORMATION,
            );
            return;
        }

        let settings = Settings::load();
        APP = Some(AppState::new(settings));
        log(&format!("start version={} build={}", APP_VERSION, BUILD_ID));

        if !register_window_class(w!("ArkeQSPanel"), panel_wndproc, HBRUSH(6 as *mut c_void)) {
            MessageBoxW(
                None,
                w!("注册面板窗口类失败。"),
                w!("Arke 快速切换"),
                MB_OK | MB_ICONERROR,
            );
            return;
        }
        if !register_window_class(w!("ArkeQSReply"), reply_wndproc, HBRUSH(null_mut())) {
            MessageBoxW(
                None,
                w!("注册回复窗口类失败。"),
                w!("Arke 快速切换"),
                MB_OK | MB_ICONERROR,
            );
            return;
        }

        let hinst = match GetModuleHandleW(None) {
            Ok(h) => HINSTANCE(h.0),
            Err(_) => HINSTANCE(null_mut()),
        };

        let title = wide(&format!("Arke 快速切换 v{}", APP_VERSION));
        let panel = match CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("ArkeQSPanel"),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            0,
            0,
            560,
            300,
            None,
            None,
            Some(hinst),
            None,
        ) {
            Ok(h) => h,
            Err(_) => {
                MessageBoxW(
                    None,
                    w!("创建面板窗口失败。"),
                    w!("Arke 快速切换"),
                    MB_OK | MB_ICONERROR,
                );
                return;
            }
        };

        let reply = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("ArkeQSReply"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinst),
            None,
        ) {
            Ok(h) => h,
            Err(_) => HWND(null_mut()),
        };

        {
            let st = app();
            st.panel = panel;
            st.reply = reply;
        }
        log(&format!(
            "panel=0x{:X} reply=0x{:X}",
            panel.0 as usize, reply.0 as usize
        ));

        sync_theme("startup");

        add_tray(panel);

        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        app().hook = hook;

        let _ = SetTimer(Some(panel), 1, 600, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = _mutex;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_command_line_honors_quotes() {
        let args = unsafe { split_command_line(r#"wt.exe -d "C:\Program Files""#) }.unwrap();
        assert_eq!(args, vec!["wt.exe", "-d", r"C:\Program Files"]);
    }

    #[test]
    fn expand_terminal_args_replaces_placeholder() {
        let args = unsafe { expand_terminal_args(r#"wt.exe -d "{path}""#, r"C:\A B") }.unwrap();
        assert_eq!(args, vec!["wt.exe", "-d", r"C:\A B"]);
    }

    #[test]
    fn expand_terminal_args_appends_path_without_placeholder() {
        let args = unsafe { expand_terminal_args("powershell.exe -NoExit", r"C:\A B") }.unwrap();
        assert_eq!(args.first().map(String::as_str), Some("powershell.exe"));
        assert_eq!(args.last().map(String::as_str), Some(r"C:\A B"));
    }

    #[test]
    fn custom_terminal_spawns_with_path() {
        let out =
            std::env::temp_dir().join(format!("arke_terminal_test_{}.txt", std::process::id()));
        let _ = fs::remove_file(&out);
        let template = format!("cmd.exe /C \"echo {{path}} > {}\"", out.display());
        assert!(unsafe { run_custom_terminal(&template, r"C:\ArkeTest") });

        let mut content = String::new();
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(50));
            if let Ok(s) = fs::read_to_string(&out) {
                content = s;
                break;
            }
        }
        let _ = fs::remove_file(&out);
        assert!(content.contains(r"C:\ArkeTest"), "content={content:?}");
    }

    #[test]
    fn recognized_state_requires_windows_array_without_error() {
        assert!(is_recognized_state(r#"{"v":1,"windows":[]}"#));
        assert!(is_recognized_state(
            r#"{"v":1,"windows":[{"active":true,"tabs":[]}]}"#
        ));
        assert!(!is_recognized_state(r#"{"error":{"code":"busy"}}"#));
        assert!(!is_recognized_state(r#"{"error":{"code":"busy"},"windows":[]}"#));
        assert!(!is_recognized_state(r#"{"v":1}"#));
        assert!(!is_recognized_state(""));
        assert!(!is_recognized_state("not json"));
    }

    #[test]
    fn tray_tip_text_fits_notify_icon_buffer() {
        for ok in [true, false] {
            let text = tray_tip_text(ok);
            assert!(text.starts_with(TRAY_TIP));
            assert!(text.encode_utf16().count() < 127, "tip too long: {text}");
        }
        assert!(tray_tip_text(true).contains("已识别"));
        assert!(tray_tip_text(false).contains("无法识别"));
    }

    #[test]
    fn indicator_icon_is_created() {
        let green = unsafe { make_indicator_icon(16, ICON_GREEN_FILL, ICON_GREEN_EDGE) };
        let red = unsafe { make_indicator_icon(16, ICON_RED_FILL, ICON_RED_EDGE) };
        assert!(!green.0.is_null());
        assert!(!red.0.is_null());
        assert_ne!(green.0, red.0);
        unsafe {
            let _ = DestroyIcon(green);
            let _ = DestroyIcon(red);
        }
    }

    #[test]
    fn theme_parsing_defaults_to_auto() {
        assert_eq!(parse_theme("auto"), ThemeMode::Auto);
        assert_eq!(parse_theme("DARK"), ThemeMode::Dark);
        assert_eq!(parse_theme(" light "), ThemeMode::Light);
        assert_eq!(parse_theme("深色"), ThemeMode::Dark);
        assert_eq!(parse_theme("浅色"), ThemeMode::Light);
        assert_eq!(parse_theme(""), ThemeMode::Auto);
        assert_eq!(parse_theme("unknown"), ThemeMode::Auto);
        assert_eq!(ThemeMode::Auto.as_str(), "auto");
        assert_eq!(ThemeMode::Dark.as_str(), "dark");
        assert_eq!(ThemeMode::Light.as_str(), "light");
    }

    #[test]
    fn auto_theme_follows_system_while_overrides_force_palette() {
        assert!(resolve_dark(ThemeMode::Auto, true));
        assert!(!resolve_dark(ThemeMode::Auto, false));
        assert!(resolve_dark(ThemeMode::Dark, false));
        assert!(resolve_dark(ThemeMode::Dark, true));
        assert!(!resolve_dark(ThemeMode::Light, true));
        assert!(!resolve_dark(ThemeMode::Light, false));
    }

    #[test]
    fn palette_contrast_differs_between_modes() {
        let dark = Palette::for_mode(true);
        let light = Palette::for_mode(false);
        assert!(dark.dark && !light.dark);
        assert_ne!(dark.panel_bg, light.panel_bg);
        assert_ne!(dark.list_bg, light.list_bg);
        // Dark mode: light text on a dark background (luminance check).
        let lum = |c: COLORREF| ((c.0 & 0xFF) + ((c.0 >> 8) & 0xFF) + ((c.0 >> 16) & 0xFF)) / 3;
        assert!(lum(dark.list_text) > lum(dark.list_bg));
        assert!(lum(dark.btn_text) > lum(dark.btn_bg));
        assert!(lum(dark.list_sel_text) > lum(dark.list_sel_bg));
        assert!(lum(light.list_text) < lum(light.list_bg));
    }

    #[test]
    fn preferred_app_mode_matches_theme_choice() {
        assert_eq!(preferred_app_mode(ThemeMode::Auto), 1); // AllowDark
        assert_eq!(preferred_app_mode(ThemeMode::Dark), 2); // ForceDark
        assert_eq!(preferred_app_mode(ThemeMode::Light), 3); // ForceLight
    }

    #[test]
    fn settings_parse_supports_arke_exe_and_legacy_typo() {
        let s = Settings::parse("ArkeExe=C:\\Programs\\Arke\\arke.exe\r\n");
        assert_eq!(s.arke_exe, r"C:\Programs\Arke\arke.exe");

        let legacy = Settings::parse("ArkExe=C:\\Legacy\\arke.exe\n");
        assert_eq!(legacy.arke_exe, r"C:\Legacy\arke.exe");

        let both = Settings::parse("ArkExe=C:\\Legacy\\arke.exe\nArkeExe=C:\\New\\arke.exe\n");
        assert_eq!(both.arke_exe, r"C:\New\arke.exe");
    }

    #[test]
    fn should_auto_show_panel_respects_dismissed_dialog() {
        let dlg1 = HWND(0x1001 as *mut c_void);
        let dlg2 = HWND(0x1002 as *mut c_void);
        let none = HWND(null_mut());

        assert!(should_auto_show_panel(true, dlg1, none));
        assert!(!should_auto_show_panel(true, dlg1, dlg1));
        assert!(should_auto_show_panel(true, dlg2, dlg1));
        assert!(!should_auto_show_panel(false, dlg1, none));
        assert!(!should_auto_show_panel(false, dlg2, dlg1));
    }
}
