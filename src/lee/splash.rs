// Lee kit: layer-1 startup shell (snapshot of the app window, ratio 1510:857, scaled uniformly; drawn shell otherwise).
// Do not edit.
//! Lee: khung giao dien hien NGAY khi bam mo app (Windows), truoc khi bo ve GPU, font, thu vien nap xong.
//!
//! Khung la anh chup giao dien that cua app o lan mo truoc (giong man hinh khoi dong kieu dien thoai / macOS):
//! bam mo la thay ngay giao dien giong het app, phan nang nap sau roi cua so that thay vao dung cho, khong thay giat.
//!  - [`show`]: hien khung o luong rieng (cua so Win32 sieu nhe). Co anh chup -> ve anh; chua co (lan dau) -> ve khung toi
//!    gian (thanh tren, 3 cham kieu macOS, ten app, "Dang mo...").
//!  - [`close`]: cua so that da ve xong -> khung cho them mot chut (Lee Dock dat lai vi tri cua so) roi tat.
//!  - [`capture_later`]: vai giay sau khi app mo xong, chup lai giao dien that (luong rieng, khong lam cham app) cho lan mo sau.
//!  - Tu dong: khung tu theo doi, thay cua so that cua app hien len (eframe chi hien cua so sau khi ve xong khung dau) thi
//!    cho 450 ms (Lee Dock dat cua so dung cho) roi tat, va hen chup giao dien sau 6 giay -> moi app chi can goi [`show`].
//!
//! Vi tri: dung vung Lee Dock ghi san (`%LOCALAPPDATA%\LEE\Dock\app-rect.txt`). Anh chup: `%LOCALAPPDATA%\LEE\Splash\<app>.bmp`.
//! Anh chup khac ty le voi vung cua so (nguoi dung doi co man hinh...) thi dung khung toi gian, khong bi meo.


#![allow(unsafe_op_in_unsafe_fn)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows_sys::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse,
    EndPaint, FillRect, GetDC, GetDIBits, GetObjectW, GetStockObject, ReleaseDC, SelectObject, SetBkMode, SetBrushOrgEx, SetStretchBltMode,
    SetTextColor, StretchBlt, UpdateWindow, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    HALFTONE, HBITMAP, NULL_PEN, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowRect,
    GetPropW, GetWindowLongW, GetWindowThreadProcessId, IsIconic, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT, IsWindowVisible, KillTimer, LoadCursorW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetTimer, SetWindowLongPtrW, ShowWindow, SystemParametersInfoW, TranslateMessage, GWLP_USERDATA, IDC_APPSTARTING, IMAGE_BITMAP,
    LR_CREATEDIBSECTION, LR_LOADFROMFILE, MA_NOACTIVATE, MSG, SPI_GETWORKAREA, SW_SHOWNOACTIVATE, WM_APP, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND,
    WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

static SPLASH: AtomicIsize = AtomicIsize::new(0);
static CLOSED: AtomicBool = AtomicBool::new(false);
static CAPTURE: AtomicBool = AtomicBool::new(false);
static APP: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// ban kinh goc khung (dip); 0 = goc bo mac dinh cua Windows 11
static CORNER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Goc khung tam cung ban kinh voi cua so that (chuan Lee Dock moi: 26). Goi truoc [`show`].
pub fn set_corner(dip: f32) {
    CORNER.store(dip.to_bits(), Ordering::Relaxed);
}

/// "Dang mo..." theo ngon ngu Lee (Cai dat cua Lee Dock moi, roi Lee Dock cu, roi tieng Anh).
pub fn opening() -> &'static str {
    let code = lang_code();
    match code.as_str() {
        "vi" => "\u{110}ang m\u{1EDF}\u{2026}",
        "zh-CN" => "\u{6B63}\u{5728}\u{6253}\u{5F00}\u{2026}",
        "hi" => "\u{916}\u{941}\u{932} \u{930}\u{939}\u{93E} \u{939}\u{948}\u{2026}",
        "ru" => "\u{41E}\u{442}\u{43A}\u{440}\u{44B}\u{432}\u{430}\u{435}\u{442}\u{441}\u{44F}\u{2026}",
        "pt-BR" => "Abrindo\u{2026}",
        "ja" => "\u{958B}\u{3044}\u{3066}\u{3044}\u{307E}\u{3059}\u{2026}",
        "de" => "Wird ge\u{F6}ffnet\u{2026}",
        "id" => "Membuka\u{2026}",
        _ => "Opening\u{2026}",
    }
}

fn lang_code() -> String {
    let Some(root) = std::env::var_os("LOCALAPPDATA").map(|d| std::path::Path::new(&d).join("LEE")) else { return "en".into() };
    for (f, key) in [(root.join("DockNext").join("settings.json"), "\"language\""), (root.join("Dock").join("settings.json"), "\"Language\"")] {
        let Ok(t) = std::fs::read_to_string(&f) else { continue };
        // doc gia tri "key": "xx" (khong can thu vien JSON)
        if let Some(i) = t.find(key) {
            let rest = &t[i + key.len()..];
            if let Some(a) = rest.find('"') {
                let rest = &rest[a + 1..];
                if let Some(b) = rest.find('"') {
                    let c = rest[..b].to_lowercase();
                    let pick = ["vi", "zh-cn", "hi", "ru", "pt-br", "ja", "de", "id", "en"].iter().find(|x| c == **x || c.starts_with(&x[..2]));
                    if let Some(p) = pick {
                        return match *p { "zh-cn" => "zh-CN".into(), "pt-br" => "pt-BR".into(), x => x.into() };
                    }
                }
            }
        }
    }
    "en".into()
}
const WM_LEE_CLOSE: u32 = WM_APP + 41;
const TIMER_SAFETY: usize = 1;
const TIMER_CLOSE: usize = 2;
const TIMER_WATCH: usize = 3;
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = 2;

struct Texts {
    title: Vec<u16>,
    sub: Vec<u16>,
    snap: HBITMAP, // anh chup lan truoc (0 = chua co / khac ty le)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

/// Ten tep an toan cho anh chup cua app.
fn snap_path(app: &str) -> Option<PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")?;
    let name: String = app.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    Some(std::path::Path::new(&dir).join("LEE").join("Splash").join(format!("{name}.bmp")))
}

/// Hien khung (khong chan luong chinh). Goi som nhat co the trong `main`. `title` cung la ten anh chup cua app.
pub fn show(title: &str, subtitle: &str) {
    let app = title.to_string();
    let _ = APP.set(app.clone());
    let texts = (wide(title), wide(subtitle));
    let _ = std::thread::Builder::new().name("lee-splash".into()).spawn(move || unsafe { run(&app, texts) });
}

/// Nhu [`show`] nhung ten anh chup rieng (`snap`, vd. kem phien ban + ngon ngu) va chu hien tren khung toi gian (`title`).
pub fn show_named(snap: &str, title: &str, subtitle: &str) {
    let app = snap.to_string();
    let _ = APP.set(app.clone());
    let texts = (wide(title), wide(subtitle));
    let _ = std::thread::Builder::new().name("lee-splash".into()).spawn(move || unsafe { run(&app, texts) });
}

/// Cua so that da ve xong: khung cho them `delay_ms` (de Lee Dock dat cua so dung cho) roi dong.
pub fn close(delay_ms: u32) {
    CLOSED.store(true, Ordering::SeqCst);
    let h = SPLASH.load(Ordering::SeqCst);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, WM_LEE_CLOSE, delay_ms as WPARAM, 0) };
    }
}

/// Sau `delay_ms`, chup giao dien that cua app (cua so lon nhat cua tien trinh nay) lam khung cho lan mo sau. Luong rieng.
pub fn capture_later(app: &str, delay_ms: u32) {
    if CAPTURE.swap(true, Ordering::SeqCst) {
        return; // moi lan chay chup 1 lan
    }
    let app = app.to_string();
    let _ = std::thread::Builder::new().name("lee-splash-capture".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms as u64));
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            if let (Some(hwnd), Some(path)) = (main_window(), snap_path(&app)) {
                let _ = capture(hwnd, &path);
            }
        }
    });
}

/// Vung cua so that: do Lee Dock ghi san (x y rong cao, pixel man hinh); khong co thi 89% x 94% vung lam viec, nam giua.
fn target_rect() -> (i32, i32, i32, i32) {
    if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
        let p = std::path::Path::new(&dir).join("LEE").join("Dock").join("app-rect.txt");
        if let Ok(s) = std::fs::read_to_string(p) {
            let v: Vec<i32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if v.len() >= 4 && v[2] > 200 && v[3] > 150 {
                return (v[0], v[1], v[2], v[3]);
            }
        }
    }
    let mut wa = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0) };
    let (aw, ah) = (wa.right - wa.left, wa.bottom - wa.top);
    let (w, h) = ((aw as f64 * 0.89) as i32, (ah as f64 * 0.94) as i32);
    (wa.left + (aw - w) / 2, wa.top + (ah - h) / 2, w, h)
}

/// Nap anh chup; khac ty le voi vung cua so qua 3% thi bo (ve khung toi gian, khong de anh bi meo).
unsafe fn load_snap(app: &str, w: i32, h: i32) -> HBITMAP {
    let Some(path) = snap_path(app) else { return null_mut() };
    if !path.exists() {
        return null_mut();
    }
    let wp = wide(&path.to_string_lossy());
    let hb = LoadImageW(null_mut(), wp.as_ptr(), IMAGE_BITMAP, 0, 0, LR_LOADFROMFILE | LR_CREATEDIBSECTION) as HBITMAP;
    if hb.is_null() {
        return null_mut();
    }
    let mut bm: BITMAP = std::mem::zeroed();
    GetObjectW(hb, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut BITMAP as *mut c_void);
    let (a, b) = (bm.bmWidth as f64 / bm.bmHeight.max(1) as f64, w as f64 / h.max(1) as f64);
    if bm.bmWidth < 200 || (a - b).abs() / b > 0.03 {
        DeleteObject(hb);
        return null_mut();
    }
    hb
}

unsafe fn run(app: &str, texts: (Vec<u16>, Vec<u16>)) {
    if CLOSED.load(Ordering::SeqCst) {
        return;
    }
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let hinst = GetModuleHandleW(null());
    let class = wide("LeeAppSplash");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: null_mut(),
        hCursor: LoadCursorW(null_mut(), IDC_APPSTARTING),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: class.as_ptr(),
    };
    RegisterClassW(&wc);
    let (x, y, w, h) = target_rect();
    let data = Box::into_raw(Box::new(Texts { title: texts.0, sub: texts.1, snap: load_snap(app, w, h) }));
    // TOPMOST: khung nằm trên cửa sổ thật cho tới khi tắt - che đoạn cửa sổ thật đã hiện nhưng chưa vẽ khung đầu (màu đen ~0,3 s)
    let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, class.as_ptr(), (*data).title.as_ptr(), WS_POPUP, x, y, w, h, null_mut(), null_mut(), hinst, null());
    if hwnd.is_null() {
        let d = Box::from_raw(data);
        if !d.snap.is_null() {
            DeleteObject(d.snap);
        }
        return;
    }
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, data as isize);
    let dip = f32::from_bits(CORNER.load(Ordering::Relaxed));
    if dip > 0.0 {
        // goc bang cua so that (chuan Lee Dock moi): Windows khong bo, cat vung bo goc theo DPI
        let none: u32 = 1; // DWMWCP_DONOTROUND
        DwmSetWindowAttribute(hwnd, 33, &none as *const u32 as *const c_void, 4);
        let r = (dip * GetDpiForWindow(hwnd).max(96) as f32 / 96.0).round() as i32;
        let rgn = windows_sys::Win32::Graphics::Gdi::CreateRoundRectRgn(0, 0, w + 1, h + 1, r * 2, r * 2);
        windows_sys::Win32::Graphics::Gdi::SetWindowRgn(hwnd, rgn, 1);
    } else {
        let round: u32 = 2; // DWMWCP_ROUND
        DwmSetWindowAttribute(hwnd, 33, &round as *const u32 as *const c_void, 4);
    }
    let dark: u32 = 1;
    DwmSetWindowAttribute(hwnd, 20, &dark as *const u32 as *const c_void, 4);
    SPLASH.store(hwnd as isize, Ordering::SeqCst);
    // an toan: app loi khong goi close thi khung tu tat sau 20 giay
    SetTimer(hwnd, TIMER_SAFETY, 20_000, None);
    // tu dong: cua so that hien len -> tat khung
    SetTimer(hwnd, TIMER_WATCH, 50, None);
    if CLOSED.load(Ordering::SeqCst) {
        PostMessageW(hwnd, WM_LEE_CLOSE, 0, 0);
    }
    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    UpdateWindow(hwnd);
    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    SPLASH.store(0, Ordering::SeqCst);
    let d = Box::from_raw(data);
    if !d.snap.is_null() {
        DeleteObject(d.snap);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_TIMER if wp == TIMER_WATCH => {
            if main_window().is_some() {
                KillTimer(hwnd, TIMER_WATCH);
                PostMessageW(hwnd, WM_LEE_CLOSE, 450, 0);
                if let Some(app) = APP.get() {
                    capture_later(app, 6000);
                }
            }
            0
        }
        WM_LEE_CLOSE => {
            KillTimer(hwnd, TIMER_SAFETY);
            KillTimer(hwnd, TIMER_WATCH);
            if wp == 0 {
                DestroyWindow(hwnd);
            } else {
                SetTimer(hwnd, TIMER_CLOSE, wp as u32, None);
            }
            0
        }
        WM_TIMER | WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    let texts = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Texts);
    if !texts.snap.is_null() {
        // anh chup giao dien that lan truoc: giong het app
        let mem = CreateCompatibleDC(hdc);
        let old = SelectObject(mem, texts.snap);
        let mut bm: BITMAP = std::mem::zeroed();
        GetObjectW(texts.snap, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut BITMAP as *mut c_void);
        let (cw, ch) = (rc.right - rc.left, rc.bottom - rc.top);
        if bm.bmWidth == cw && bm.bmHeight.abs() == ch {
            BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
        } else {
            SetStretchBltMode(hdc, HALFTONE);
            SetBrushOrgEx(hdc, 0, 0, null_mut());
            StretchBlt(hdc, 0, 0, cw, ch, mem, 0, 0, bm.bmWidth, bm.bmHeight.abs(), SRCCOPY);
        }
        SelectObject(mem, old);
        DeleteDC(mem);
        EndPaint(hwnd, &ps);
        return;
    }
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let px = |v: i32| v * dpi / 96;
    // lan dau (chua co anh chup): than cua so + thanh tren (cung mau giao dien toi cua app)
    let body = CreateSolidBrush(rgb(0x1E, 0x1E, 0x21));
    FillRect(hdc, &rc, body);
    DeleteObject(body);
    let bar_h = px(40);
    let bar = RECT { left: rc.left, top: rc.top, right: rc.right, bottom: rc.top + bar_h };
    let bar_brush = CreateSolidBrush(rgb(0x2A, 0x2A, 0x2E));
    FillRect(hdc, &bar, bar_brush);
    DeleteObject(bar_brush);
    // 3 nut kieu macOS (mau xam: chua san sang)
    let dot = CreateSolidBrush(rgb(0x4A, 0x4A, 0x50));
    let old_brush = SelectObject(hdc, dot);
    let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
    let (r, cy) = (px(6), bar_h / 2);
    for i in 0..3 {
        let cx = px(20) + i * px(20);
        Ellipse(hdc, cx - r, cy - r, cx + r + 1, cy + r + 1);
    }
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    DeleteObject(dot);
    // chu: ten app tren thanh, "Dang mo..." giua than
    SetBkMode(hdc, TRANSPARENT as _);
    let face = wide("Segoe UI Variable Text");
    let font_title = CreateFontW(-px(14), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
    let old_font = SelectObject(hdc, font_title);
    SetTextColor(hdc, rgb(0xE8, 0xE8, 0xEC));
    let mut title_rc = bar;
    DrawTextW(hdc, texts.title.as_ptr(), -1, &mut title_rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    let font_sub = CreateFontW(-px(13), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
    SelectObject(hdc, font_sub);
    SetTextColor(hdc, rgb(0x8E, 0x8E, 0x96));
    let mut sub_rc = RECT { left: rc.left, top: bar.bottom, right: rc.right, bottom: rc.bottom };
    DrawTextW(hdc, texts.sub.as_ptr(), -1, &mut sub_rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    SelectObject(hdc, old_font);
    DeleteObject(font_title);
    DeleteObject(font_sub);
    EndPaint(hwnd, &ps);
}

// ------------------------------------------------------------------ chup giao dien that
struct Find {
    pid: u32,
    best: HWND,
    area: i64,
}

unsafe extern "system" fn enum_cb(h: HWND, lp: LPARAM) -> BOOL {
    let f = &mut *(lp as *mut Find);
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, &mut pid);
    if pid != f.pid || IsWindowVisible(h) == 0 || IsIconic(h) != 0 || h as isize == SPLASH.load(Ordering::SeqCst) {
        return 1;
    }
    let mut r: RECT = std::mem::zeroed();
    if GetWindowRect(h, &mut r) == 0 {
        return 1;
    }
    // bỏ cửa sổ bóng đổ riêng của khung Lee (phân lớp / xuyên chuột / công cụ, lớn hơn cửa sổ chính vì có lề bóng):
    // chọn nhầm nó thì ảnh chụp toàn đen -> không bao giờ cập nhật ảnh khung
    let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    if ex & (WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0 || (ex & WS_EX_LAYERED != 0 && ex & WS_EX_TRANSPARENT != 0) {
        return 1;
    }
    let self_frame: Vec<u16> = "Lee.SelfFrame\0".encode_utf16().collect();
    let lee = !GetPropW(h, self_frame.as_ptr()).is_null();
    // cửa sổ chính khung Lee luôn được chọn trước
    let area = (r.right - r.left) as i64 * (r.bottom - r.top) as i64 + if lee { 1 << 40 } else { 0 };
    if area > f.area {
        f.area = area;
        f.best = h;
    }
    1
}

/// Cua so lon nhat dang hien cua tien trinh nay (cua so chinh cua app).
unsafe fn main_window() -> Option<HWND> {
    let mut f = Find { pid: GetCurrentProcessId(), best: null_mut(), area: 0 };
    EnumWindows(Some(enum_cb), &mut f as *mut Find as LPARAM);
    (!f.best.is_null() && f.area > 200 * 150).then_some(f.best)
}

/// Chup phan nhin thay cua cua so (bo vien vo hinh cua Windows) ra tep BMP 32-bit.
unsafe fn capture(hwnd: HWND, path: &std::path::Path) -> Option<()> {
    let mut wr: RECT = std::mem::zeroed();
    if GetWindowRect(hwnd, &mut wr) == 0 {
        return None;
    }
    let mut vis: RECT = std::mem::zeroed();
    if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut vis as *mut RECT as *mut c_void, std::mem::size_of::<RECT>() as u32) != 0 {
        vis = wr;
    }
    let (ww, wh) = (wr.right - wr.left, wr.bottom - wr.top);
    let (vw, vh) = (vis.right - vis.left, vis.bottom - vis.top);
    if vw < 200 || vh < 150 || ww <= 0 || wh <= 0 {
        return None;
    }
    // chỉ lưu ảnh khi cửa sổ đang đúng tỉ lệ ô chuẩn (lần mở sau khung mới dùng được); đang phóng to thì giữ ảnh cũ
    let (_, _, tw, th) = target_rect();
    let (a, b) = (vw as f32 / vh as f32, tw as f32 / th.max(1) as f32);
    if (a - b).abs() / b > 0.03 {
        return None;
    }
    let screen = GetDC(null_mut());
    let full_dc = CreateCompatibleDC(screen);
    let full = CreateCompatibleBitmap(screen, ww, wh);
    let old_full = SelectObject(full_dc, full);
    let ok = PrintWindow(hwnd, full_dc, PW_RENDERFULLCONTENT) != 0;
    // cat phan nhin thay
    let out_dc = CreateCompatibleDC(screen);
    let out = CreateCompatibleBitmap(screen, vw, vh);
    let old_out = SelectObject(out_dc, out);
    BitBlt(out_dc, 0, 0, vw, vh, full_dc, vis.left - wr.left, vis.top - wr.top, SRCCOPY);
    SelectObject(out_dc, old_out);
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: vw,
        biHeight: vh, // duoi len (dang BMP chuan)
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    let mut pixels = vec![0u8; (vw * vh * 4) as usize];
    let lines = GetDIBits(out_dc, out, 0, vh as u32, pixels.as_mut_ptr() as *mut c_void, &mut bi, DIB_RGB_COLORS);
    SelectObject(full_dc, old_full);
    DeleteObject(full);
    DeleteObject(out);
    DeleteDC(full_dc);
    DeleteDC(out_dc);
    ReleaseDC(null_mut(), screen);
    if !ok || lines == 0 {
        return None;
    }
    // anh toan den (cua so chua ve / bi an) thi khong ghi de anh cu
    if pixels.chunks(4).step_by(97).all(|p| p[0] < 6 && p[1] < 6 && p[2] < 6) {
        return None;
    }
    for p in pixels.chunks_mut(4) {
        p[3] = 255;
    }
    let mut file = Vec::with_capacity(54 + pixels.len());
    let size = 54 + pixels.len() as u32;
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&size.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&54u32.to_le_bytes());
    file.extend_from_slice(&40u32.to_le_bytes());
    file.extend_from_slice(&vw.to_le_bytes());
    file.extend_from_slice(&vh.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&32u16.to_le_bytes());
    file.extend_from_slice(&[0u8; 24]);
    file.extend_from_slice(&pixels);
    std::fs::create_dir_all(path.parent()?).ok()?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &file).ok()?;
    std::fs::rename(&tmp, path).ok()?;
    Some(())
}
