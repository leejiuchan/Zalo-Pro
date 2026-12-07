#![allow(dead_code)]
#[cfg(windows)]
#[allow(dead_code, unsafe_op_in_unsafe_fn, clippy::all)]
mod splash;
// LEE kit for Rust + egui - window frame, top bar, LEE taskbar menus, translations, theme, data folders,
// standard window size, memory when hidden. Part of the LEE Dock standard. Do not modify.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, SystemTime};

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Rounding, Sense, Stroke, Vec2};

// ------------------------------------------------------------------ public API

pub struct Item {
    pub label: String,
    pub id: String,
    pub shortcut: String,
    pub check: bool,
    pub enabled: bool,
    pub children: Vec<Item>,
    pub sep: bool,
}

impl Item {
    pub fn new(label_key: &str, id: &str) -> Self {
        Self { label: label_key.into(), id: id.into(), shortcut: String::new(), check: false, enabled: true, children: Vec::new(), sep: false }
    }
    pub fn sep() -> Self {
        Self { sep: true, ..Self::new("", "") }
    }
    pub fn shortcut(mut self, s: &str) -> Self {
        self.shortcut = s.into();
        self
    }
    pub fn checked(mut self, on: bool) -> Self {
        self.check = on;
        self
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn submenu(label_key: &str, children: Vec<Item>) -> Self {
        Self { children, ..Self::new(label_key, "") }
    }
}

pub struct Menu {
    pub title: String,
    pub items: Vec<Item>,
}

impl Menu {
    pub fn new(title_key: &str, items: Vec<Item>) -> Self {
        Self { title: title_key.into(), items }
    }
}

/// LEE Dock 3-layer startup (mandatory):
/// - layer 1: startup shell right away (snapshot of the last run on Windows) + the first frame draws only the window
///   frame and top bar - keep `new()` light (no file / network work there);
/// - layer 2: `layer2()` runs once on the 2nd frame - load what the first screen needs (list, settings, menus);
/// - layer 3: `layer3()` runs once ~1.5 s after the window is up - everything else (indexes, caches, updates):
///   start background threads at low priority there, never block the UI.
pub trait LeeApp: 'static {
    fn new(ctx: &egui::Context) -> Self;
    fn menus(&self) -> Vec<Menu>;
    fn on_menu(&mut self, id: &str, ctx: &egui::Context);
    fn top_actions(&mut self, ui: &mut egui::Ui);
    fn ui(&mut self, ui: &mut egui::Ui);
    fn layer2(&mut self, _ctx: &egui::Context) {}
    fn layer3(&mut self, _ctx: &egui::Context) {}
}

/// Theme colors (light / dark) - use these instead of hardcoded colors.
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub bg: Color32,
    pub glass: Color32,
    pub panel: Color32,
    pub panel2: Color32,
    pub field: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub line: Color32,
    pub hover: Color32,
    pub select: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub red: Color32,
    pub green: Color32,
    pub orange: Color32,
}

/// Lee Dock is running: the window gets the Lee Dock frame (26 px corners + macOS shadow drawn by Lee Dock),
/// so it must not use the Windows 8 px corners.
pub fn lee_frame() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| cfg!(windows) && !preview() && bar_alive())
}

fn make_theme(dark: bool) -> Theme {
    let a = |r, g, b, a| Color32::from_rgba_unmultiplied(r, g, b, a);
    // Lee Dock frame (corners cut by Lee Dock): opaque - the Windows backdrop is not clipped by the window region and would
    // show as square grey corners. Glass (acrylic) only without Lee Dock, and only when Windows transparency effects are on.
    // the window draws its own Lee squircle corners (like Lee Finder) on a transparent window -> opaque body
    let o = 255;
    if dark {
        Theme {
            dark, bg: a(28, 28, 31, 150.max(o)), glass: a(18, 18, 20, 80), panel: a(36, 36, 39, 240), panel2: Color32::from_rgb(42, 42, 46), field: Color32::from_rgb(26, 26, 29),
            text: Color32::from_rgb(242, 242, 247), text2: Color32::from_rgb(152, 152, 159), line: a(255, 255, 255, 30), hover: a(255, 255, 255, 18), select: a(10, 132, 255, 66),
            accent: Color32::from_rgb(10, 132, 255), on_accent: Color32::WHITE, red: Color32::from_rgb(255, 69, 58), green: Color32::from_rgb(48, 209, 88), orange: Color32::from_rgb(255, 159, 10),
        }
    } else {
        Theme {
            dark, bg: a(246, 246, 248, 160.max(o)), glass: a(255, 255, 255, 86), panel: a(255, 255, 255, 240), panel2: Color32::from_rgb(243, 243, 246), field: Color32::WHITE,
            text: Color32::from_rgb(29, 29, 31), text2: Color32::from_rgb(110, 110, 115), line: a(0, 0, 0, 28), hover: a(0, 0, 0, 15), select: a(10, 132, 255, 40),
            accent: Color32::from_rgb(10, 132, 255), on_accent: Color32::WHITE, red: Color32::from_rgb(255, 69, 58), green: Color32::from_rgb(48, 209, 88), orange: Color32::from_rgb(255, 159, 10),
        }
    }
}

static THEME: RwLock<Option<Theme>> = RwLock::new(None);
static STRINGS: RwLock<Option<(String, HashMap<String, String>, HashMap<String, String>)>> = RwLock::new(None);
static ABOUT: RwLock<bool> = RwLock::new(false);
static TITLE: OnceLock<String> = OnceLock::new();

/// LEE Dock standard fake-glass pill for top-bar buttons (like the back / forward pair of the Lee apps):
/// fully rounded, even translucent fill, 1 px light rim inside + 1 px dark rim outside. Put related buttons inside.
pub fn pill<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let th = theme();
    let a = |r, g, b, a| Color32::from_rgba_unmultiplied(r, g, b, a);
    let (fill, rim, dark) = if th.dark { (a(255, 255, 255, 22), a(255, 255, 255, 46), a(0, 0, 0, 112)) } else { (a(255, 255, 255, 184), a(255, 255, 255, 240), a(0, 0, 0, 34)) };
    let r = egui::Frame::none().fill(fill).rounding(Rounding::same(15.0)).stroke(Stroke::new(1.0_f32, rim)).inner_margin(egui::Margin::symmetric(4.0, 2.0)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.spacing_mut().button_padding = Vec2::new(7.0, 3.0);
        ui.visuals_mut().widgets.inactive.rounding = Rounding::same(13.0);
        ui.visuals_mut().widgets.hovered.rounding = Rounding::same(13.0);
        ui.visuals_mut().widgets.active.rounding = Rounding::same(13.0);
        ui.horizontal(|ui| add(ui)).inner
    });
    ui.painter().rect_stroke(r.response.rect.expand(1.0), Rounding::same(16.0), Stroke::new(1.0_f32, dark));
    r.inner
}

/// Thin vertical divider "|" between two buttons inside a pill (e.g. back | forward) - Lee Dock standard.
pub fn pill_div(ui: &mut egui::Ui) {
    let c = if theme().dark { Color32::from_rgba_unmultiplied(255, 255, 255, 56) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 48) };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, 16.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(0.0), c);
}

pub fn theme() -> Theme {
    THEME.read().ok().and_then(|t| *t).unwrap_or_else(|| make_theme(true))
}

/// Translated text for a key (falls back to English, then the key).
pub fn t(key: &str) -> String {
    if let Ok(g) = STRINGS.read() {
        if let Some((_, cur, en)) = g.as_ref() {
            if let Some(v) = cur.get(key).filter(|v| !v.is_empty()) {
                return v.clone();
            }
            if let Some(v) = en.get(key).filter(|v| !v.is_empty()) {
                return v.clone();
            }
        }
    }
    key.to_string()
}

pub fn lang() -> String {
    STRINGS.read().ok().and_then(|g| g.as_ref().map(|s| s.0.clone())).unwrap_or_else(|| "en".into())
}

pub fn show_about() {
    if let Ok(mut a) = ABOUT.write() {
        *a = true;
    }
}

pub fn data_dir() -> PathBuf {
    app_dir("Data")
}

pub fn cache_dir() -> PathBuf {
    app_dir("Cache")
}

// ------------------------------------------------------------------ internals

const LANGS: [(&str, &str, &str); 9] = [
    ("vi", "Tiếng Việt", include_str!("../../lang/vi.json")),
    ("en", "English", include_str!("../../lang/en.json")),
    ("de", "Deutsch", include_str!("../../lang/de.json")),
    ("ja", "日本語", include_str!("../../lang/ja.json")),
    ("pt", "Português (Brasil)", include_str!("../../lang/pt.json")),
    ("ru", "Русский", include_str!("../../lang/ru.json")),
    ("zh", "中文", include_str!("../../lang/zh.json")),
    ("hi", "हिन्दी", include_str!("../../lang/hi.json")),
    ("id", "Bahasa Indonesia", include_str!("../../lang/id.json")),
];

fn kit(key: &str) -> &'static str {
    let l = lang();
    let row: [&str; 7] = match l.as_str() {
        "vi" => ["Giao diện sáng / tối", "Ngôn ngữ", "Giới thiệu", "Phiên bản", "Đóng", "Thoát", "Tài khoản Lee"],
        "de" => ["Hell / Dunkel", "Sprache", "Über", "Version", "Schließen", "Beenden", "Lee-Konto"],
        "ja" => ["ライト / ダーク", "言語", "このアプリについて", "バージョン", "閉じる", "終了", "Lee アカウント"],
        "pt" => ["Claro / escuro", "Idioma", "Sobre", "Versão", "Fechar", "Sair", "Conta Lee"],
        "ru" => ["Светлая / тёмная", "Язык", "О программе", "Версия", "Закрыть", "Выход", "Аккаунт Lee"],
        "hi" => ["लाइट / डार्क", "भाषा", "परिचय", "संस्करण", "बंद करें", "बाहर निकलें", "Lee खाता"],
        "id" => ["Terang / gelap", "Bahasa", "Tentang", "Versi", "Tutup", "Keluar", "Akun Lee"],
        "zh" => ["浅色 / 深色", "语言", "关于", "版本", "关闭", "退出", "Lee 账户"],
        _ => ["Light / dark", "Language", "About", "Version", "Close", "Quit", "Lee account"],
    };
    match key {
        "theme" => row[0],
        "lang" => row[1],
        "about" => row[2],
        "version" => row[3],
        "close" => row[4],
        "account" => row[6],
        _ => row[5],
    }
}

fn parse(text: &str) -> HashMap<String, String> {
    serde_json::from_str::<HashMap<String, serde_json::Value>>(text)
        .map(|m| m.into_iter().filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string()))).collect())
        .unwrap_or_default()
}

fn set_lang(code: &str) {
    let code = if LANGS.iter().any(|l| l.0 == code) { code } else { "en" };
    let cur = parse(LANGS.iter().find(|l| l.0 == code).map(|l| l.2).unwrap_or("{}"));
    let en = parse(LANGS[1].2);
    if let Ok(mut g) = STRINGS.write() {
        *g = Some((code.to_string(), cur, en));
    }
}

fn local_appdata() -> PathBuf {
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(p);
    }
    // Linux: ~/.local/share (XDG)
    if let Some(p) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(p);
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")).unwrap_or_else(std::env::temp_dir)
}

/// App name on the leedock.net App Store (Lee App Toolkit writes "store_slug" into app-info.json after publishing):
/// bug reports / suggestions from the avatar menu go to this app's developer. Falls back to the exe name.
fn store_product() -> String {
    app_info()["store_slug"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(slug)
}

fn slug() -> String {
    std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned())).unwrap_or_else(|| "lee-app".into())
}

fn app_dir(kind: &str) -> PathBuf {
    let d = local_appdata().join("LEE").join("Apps").join(slug()).join(kind);
    let _ = std::fs::create_dir_all(&d);
    d
}

fn dock_dir() -> PathBuf {
    local_appdata().join("LEE").join("Dock")
}

fn preview() -> bool {
    std::env::var_os("LEE_PREVIEW").is_some()
}

/// Phone layout: Android build, or the portrait (phone) frame of the Lee App Toolkit preview.
pub fn phone() -> bool {
    let screen = option_env!("LEE_SCREEN").unwrap_or("desktop");
    screen == "mobile" || (screen == "both" && (cfg!(target_os = "android") || std::env::var_os("LEE_PHONE").is_some()))
}

static SAFE: std::sync::Mutex<Option<egui::Margin>> = std::sync::Mutex::new(None);

/// Area the system bars cover on a phone (status bar / camera cutout on top, gesture / nav bar at the bottom).
/// The kit keeps the top bar and the app content out of it. Desktop: zero.
pub fn safe_area() -> egui::Margin {
    if let Some(m) = *SAFE.lock().unwrap() {
        return m;
    }
    if let Ok(v) = std::env::var("LEE_SAFE") {
        let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        return egui::Margin { top: *n.first().unwrap_or(&0.0), bottom: *n.get(1).unwrap_or(&0.0), left: 0.0, right: 0.0 };
    }
    if phone() && cfg!(target_os = "android") {
        return egui::Margin { top: 32.0, bottom: 16.0, left: 0.0, right: 0.0 };
    }
    egui::Margin::ZERO
}

/// Real insets from the mobile shell (points).
pub fn set_safe_area(m: egui::Margin) {
    *SAFE.lock().unwrap() = Some(m);
}

fn read_json(p: &Path) -> Option<serde_json::Value> {
    std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok())
}

fn dock_lang() -> String {
    read_json(&dock_dir().join("settings.json")).and_then(|v| v.get("Language").and_then(|l| l.as_str()).map(String::from)).unwrap_or_default()
}

fn bar_alive() -> bool {
    !preview()
        && std::fs::metadata(dock_dir().join("menubar-alive"))
            .and_then(|m| m.modified())
            .map(|t| SystemTime::now().duration_since(t).unwrap_or_default() < Duration::from_secs(30))
            .unwrap_or(false)
}

fn prefs_get(key: &str) -> Option<String> {
    read_json(&data_dir().join("lee-prefs.json")).and_then(|v| v.get(key).and_then(|x| x.as_str()).map(String::from))
}

fn prefs_set(key: &str, val: &str) {
    let f = data_dir().join("lee-prefs.json");
    let mut v = read_json(&f).unwrap_or_else(|| serde_json::json!({}));
    v[key] = serde_json::Value::String(val.into());
    let tmp = f.with_extension("tmp");
    if std::fs::write(&tmp, v.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, &f);
    }
}

#[cfg(windows)]
fn system_dark() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0".encode_utf16().collect();
    let val: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 1;
    let mut size: u32 = 4;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut data as *mut u32 as *mut _, &mut size) };
    r == 0 && data == 0
}

#[cfg(not(windows))]
fn system_dark() -> bool {
    true
}

fn apply_theme_mode(mode: &str) {
    let dark = match mode {
        "dark" => true,
        "light" => false,
        _ => system_dark(),
    };
    if let Ok(mut t) = THEME.write() {
        *t = Some(make_theme(dark));
    }
}

fn trim_cache(dir: &Path, limit: u64) {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    fn walk(d: &Path, out: &mut Vec<(SystemTime, u64, PathBuf)>) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if let Ok(m) = e.metadata() {
                    if m.is_dir() {
                        walk(&p, out);
                    } else {
                        out.push((m.accessed().or_else(|_| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), m.len(), p));
                    }
                }
            }
        }
    }
    walk(dir, &mut files);
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= limit {
        return;
    }
    files.sort_by_key(|f| f.0);
    for (_, len, p) in files {
        if total <= limit * 8 / 10 {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(windows)]
fn single_instance(title: &str) {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE};
    let name: Vec<u16> = format!("Local\\LEE.App.{}", slug()).encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _h = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let t: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
            let w = FindWindowW(std::ptr::null(), t.as_ptr());
            if !w.is_null() {
                ShowWindow(w, SW_RESTORE);
                SetForegroundWindow(w);
            }
            std::process::exit(0);
        }
    }
}

#[cfg(not(windows))]
fn single_instance(_title: &str) {}

#[cfg(windows)]
fn work_area() -> (f32, f32, f32, f32) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};
    let mut r = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut _ as *mut _, 0) };
    (r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

#[cfg(not(windows))]
fn work_area() -> (f32, f32, f32, f32) {
    (0.0, 0.0, 1920.0, 1080.0)
}

/// Windows "Transparency effects" on (glass) - off: every glass surface is drawn solid.
pub fn transparency_on() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        static ON: OnceLock<bool> = OnceLock::new();
        return *ON.get_or_init(|| {
            let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize".encode_utf16().chain(Some(0)).collect();
            let val: Vec<u16> = "EnableTransparency".encode_utf16().chain(Some(0)).collect();
            let mut v: u32 = 1;
            let mut n: u32 = 4;
            let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut v as *mut u32 as *mut _, &mut n) };
            r != 0 || v != 0
        });
    }
    #[allow(unreachable_code)]
    true
}

/// Standard window frame written by Lee Dock (px): x, y, width, height - ratio 1510:857 on every screen.
fn app_rect() -> Option<(f32, f32, f32, f32)> {
    let s = std::fs::read_to_string(dock_dir().join("app-rect.txt")).ok()?;
    let v: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    (v.len() >= 4 && v[2] > 200.0 && v[3] > 150.0).then(|| (v[0], v[1], v[2], v[3]))
}

/// Snapshot name of the startup shell: changes with app version and language, so an outdated snapshot is never shown
/// (the drawn shell is used until the new snapshot is taken).
fn splash_key(title: &str) -> String {
    format!("{}-{}-{}", title, env!("CARGO_PKG_VERSION"), lang())
}

static SPLASH_KEY: OnceLock<String> = OnceLock::new();
static CAPTURED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Layer 2 is done (first screen with its main components is ready): the kit takes the startup snapshot now
/// (only while the window is at the standard frame). Call once; calling again does nothing.
pub fn app_ready() {
    if CAPTURED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    #[cfg(windows)]
    if let Some(k) = SPLASH_KEY.get() {
        splash::capture_later(k, 1200);
    }
}

fn dpi_scale() -> f32 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
        let d = unsafe { GetDpiForSystem() };
        if d > 0 {
            return d as f32 / 96.0;
        }
    }
    1.0
}

fn dock_reserve() -> f32 {
    let Some(v) = read_json(&dock_dir().join("settings.json")) else { return 0.0 };
    let h = v.get("DockHeight").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
    let m = v.get("EdgeMargin").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
    let bottom = match v.get("Position") {
        Some(serde_json::Value::String(s)) => s == "Bottom",
        Some(serde_json::Value::Number(n)) => n.as_i64() == Some(0),
        _ => true,
    };
    if bottom && h > 0.0 { h + m + 16.0 } else { 0.0 }
}

#[cfg(windows)]
fn eco(on: bool) {
    use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_STATE};
    unsafe {
        let s = PROCESS_POWER_THROTTLING_STATE { Version: 1, ControlMask: 1, StateMask: if on { 1 } else { 0 } };
        SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, &s as *const _ as *const _, std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32);
        if on {
            K32EmptyWorkingSet(GetCurrentProcess());
        }
    }
}

#[cfg(not(windows))]
fn eco(_on: bool) {}

/// Glass background + rounded corners (Windows 11) for our window.
#[cfg(windows)]
fn glass(title: &str, dark: bool) -> bool {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let t: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let w = FindWindowW(std::ptr::null(), t.as_ptr());
        if w.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        if pid != std::process::id() {
            return false;
        }
        let d: i32 = dark as i32;
        DwmSetWindowAttribute(w, 20, &d as *const _ as *const _, 4); // dark mode
        // Lee standard (like Lee Finder): the app draws its own smooth 26 px squircle corners on a transparent window ->
        // no Windows 8 px corners / 1 px border / backdrop. With Lee Dock: "LEE.Dock.Shadow" = Lee Dock adds only the macOS
        // shadow (no corner cut - the corners are already smooth).
        use windows_sys::Win32::UI::WindowsAndMessaging::SetPropW;
        let none: i32 = 1;
        DwmSetWindowAttribute(w, 33, &none as *const _ as *const _, 4); // DWMWCP_DONOTROUND
        let border: u32 = 0xFFFF_FFFE;
        DwmSetWindowAttribute(w, 34, &border as *const _ as *const _, 4); // DWMWA_COLOR_NONE
        DwmSetWindowAttribute(w, 38, &none as *const _ as *const _, 4); // no backdrop
        if lee_frame() {
            let name: Vec<u16> = "LEE.Dock.Shadow".encode_utf16().chain(Some(0)).collect();
            SetPropW(w, name.as_ptr(), 1usize as _);
        }
    }
    true
}

#[cfg(not(windows))]
fn glass(_t: &str, _d: bool) -> bool {
    true
}

fn load_fonts(ctx: &egui::Context, lang: &str) {
    let mut fonts = egui::FontDefinitions::default();
    let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows")).join("Fonts");
    // first file that exists: Windows font, then common Linux fonts
    let mut add = |name: &str, files: &[&str], first: bool| {
        for f in files {
            let p = if f.starts_with('/') { PathBuf::from(f) } else { win.join(f) };
            if let Ok(bytes) = std::fs::read(&p) {
                fonts.font_data.insert(name.into(), egui::FontData::from_owned(bytes));
                let fam = fonts.families.entry(egui::FontFamily::Proportional).or_default();
                if first { fam.insert(0, name.into()) } else { fam.push(name.into()) }
                return;
            }
        }
    };
    add("ui", &["segoeui.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"], true);
    // CJK only for the language in use (saves RAM)
    let cjk_linux = ["/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"];
    match lang {
        "zh" => add("cjk", &["msyh.ttc", cjk_linux[0], cjk_linux[1]], false),
        "ja" => add("cjk", &["YuGothM.ttc", cjk_linux[0], cjk_linux[1]], false),
        "hi" => add("deva", &["Nirmala.ttc", "nirmala.ttf", "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf", "/usr/share/fonts/noto/NotoSansDevanagari-Regular.ttf"], false),
        _ => {}
    }
    ctx.set_fonts(fonts);
}

fn style(ctx: &egui::Context) {
    let th = theme();
    let mut v = if th.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = th.panel;
    v.window_stroke = Stroke::new(1.0_f32, th.line);
    v.window_rounding = Rounding::same(12.0);
    v.menu_rounding = Rounding::same(10.0);
    v.extreme_bg_color = th.field;
    v.faint_bg_color = th.panel2;
    v.override_text_color = Some(th.text);
    v.selection.bg_fill = th.accent;
    v.hyperlink_color = th.accent;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.rounding = Rounding::same(7.0);
    }
    v.widgets.inactive.weak_bg_fill = th.hover;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, th.line);
    v.widgets.hovered.weak_bg_fill = th.select;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(12.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        for (_, f) in s.text_styles.iter_mut() {
            if f.size > 11.0 && f.size < 15.0 {
                f.size = 13.5;
            }
        }
    });
}

fn menu_json(menus: &[Menu]) -> serde_json::Value {
    fn items(list: &[Item]) -> Vec<serde_json::Value> {
        list.iter()
            .map(|it| {
                if it.sep {
                    serde_json::json!({ "sep": 1 })
                } else if !it.children.is_empty() {
                    serde_json::json!({ "l": t(&it.label), "c": items(&it.children) })
                } else {
                    let mut o = serde_json::json!({ "l": t(&it.label), "id": it.id });
                    if !it.shortcut.is_empty() {
                        o["s"] = it.shortcut.clone().into();
                    }
                    if it.check {
                        o["k"] = true.into();
                    }
                    if !it.enabled {
                        o["e"] = false.into();
                    }
                    o
                }
            })
            .collect()
    }
    let title = TITLE.get().cloned().unwrap_or_default();
    let mut all = vec![serde_json::json!({ "t": title, "c": [ { "l": kit("about"), "id": "lee.about" }, { "sep": 1 }, { "l": kit("quit"), "id": "lee.quit", "s": "Alt+F4" } ] })];
    for m in menus {
        all.push(serde_json::json!({ "t": t(&m.title), "c": items(&m.items) }));
    }
    serde_json::json!({ "menus": all })
}

enum Event {
    Menu(String),
    DockLang(String),
}

fn watch(ctx: egui::Context) -> Receiver<Event> {
    use notify::{RecursiveMode, Watcher};
    let (out, rx) = channel();
    let menus = dock_dir().join("menus");
    let _ = std::fs::create_dir_all(&menus);
    let cmd = menus.join(format!("{}.cmd", std::process::id()));
    let settings = dock_dir().join("settings.json");
    std::thread::spawn(move || {
        let (tx, ev_rx) = channel();
        let Ok(mut w) = notify::recommended_watcher(tx) else { return };
        let _ = w.watch(&menus, RecursiveMode::NonRecursive);
        let _ = w.watch(&dock_dir(), RecursiveMode::NonRecursive);
        let mut last = dock_lang();
        for res in ev_rx {
            let Ok(ev) = res else { continue };
            if ev.paths.iter().any(|p| p == &cmd) {
                if let Ok(text) = std::fs::read_to_string(&cmd) {
                    let _ = std::fs::remove_file(&cmd);
                    for line in text.lines() {
                        let id = line.split('\t').nth(1).unwrap_or(line).trim().to_string();
                        if !id.is_empty() {
                            let _ = out.send(Event::Menu(id));
                        }
                    }
                    ctx.request_repaint();
                }
            }
            if ev.paths.iter().any(|p| p == &settings) {
                let l = dock_lang();
                if l != last && !l.is_empty() {
                    last = l.clone();
                    let _ = out.send(Event::DockLang(l));
                    ctx.request_repaint();
                }
            }
        }
    });
    rx
}

// ------------------------------------------------------------------ Lee account (shared with LEE Dock / leedock.net)

/// Lee account of LEE Dock (account.json + account64.rgba in the LEE Dock folder).
struct Account {
    tex: Option<egui::TextureHandle>,
    initials: String,
    name: String,
    signed: bool,
    unread: i64,
    mtime: Option<SystemTime>,
    checked: f64,
}

fn account_mtime() -> Option<SystemTime> {
    std::fs::metadata(dock_dir().join("account.json")).ok()?.modified().ok()
}

fn load_account(ctx: &egui::Context) -> Account {
    let mut a = Account { tex: None, initials: String::new(), name: String::new(), signed: false, unread: 0, mtime: account_mtime(), checked: 0.0 };
    if let Ok(text) = std::fs::read_to_string(dock_dir().join("account.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')) {
            a.initials = v.get("initials").and_then(|x| x.as_str()).unwrap_or("").to_string();
            a.name = v.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
            a.signed = v.get("signed_in").and_then(|x| x.as_bool()).unwrap_or(!a.name.is_empty());
            a.unread = v.get("unread").and_then(|x| x.as_i64()).unwrap_or(0);
        }
    }
    if a.signed {
        if let Ok(b) = std::fs::read(dock_dir().join("account64.rgba")) {
            if b.len() > 8 {
                let w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
                let h = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
                if w > 0 && h > 0 && w <= 512 && h <= 512 && b.len() >= 8 + w * h * 4 {
                    let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &b[8..8 + w * h * 4]);
                    a.tex = Some(ctx.load_texture("lee-avatar", img, egui::TextureOptions::LINEAR));
                }
            }
        }
    }
    a
}

/// Command for LEE Dock (its cmd folder); if nobody takes it within 0.7 s, start LEE Dock with the arguments.
fn dock_send(args: Vec<String>) {
    std::thread::spawn(move || {
        let dir = dock_dir().join("cmd");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|t| t.as_nanos()).unwrap_or(0);
        let tmp = dir.join(format!("app-{}-{}.tmp", std::process::id(), stamp));
        let cmd = tmp.with_extension("cmd");
        let sent = std::fs::write(&tmp, args.join("\t")).is_ok() && std::fs::rename(&tmp, &cmd).is_ok();
        if sent {
            std::thread::sleep(Duration::from_millis(700));
            if !cmd.exists() || std::fs::remove_file(&cmd).is_err() {
                return;
            }
        }
        if let Ok(p) = std::fs::read_to_string(dock_dir().join("dock-path.txt")) {
            let exe = PathBuf::from(p.trim());
            if exe.is_file() {
                let _ = std::process::Command::new(exe).args(&args).spawn();
            }
        }
    });
}

/// Round Lee account avatar at `r` (same as every Lee app): photo / initials / person icon, unread dot.
/// Click: LEE Dock opens its Lee account menu right under the avatar.
fn account_avatar(ui: &mut egui::Ui, r: Rect, acct: &mut Option<Account>) {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let stale = match acct {
        Some(a) => now - a.checked > 2.0 && account_mtime() != a.mtime,
        None => true,
    };
    if stale {
        *acct = Some(load_account(&ctx));
    }
    if let Some(a) = acct.as_mut() {
        if now - a.checked > 2.0 {
            a.checked = now;
        }
    }
    ctx.request_repaint_after(Duration::from_secs(3));
    let a = acct.as_ref().unwrap();
    let resp = ui.interact(r, ui.id().with("lee-avatar"), Sense::click());
    let size = r.width().min(r.height());
    let p = ui.painter().clone();
    let c = r.center();
    if let Some(tex) = &a.tex {
        egui::Image::from_texture(egui::load::SizedTexture::new(tex.id(), Vec2::splat(size))).rounding(size / 2.0).paint_at(ui, r);
    } else {
        p.circle_filled(c, size / 2.0, Color32::from_rgb(0x5A, 0x7C, 0xF0));
        if a.signed {
            let txt = if a.initials.is_empty() { "?".to_string() } else { a.initials.clone() };
            p.text(c, egui::Align2::CENTER_CENTER, txt, egui::FontId::proportional(size * 0.42), Color32::WHITE);
        } else {
            p.circle_filled(Pos2::new(c.x, c.y - size * 0.1), size * 0.16, Color32::WHITE);
            let body = Rect::from_min_max(Pos2::new(c.x - size * 0.24, c.y + size * 0.12), Pos2::new(c.x + size * 0.24, c.y + size * 0.36));
            p.rect_filled(body, Rounding::same(size * 0.14), Color32::WHITE);
        }
    }
    let ring = if resp.hovered() { Color32::from_rgb(0x4C, 0x8D, 0xFF) } else { Color32::from_white_alpha(40) };
    p.circle_stroke(c, size / 2.0, Stroke::new(if resp.hovered() { 1.5_f32 } else { 1.0_f32 }, ring));
    if a.unread > 0 {
        let dot = Pos2::new(r.right() - size * 0.1, r.top() + size * 0.1);
        p.circle_filled(dot, size * 0.16, Color32::BLACK);
        p.circle_filled(dot, size * 0.12, Color32::from_rgb(0xFF, 0x3B, 0x5C));
    }
    let name = a.name.clone();
    if resp.clicked() && !preview() {
        let ppp = ctx.pixels_per_point();
        let mut args = vec!["--lee-account".to_string(), store_product(), env!("CARGO_PKG_VERSION").to_string()];
        if let Some(w) = ctx.input(|i| i.viewport().inner_rect) {
            args.push("--at".into());
            args.push(format!(
                "{},{},{},{}",
                ((w.min.x + r.min.x) * ppp).round() as i32,
                ((w.min.y + r.min.y) * ppp).round() as i32,
                ((w.min.x + r.max.x) * ppp).round() as i32,
                ((w.min.y + r.max.y) * ppp).round() as i32
            ));
        }
        dock_send(args);
    }
    resp.on_hover_text(if name.is_empty() { kit("account").to_string() } else { name });
}


struct Host<A: LeeApp> {
    app: A,
    events: Receiver<Event>,
    menus_on_bar: bool,
    menus_sig: String,
    glass_done: bool,
    hidden: bool,
    account: Option<Account>,
    title: String,
    /// 3-layer startup: frames drawn so far, time of the first frame, layer 3 done
    frames: u32,
    first_at: f64,
    layer3_done: bool,
}

/// Start the app with the LEE window frame.
pub fn run<A: LeeApp>(title: &str) -> eframe::Result<()> {
    let _ = TITLE.set(title.to_string());
    if !preview() {
        single_instance(title);
    }
    let lang = prefs_get("lang").filter(|s| !s.is_empty()).unwrap_or_else(|| {
        let d = dock_lang();
        if d.is_empty() { "en".into() } else { d }
    });
    set_lang(&lang);
    apply_theme_mode(&prefs_get("theme").unwrap_or_else(|| "auto".into()));
    // layer 1: startup shell right away (snapshot of the last run, or a drawn shell)
    #[cfg(windows)]
    if !preview() && !phone() {
        let k = splash_key(title);
        splash::set_corner(26.0);
        splash::show_named(&k, title, splash::opening());
        let _ = SPLASH_KEY.set(k);
    }
    std::thread::spawn(|| trim_cache(&cache_dir(), 512 * 1024 * 1024));
    // standard Lee frame: the rectangle Lee Dock writes (ratio 1510:857 on every screen); without Lee Dock:
    // 89% x 94% of the free work area, centred
    let s = dpi_scale();
    let (x, y, aw, ah, w, h) = match app_rect() {
        Some((rx, ry, rw, rh)) => (rx / s, ry / s, rw / s, rh / s, rw / s, rh / s),
        None => {
            let (x, y, aw, ah) = work_area();
            let (x, y, aw, ah) = (x / s, y / s, aw / s, ah / s - dock_reserve());
            (x, y, aw, ah, (aw * 0.89).max(720.0), (ah * 0.94).max(480.0))
        }
    };
    let mut vp = egui::ViewportBuilder::default()
        .with_title(title)
        .with_decorations(false)
        .with_transparent(true)
        .with_min_inner_size([720.0, 480.0])
        .with_inner_size([w, h]);
    if !preview() {
        vp = vp.with_position(Pos2::new(x + (aw - w) / 2.0, y + (ah - h) / 2.0));
    }
    let opts = eframe::NativeOptions { viewport: vp, ..Default::default() };
    let t = title.to_string();
    eframe::run_native(
        title,
        opts,
        Box::new(move |cc| {
            load_fonts(&cc.egui_ctx, &lang);
            style(&cc.egui_ctx);
            let events = watch(cc.egui_ctx.clone());
            Ok(Box::new(Host { app: A::new(&cc.egui_ctx), events, menus_on_bar: false, menus_sig: String::new(), glass_done: false, hidden: false, account: None, title: t, frames: 0, first_at: 0.0, layer3_done: false }))
        }),
    )
}

impl<A: LeeApp> Host<A> {
    fn change_lang(&mut self, ctx: &egui::Context, code: &str, save: bool) {
        if save {
            prefs_set("lang", code);
        }
        set_lang(code);
        load_fonts(ctx, code);
        self.menus_sig.clear();
    }

    fn publish(&mut self) {
        let json = menu_json(&self.app.menus());
        let sig = json.to_string();
        if sig == self.menus_sig {
            return;
        }
        self.menus_sig = sig.clone();
        self.menus_on_bar = false;
        if bar_alive() {
            let dir = dock_dir().join("menus");
            let _ = std::fs::create_dir_all(&dir);
            let f = dir.join(format!("{}.json", std::process::id()));
            let tmp = f.with_extension("json.tmp");
            self.menus_on_bar = std::fs::write(&tmp, sig).and_then(|_| std::fs::rename(&tmp, &f)).is_ok();
        }
    }

    fn run_menu(&mut self, id: &str, ctx: &egui::Context) {
        match id {
            "lee.about" => show_about(),
            "lee.quit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => self.app.on_menu(id, ctx),
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        let th = theme();
        let sa = safe_area();
        egui::TopBottomPanel::top("lee-bar").exact_height(44.0 + sa.top).frame(egui::Frame::none().inner_margin(egui::Margin { left: 16.0 + sa.left, right: 12.0 + sa.right, top: sa.top, bottom: 0.0 })).show(ctx, |ui| {
            let bar = ui.max_rect();
            // drag region (whole bar background)
            let drag = ui.interact(bar, ui.id().with("drag"), Sense::click_and_drag());
            if drag.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if drag.double_clicked() {
                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
            }
            ui.horizontal_centered(|ui| {
                if !phone() {
                // traffic lights
                let lights = [(Color32::from_rgb(255, 95, 87), "×"), (Color32::from_rgb(254, 188, 46), "–"), (Color32::from_rgb(40, 200, 64), "+")];
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(12.0 * 3.0 + 16.0, 14.0), Sense::hover());
                let hovered = resp.hovered() || ui.rect_contains_pointer(rect);
                for (i, (c, sym)) in lights.iter().enumerate() {
                    let center = Pos2::new(rect.left() + 6.0 + i as f32 * 20.0, rect.center().y);
                    let r = Rect::from_center_size(center, Vec2::splat(12.0));
                    let b = ui.interact(r, ui.id().with(("light", i)), Sense::click());
                    ui.painter().circle_filled(center, 6.0, *c);
                    if hovered {
                        ui.painter().text(center, egui::Align2::CENTER_CENTER, *sym, egui::FontId::proportional(10.0), Color32::from_rgba_unmultiplied(70, 20, 0, 190));
                    }
                    if b.clicked() {
                        match i {
                            0 => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                            1 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                            _ => {
                                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
                            }
                        }
                    }
                }
                ui.add_space(6.0);
                }
                ui.label(RichText::new(&self.title).size(13.0).strong().color(th.text2));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Lee account avatar (far right) - shared with LEE Dock / leedock.net
                    if app_info().get("avatar").and_then(|v| v.as_bool()) != Some(false) {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                        account_avatar(ui, r, &mut self.account);
                        ui.add_space(6.0);
                    }
                    // language + theme: one LEE Dock pill
                    let cur = lang();
                    let mut pick: Option<&str> = None;
                    let mut flip = false;
                    pill(ui, |ui| {
                    ui.menu_button(RichText::new("🌐").size(15.0), |ui| {
                        for (code, name, _) in LANGS.iter() {
                            if ui.selectable_label(cur == *code, *name).clicked() {
                                pick = Some(code);
                                ui.close_menu();
                            }
                        }
                    })
                    .response
                    .on_hover_text(kit("lang"));
                    pill_div(ui);
                    if ui.add(egui::Button::new(RichText::new(if th.dark { "☀" } else { "🌙" }).size(15.0)).frame(false)).on_hover_text(kit("theme")).clicked() {
                        flip = true;
                    }
                    });
                    if let Some(code) = pick {
                        self.change_lang(ctx, code, true);
                    }
                    // theme
                    if flip {
                        let next = if th.dark { "light" } else { "dark" };
                        prefs_set("theme", next);
                        apply_theme_mode(next);
                        style(ctx);
                        self.glass_done = false;
                    }
                    ui.add_space(4.0);
                    self.app.top_actions(ui);
                });
            });
        });
        if !self.menus_on_bar {
            let menus = self.app.menus();
            if !menus.is_empty() {
                let mut clicked: Option<String> = None;
                egui::TopBottomPanel::top("lee-menubar").exact_height(28.0).frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(10.0, 0.0))).show(ctx, |ui| {
                    egui::menu::bar(ui, |ui| {
                        fn items(ui: &mut egui::Ui, list: &[Item], clicked: &mut Option<String>) {
                            for it in list {
                                if it.sep {
                                    ui.separator();
                                } else if !it.children.is_empty() {
                                    ui.menu_button(t(&it.label), |ui| items(ui, &it.children, clicked));
                                } else {
                                    let text = if it.check { format!("✓ {}", t(&it.label)) } else { t(&it.label) };
                                    let b = egui::Button::new(text).shortcut_text(it.shortcut.clone());
                                    if ui.add_enabled(it.enabled, b).clicked() {
                                        *clicked = Some(it.id.clone());
                                        ui.close_menu();
                                    }
                                }
                            }
                        }
                        for m in &menus {
                            ui.menu_button(t(&m.title), |ui| items(ui, &m.items, &mut clicked));
                        }
                    });
                });
                if let Some(id) = clicked {
                    self.run_menu(&id, ctx);
                }
            }
        }
    }

    fn about(&mut self, ctx: &egui::Context) {
        let open = ABOUT.read().map(|a| *a).unwrap_or(false);
        if !open {
            return;
        }
        let th = theme();
        let mut close = false;
        egui::Window::new("lee-about").title_bar(false).resizable(false).collapsible(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).fixed_size([300.0, 0.0]).show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(&self.title).size(19.0).strong());
                let info = app_info();
                let s = |k: &str| info.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                let ver = if s("version").is_empty() { env!("CARGO_PKG_VERSION").to_string() } else { s("version") };
                ui.label(RichText::new(format!("{} {}", kit("version"), ver)).size(12.5).color(th.text2));
                if !s("description").is_empty() {
                    ui.add_space(10.0);
                    ui.label(RichText::new(s("description")).size(13.5));
                }
                ui.add_space(10.0);
                if !s("developer").is_empty() {
                    ui.label(RichText::new(s("developer")).size(14.0).strong());
                }
                if !s("email").is_empty() {
                    ui.label(RichText::new(s("email")).color(th.text2));
                }
                if !s("website").is_empty() {
                    ui.label(RichText::new(s("website")).color(th.accent));
                }
                ui.add_space(12.0);
                if ui.add(egui::Button::new(RichText::new(kit("close")).color(th.on_accent)).fill(th.accent)).clicked() {
                    close = true;
                }
                ui.add_space(4.0);
            });
        });
        if close {
            if let Ok(mut a) = ABOUT.write() {
                *a = false;
            }
        }
    }
}

impl<A: LeeApp> eframe::App for Host<A> {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.glass_done {
            self.glass_done = glass(&self.title, theme().dark);
            if self.glass_done {
                // real window is up: hide the startup shell; snapshot after layer 2 (app_ready) or at the latest after 10 s
                #[cfg(windows)]
                {
                    splash::close(250);
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_secs(10));
                        app_ready();
                    });
                }
            }
        }
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                Event::Menu(id) => self.run_menu(&id, ctx),
                Event::DockLang(l) => {
                    if prefs_get("lang").map_or(true, |s| s.is_empty()) {
                        self.change_lang(ctx, &l, false);
                    }
                }
            }
        }
        // hidden (minimized): efficiency mode + return unused memory
        let min = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if min != self.hidden {
            self.hidden = min;
            eco(min);
        }
        self.publish();
        let th = theme();
        // window body: Lee squircle corners (26 px, like Lee Finder); square when maximized / full screen / phone
        let square = phone() || ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false));
        let bg = ctx.layer_painter(egui::LayerId::background());
        if square {
            bg.rect_filled(ctx.screen_rect(), 0.0, th.bg);
        } else {
            bg.add(squircle(ctx.screen_rect(), 26.0, th.bg));
        }
        self.top_bar(ctx);
        // 3-layer startup: frame 1 = frame + top bar only; frame 2 = layer 2; ~1.5 s later = layer 3
        self.frames = self.frames.saturating_add(1);
        let now = ctx.input(|i| i.time);
        if self.frames == 1 {
            self.first_at = now;
            ctx.request_repaint();
            self.about(ctx);
            return;
        }
        if self.frames == 2 {
            self.app.layer2(ctx);
        }
        if !self.layer3_done {
            if now - self.first_at >= 1.5 {
                self.layer3_done = true;
                self.app.layer3(ctx);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(300));
            }
        }
        let sa = safe_area();
        if sa.bottom > 0.0 {
            egui::TopBottomPanel::bottom("lee-safe-bottom").exact_height(sa.bottom).show_separator_line(false).frame(egui::Frame::none()).show(ctx, |_| {});
        }
        egui::CentralPanel::default().frame(egui::Frame::none().inner_margin(egui::Margin { left: sa.left, right: sa.right, top: 0.0, bottom: 0.0 })).show(ctx, |ui| self.app.ui(ui));
        if preview() && phone() {
            sim_phone_bars(ctx, sa);
        }
        self.about(ctx);
    }
}

/// Lee App Toolkit preview only: simulated phone status bar + gesture bar drawn over the app (like a real phone).
fn sim_phone_bars(ctx: &egui::Context, sa: egui::Margin) {
    let th = theme();
    let scr = ctx.screen_rect();
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("lee-sim-phone")));
    if sa.top > 0.0 {
        let cy = scr.top() + sa.top / 2.0;
        p.text(Pos2::new(scr.left() + 20.0, cy), egui::Align2::LEFT_CENTER, "9:41", egui::FontId::proportional(13.0), th.text);
        p.circle_filled(Pos2::new(scr.center().x, cy), 5.5, Color32::BLACK);
        // battery
        let b = Rect::from_min_size(Pos2::new(scr.right() - 42.0, cy - 5.5), Vec2::new(22.0, 11.0));
        p.rect_stroke(b, 3.0, egui::Stroke::new(1.0_f32, th.text));
        p.rect_filled(Rect::from_min_size(b.min + Vec2::new(2.0, 2.0), Vec2::new(15.0, 7.0)), 1.5, th.text);
        p.rect_filled(Rect::from_min_size(Pos2::new(b.right() + 1.0, cy - 2.0), Vec2::new(2.0, 4.0)), 1.0, th.text);
        // signal
        for i in 0..4 {
            let h = 4.0 + i as f32 * 2.7;
            p.rect_filled(Rect::from_min_size(Pos2::new(scr.right() - 70.0 + i as f32 * 5.0, cy + 6.0 - h), Vec2::new(3.0, h)), 1.0, th.text);
        }
    }
    if sa.bottom > 0.0 {
        let w = scr.width() * 0.34;
        let r = Rect::from_center_size(Pos2::new(scr.center().x, scr.bottom() - sa.bottom / 2.0), Vec2::new(w, 4.0));
        p.rect_filled(r, 2.0, th.text.gamma_multiply(0.55));
    }
}

/// Project settings written by Lee App Toolkit (app-info.json in the project root): name, description, version, developer.
pub fn app_info() -> &'static serde_json::Value {
    static INFO: OnceLock<serde_json::Value> = OnceLock::new();
    INFO.get_or_init(|| serde_json::from_str(include_str!("../../app-info.json")).unwrap_or(serde_json::Value::Null))
}


/// Lee squircle (continuous corners like Lee Finder / macOS): each corner is a superellipse arc that eases into the
/// straight edge (no visible "kink" like a plain circle). Anti-aliased by egui feathering.
pub fn squircle(r: Rect, radius: f32, fill: Color32) -> egui::Shape {
    let rad = radius.min(r.width() / 2.0).min(r.height() / 2.0).max(0.0);
    if rad < 0.5 {
        return egui::Shape::rect_filled(r, 0.0, fill);
    }
    // corner box a bit larger than the radius (smoothing), superellipse exponent ~5
    let c = (rad * 1.28).min(r.width() / 2.0).min(r.height() / 2.0);
    let n = 5.0_f32;
    let steps = 14;
    let mut pts: Vec<Pos2> = Vec::with_capacity(4 * (steps + 1));
    // centre of each corner box and the quadrant signs, clockwise from top-right
    let corners = [(r.right() - c, r.top() + c, 1.0, -1.0), (r.right() - c, r.bottom() - c, 1.0, 1.0), (r.left() + c, r.bottom() - c, -1.0, 1.0), (r.left() + c, r.top() + c, -1.0, -1.0)];
    for (k, (cx, cy, sx, sy)) in corners.iter().enumerate() {
        for i in 0..=steps {
            // angle from the "previous" edge to the next edge of this quadrant
            let t = i as f32 / steps as f32 * std::f32::consts::FRAC_PI_2;
            let (a, b) = match k {
                0 => (t.sin(), t.cos()),
                1 => (t.cos(), t.sin()),
                2 => (t.sin(), t.cos()),
                _ => (t.cos(), t.sin()),
            };
            let x = a.powf(2.0 / n) * c;
            let y = b.powf(2.0 / n) * c;
            pts.push(Pos2::new(cx + sx * x, cy + sy * y));
        }
    }
    egui::Shape::convex_polygon(pts, fill, Stroke::NONE)
}
