#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod clipboard;
mod diag;
mod dib;
mod overlay;
mod picker;
mod settings;
mod ui_draw;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU16, AtomicU32, Ordering};
use std::sync::Mutex;

use settings::{tr, Hotkey, Shortcut};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO,
    NIIF_NOSOUND, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK,
    NOTIFYICONDATAW, NOTIFY_ICON_INFOTIP_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW,
    FindWindowW, GetSystemMetrics, RegisterWindowMessageW, SW_SHOWNORMAL, LoadImageW, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXSMICON, SM_CYSMICON,
    PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow, SetWindowsHookExW,
    TrackPopupMenu, TranslateMessage, UnhookWindowsHookEx, HHOOK, HICON, ICONINFO, KBDLLHOOKSTRUCT,
    MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, WH_KEYBOARD_LL, WM_APP, WM_COMMAND, WM_DESTROY, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONUP, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW,
};

const WM_TRAY_ICON: u32 = WM_APP + 1;
const WM_TRIGGER_SNIP: u32 = WM_APP + 2;
const WM_ALREADY_OPEN: u32 = WM_APP + 3;

// La version de pruebas (debug) puede convivir con la instalada.
const MAIN_CLASS: &str = if cfg!(debug_assertions) {
    "HdrSnipMainHiddenWndDebug"
} else {
    "HdrSnipMainHiddenWnd"
};
const MUTEX_NAME: &str = if cfg!(debug_assertions) {
    "Local\\HdrSnipSingleInstanceMutexDebug"
} else {
    "Local\\HdrSnipSingleInstanceMutex"
};

const CMD_CAPTURE_NOW: usize = 1001;
const CMD_TOGGLE_PAUSE: usize = 1002;
const CMD_EXIT: usize = 1003;
const CMD_CHANGE_KEY: usize = 1004;
const CMD_OPEN_FOLDER: usize = 1005;
const CMD_CHANGE_FOLDER: usize = 1006;
const CMD_AUTOSTART: usize = 1007;
const CMD_START_MENU: usize = 1008;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static OVERLAY_OPEN: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);
static SWALLOWED_VK: AtomicU16 = AtomicU16::new(0);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// Archivo que se muestra al pulsar el ultimo aviso.
static LAST_SAVED: Mutex<Option<PathBuf>> = Mutex::new(None);

fn is_key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0 }
}

/// Evita que se abra el menú Inicio (Win) o el de la ventana (Alt) al soltar la combinación.
fn mask_menu_keys() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0xE8),
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [key(Default::default()), key(KEYEVENTF_KEYUP)];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5 | 0xE8)
}

fn pressed_hotkey(kb: &KBDLLHOOKSTRUCT) -> Hotkey {
    let mut mods = 0;
    if is_key_down(VK_CONTROL) {
        mods |= settings::MOD_CTRL;
    }
    if is_key_down(VK_MENU) {
        mods |= settings::MOD_ALT;
    }
    if is_key_down(VK_SHIFT) {
        mods |= settings::MOD_SHIFT;
    }
    if is_key_down(VK_LWIN) || is_key_down(VK_RWIN) {
        mods |= settings::MOD_WIN;
    }
    Hotkey {
        vk: kb.vkCode as u16,
        mods,
        ext: kb.flags.0 & 0x01 != 0,
    }
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let vk = VIRTUAL_KEY(kb.vkCode as u16);

        if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && vk.0 != 0 {
            if SWALLOWED_VK
                .compare_exchange(vk.0, 0, Ordering::SeqCst, Ordering::Relaxed)
                .is_ok()
            {
                return LRESULT(1);
            }
        }

        if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
            && !is_modifier(vk.0)
            && picker::offer_key(pressed_hotkey(kb))
        {
            SWALLOWED_VK.store(vk.0, Ordering::SeqCst);
            mask_menu_keys();
            return LRESULT(1);
        }

        if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && overlay::offer_key(pressed_hotkey(kb)) {
            SWALLOWED_VK.store(vk.0, Ordering::SeqCst);
            return LRESULT(1);
        }

        if !PAUSED.load(Ordering::Relaxed)
            && !OVERLAY_OPEN.load(Ordering::Relaxed)
            && (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
        {
            let pressed = pressed_hotkey(kb);

            if settings::hotkey().matches(pressed) {
                SWALLOWED_VK.store(vk.0, Ordering::SeqCst);
                if pressed.mods & (settings::MOD_WIN | settings::MOD_ALT) != 0 {
                    mask_menu_keys();
                }
                let raw_hwnd = MAIN_HWND.load(Ordering::Relaxed);
                if raw_hwnd != 0 {
                    let _ = PostMessageW(
                        HWND(raw_hwnd as *mut _),
                        WM_TRIGGER_SNIP,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                return LRESULT(1);
            }
        }
    }
    let hook = HHOOK(HOOK_HANDLE.load(Ordering::Relaxed) as *mut _);
    CallNextHookEx(hook, code, wparam, lparam)
}

fn create_tray_icon() -> HICON {
    let w = 16usize;
    let h = 16usize;
    let mut bgra = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let border = x <= 1 || x >= w - 2 || y <= 1 || y >= h - 2;
            let inner_frame = (x == 4 || x == w - 5) && (y >= 4 && y <= h - 5)
                || (y == 4 || y == h - 5) && (x >= 4 && x <= w - 5);
            let center_dot = (x >= 7 && x <= 8) && (y >= 7 && y <= 8);
            if center_dot {
                bgra[i] = 0x24;
                bgra[i + 1] = 0xBF;
                bgra[i + 2] = 0xFB;
                bgra[i + 3] = 255;
            } else if inner_frame {
                bgra[i] = 0xFF;
                bgra[i + 1] = 0xFF;
                bgra[i + 2] = 0xFF;
                bgra[i + 3] = 255;
            } else if border {
                bgra[i] = 0xF8;
                bgra[i + 1] = 0xBD;
                bgra[i + 2] = 0x38;
                bgra[i + 3] = 255;
            } else {
                bgra[i] = 0x3A;
                bgra[i + 1] = 0x1E;
                bgra[i + 2] = 0x15;
                bgra[i + 3] = 255;
            }
        }
    }
    unsafe {
        let color_bmp = CreateBitmap(w as i32, h as i32, 1, 32, Some(bgra.as_ptr() as *const _));
        let mask_bits = vec![0u8; w * h / 8];
        let mask_bmp = CreateBitmap(
            w as i32,
            h as i32,
            1,
            1,
            Some(mask_bits.as_ptr() as *const _),
        );
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color_bmp);
        let _ = DeleteObject(mask_bmp);
        icon
    }
}

/// Icono incluido en el .exe (recurso 1); si falta, se usa el dibujado por codigo.
fn load_app_icon(hinst: HINSTANCE) -> HICON {
    unsafe {
        LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_else(|_| create_tray_icon())
    }
}

fn copy_wide(dst: &mut [u16], text: &str) {
    let max = dst.len() - 1;
    dst.fill(0);
    for (d, ch) in dst[..max].iter_mut().zip(text.encode_utf16()) {
        *d = ch;
    }
}

fn tray_tip() -> String {
    format!("HDR Snip: {}", settings::hotkey().name())
}

fn main_hwnd() -> HWND {
    HWND(MAIN_HWND.load(Ordering::Relaxed) as *mut _)
}

fn notify(title: &str, text: &str, kind: NOTIFY_ICON_INFOTIP_FLAGS, file: Option<PathBuf>) {
    *LAST_SAVED.lock().unwrap() = file;
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: main_hwnd(),
        uID: 1,
        uFlags: NIF_INFO,
        dwInfoFlags: kind,
        ..Default::default()
    };
    copy_wide(&mut nid.szInfoTitle, title);
    copy_wide(&mut nid.szInfo, text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn notify_ready(title: &str) {
    let text = format!(
        "{} {}. {}",
        tr("Para capturar, pulsa", "To capture, press"),
        settings::hotkey().name(),
        tr(
            "Clic derecho en el icono para ver las opciones.",
            "Right-click the icon for options."
        )
    );
    notify(title, &text, NIIF_INFO, None);
}

pub fn notify_saved(path: PathBuf, copied: bool) {
    let title = if copied {
        tr("Captura guardada y copiada", "Screenshot saved and copied")
    } else {
        tr(
            "Captura guardada, pero no se pudo copiar",
            "Screenshot saved, but not copied",
        )
    };
    let text = path.to_string_lossy().into_owned();
    notify(title, &text, NIIF_INFO | NIIF_NOSOUND, Some(path));
}

pub fn notify_save_failed() {
    notify(
        tr("No se pudo guardar la captura", "Could not save the screenshot"),
        tr(
            "Comprueba la carpeta y el espacio libre.",
            "Check the folder and the free disk space.",
        ),
        NIIF_WARNING,
        None,
    );
}

pub fn notify_copy_failed() {
    notify(
        tr("No se pudo copiar la captura", "Could not copy the screenshot"),
        tr(
            "Otro programa puede estar usando el portapapeles.",
            "Another program may be using the clipboard.",
        ),
        NIIF_WARNING,
        None,
    );
}

fn notify_settings_failed() {
    notify(
        tr("No se pudo guardar el ajuste", "Could not save the setting"),
        tr(
            "Volverá al valor anterior al cerrar el programa.",
            "It will be lost when the program closes.",
        ),
        NIIF_WARNING,
        None,
    );
}

pub fn hotkey_changed(saved: Result<(), String>) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: main_hwnd(),
        uID: 1,
        uFlags: NIF_TIP,
        ..Default::default()
    };
    copy_wide(&mut nid.szTip, &tray_tip());
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
    match saved {
        Ok(()) => notify_ready(tr("Tecla cambiada", "Key changed")),
        Err(_) => notify_settings_failed(),
    }
}

fn shell_open(file: &str, params: &str) {
    unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            &HSTRING::from(file),
            &HSTRING::from(params),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn show_last_saved() {
    let path = LAST_SAVED.lock().unwrap().clone();
    if let Some(p) = path {
        shell_open("explorer.exe", &format!("/select,\"{}\"", p.display()));
    }
}

fn open_captures_folder() {
    if let Some(dir) = settings::captures_dir() {
        let _ = std::fs::create_dir_all(&dir);
        shell_open("explorer.exe", &format!("\"{}\"", dir.display()));
    }
}

fn change_captures_folder(hwnd: HWND) {
    if let Some(dir) = settings::pick_folder(hwnd) {
        let text = dir.to_string_lossy().into_owned();
        match settings::set_captures_dir(dir) {
            Ok(()) => notify(
                tr("Carpeta cambiada", "Folder changed"),
                &text,
                NIIF_INFO | NIIF_NOSOUND,
                None,
            ),
            Err(_) => notify_settings_failed(),
        }
    }
}

fn toggle_shortcut(which: Shortcut) {
    let on = !which.exists();
    let result = which.set(on);
    match (which, result) {
        (_, Err(_)) => notify(
            tr(
                "No se pudo cambiar el acceso directo",
                "Could not change the shortcut",
            ),
            "HDR Snip",
            NIIF_WARNING,
            None,
        ),
        (Shortcut::StartMenu, Ok(())) if on => notify(
            tr("Añadido al menú Inicio", "Added to the Start menu"),
            tr(
                "Búscalo en Inicio, haz clic derecho y elige Anclar a Inicio.",
                "Find it in Start, right-click it and choose Pin to Start.",
            ),
            NIIF_INFO,
            None,
        ),
        _ => {}
    }
}

fn add_tray_icon(hwnd: HWND, icon: HICON) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY_ICON,
        hIcon: icon,
        ..Default::default()
    };
    copy_wide(&mut nid.szTip, &tray_tip());
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn remove_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn show_tray_menu(hwnd: HWND) {
    unsafe {
        if let Ok(menu) = CreatePopupMenu() {
            let (_, _, dev) = capture::target_monitor_under_cursor();
            let info = capture::query_display_hdr_info(&dev);
            let status_txt = if info.hdr_enabled {
                format!(
                    "HDR ON · {:.0} nits ({:.2}x → sRGB)\0",
                    info.sdr_white_nits, info.sdr_white_mult
                )
            } else {
                format!("{}\0", tr("Monitor SDR (captura estándar)", "SDR display (standard capture)"))
            };
            let status_w: Vec<u16> = status_txt.encode_utf16().collect();
            let cap_w = HSTRING::from(format!(
                "{} ({})",
                tr("Capturar ahora", "Capture now"),
                settings::hotkey().name()
            ));
            let pause_w = HSTRING::from(tr("Pausar tecla", "Pause hotkey"));
            let exit_w = HSTRING::from(tr("Salir", "Exit"));
            let key_w = HSTRING::from(tr("Cambiar tecla...", "Change key..."));
            let open_w = HSTRING::from(tr("Abrir carpeta de capturas", "Open screenshots folder"));
            let dir_w = HSTRING::from(tr("Cambiar carpeta...", "Change folder..."));
            let auto_w = HSTRING::from(tr("Iniciar con Windows", "Start with Windows"));
            let start_w = HSTRING::from(tr("Mostrar en el menú Inicio", "Show in Start menu"));

            let ver_w = HSTRING::from(format!("HDR Snip {}", diag::VERSION));
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &ver_w);
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(status_w.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_CAPTURE_NOW, PCWSTR(cap_w.as_ptr()));
            let pause_flags = MF_STRING
                | if PAUSED.load(Ordering::Relaxed) {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            let _ = AppendMenuW(
                menu,
                pause_flags,
                CMD_TOGGLE_PAUSE,
                PCWSTR(pause_w.as_ptr()),
            );
            let _ = AppendMenuW(menu, MF_STRING, CMD_CHANGE_KEY, &key_w);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_FOLDER, &open_w);
            let _ = AppendMenuW(menu, MF_STRING, CMD_CHANGE_FOLDER, &dir_w);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let check = |s: Shortcut| if s.exists() { MF_CHECKED } else { MF_UNCHECKED };
            let auto_flags = MF_STRING | check(Shortcut::Autostart);
            let _ = AppendMenuW(menu, auto_flags, CMD_AUTOSTART, &auto_w);
            let start_flags = MF_STRING | check(Shortcut::StartMenu);
            let _ = AppendMenuW(menu, start_flags, CMD_START_MENU, &start_w);
            let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, PCWSTR(exit_w.as_ptr()));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
        }
    }
}

fn trigger_snip() {
    if OVERLAY_OPEN.swap(true, Ordering::SeqCst) {
        return;
    }
    match capture::capture_active_monitor() {
        Ok(screen) => {
            diag::log(&format!(
                "captura abierta {}x{} hdr={} {:.0} ms",
                screen.width, screen.height, screen.hdr_info.hdr_enabled, screen.capture_ms
            ));
            overlay::show_overlay(screen, || {
                OVERLAY_OPEN.store(false, Ordering::SeqCst);
            });
        }
        Err(e) => {
            diag::log(&format!("no se pudo capturar: {e}"));
            OVERLAY_OPEN.store(false, Ordering::SeqCst);
            notify(
                tr("No se pudo capturar la pantalla", "Could not capture the screen"),
                tr("Prueba otra vez en unos segundos.", "Try again in a few seconds."),
                NIIF_WARNING,
                None,
            );
        }
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRIGGER_SNIP => {
            trigger_snip();
            LRESULT(0)
        }
        WM_TRAY_ICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP {
                show_tray_menu(hwnd);
            } else if ev == WM_LBUTTONUP {
                trigger_snip();
            } else if ev == NIN_BALLOONUSERCLICK {
                show_last_saved();
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            match cmd {
                CMD_CAPTURE_NOW => trigger_snip(),
                CMD_TOGGLE_PAUSE => {
                    let prev = PAUSED.load(Ordering::Relaxed);
                    PAUSED.store(!prev, Ordering::Relaxed);
                }
                CMD_CHANGE_KEY => {
                    picker::open(GetModuleHandleW(None).unwrap_or_default().into());
                }
                CMD_OPEN_FOLDER => open_captures_folder(),
                CMD_CHANGE_FOLDER => change_captures_folder(hwnd),
                CMD_AUTOSTART => toggle_shortcut(Shortcut::Autostart),
                CMD_START_MENU => toggle_shortcut(Shortcut::StartMenu),
                CMD_EXIT => {
                    remove_tray_icon(hwnd);
                    PostQuitMessage(0);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_tray_icon(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_ALREADY_OPEN => {
            notify_ready(tr("HDR Snip ya está abierto", "HDR Snip is already running"));
            LRESULT(0)
        }
        // El Explorador se reinicio: hay que volver a poner el icono.
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            add_tray_icon(hwnd, HICON(TRAY_ICON.load(Ordering::Relaxed) as *mut _));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // COM queda iniciado toda la vida del proceso. Si se apagara tras cada captura, Windows
        // podría descargar las DLL cuyas fábricas guarda `windows-core` y la siguiente fallaría.
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
    }

    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--test-ui" {
        let out_path = PathBuf::from(&args[2]);
        match capture::capture_active_monitor() {
            Ok(screen) => {
                if let Err(e) = overlay::render_ui_preview_png(screen, &out_path) {
                    eprintln!("PREVIEW_ERR: {e}");
                    std::process::exit(2);
                }
                println!("OK_PREVIEW {}", out_path.display());
                return;
            }
            Err(e) => {
                eprintln!("CAPTURE_ERR: {e:?}");
                std::process::exit(1);
            }
        }
    }
    if args.len() >= 3 && args[1] == "--test-capture" {
        let out_path = PathBuf::from(&args[2]);
        match capture::capture_active_monitor() {
            Ok(screen) => {
                let full = RECT {
                    left: 0,
                    top: 0,
                    right: screen.width as i32,
                    bottom: screen.height as i32,
                };
                if let Err(e) = clipboard::save_crop_png(&screen, full, &out_path) {
                    eprintln!("SAVE_ERR: {e}");
                    std::process::exit(2);
                }
                println!(
                    "OK {}x{} hdr={} sdr_nits={:.0} mult={:.2}x ms={:.1}",
                    screen.width,
                    screen.height,
                    screen.hdr_info.hdr_enabled,
                    screen.hdr_info.sdr_white_nits,
                    screen.hdr_info.sdr_white_mult,
                    screen.capture_ms
                );
                return;
            }
            Err(e) => {
                eprintln!("CAPTURE_ERR: {e:?}");
                std::process::exit(1);
            }
        }
    }

    let first_run = settings::load();
    let mutex_name = HSTRING::from(MUTEX_NAME);
    let class_name = HSTRING::from(MAIN_CLASS);
    let _mutex = unsafe { CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            if let Ok(other) = FindWindowW(&class_name, PCWSTR::null()) {
                let _ = PostMessageW(other, WM_ALREADY_OPEN, WPARAM(0), LPARAM(0));
            }
        }
        return;
    }

    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap_or_default().into() };
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(main_wnd_proc),
            hInstance: hinst,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);
    }

    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            Default::default(),
            0,
            0,
            0,
            0,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .expect("Failed to create hidden message window")
    };
    MAIN_HWND.store(hwnd.0 as isize, Ordering::SeqCst);

    let icon = load_app_icon(hinst);
    diag::install_crash_handlers();
    diag::log(&format!("--- abierto, version {}", diag::VERSION));
    TRAY_ICON.store(icon.0 as isize, Ordering::SeqCst);
    TASKBAR_CREATED.store(
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        Ordering::SeqCst,
    );
    add_tray_icon(hwnd, icon);
    if first_run {
        if !cfg!(debug_assertions) && !Shortcut::StartMenu.exists() {
            let _ = Shortcut::StartMenu.set(true);
        }
        notify_ready(tr("HDR Snip está listo", "HDR Snip is ready"));
    }

    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), hinst, 0) }
        .expect("Failed to install keyboard hook");
    HOOK_HANDLE.store(hook.0 as isize, Ordering::SeqCst);

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWindowsHookEx(hook);
        diag::log("--- cerrado con normalidad");
        let _ = DestroyIcon(icon);
    }
}
