#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod clipboard;
mod diag;
mod dib;
mod hotkey;
mod overlay;
mod picker;
mod settings;
mod sysdll;
mod ui_draw;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;

use settings::{tr, Lang, Shortcut};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO,
    NIIF_NOSOUND, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK,
    NOTIFYICONDATAW, NOTIFY_ICON_DATA_FLAGS, NOTIFY_ICON_INFOTIP_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics, LoadIconW,
    LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, TrackPopupMenu, TranslateMessage, HICON, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTCOLOR, MF_CHECKED, MF_ENABLED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
    SM_CXSMICON, SM_CYSMICON, SW_SHOWNORMAL, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_COMMAND,
    WM_DESTROY, WM_HOTKEY, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

const WM_TRAY_ICON: u32 = WM_APP + 1;
pub const WM_TRIGGER_SNIP: u32 = WM_APP + 2;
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
const CMD_LANG_EN: usize = 1009;
const CMD_LANG_ES: usize = 1010;
const CMD_HISTORY: usize = 1011;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static OVERLAY_OPEN: AtomicBool = AtomicBool::new(false);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// Archivo que se muestra al pulsar el ultimo aviso.
static LAST_SAVED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Icono incluido en el .exe (recurso 1); si falta (sin `poner-icono.ps1`), el genérico de Windows.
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
        .or_else(|_| LoadIconW(None, IDI_APPLICATION))
        .unwrap_or_default()
    }
}

/// Texto de un búfer de Windows, hasta el primer cero.
pub fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn copy_wide(dst: &mut [u16], text: &str) {
    let max = dst.len() - 1;
    dst.fill(0);
    for (d, ch) in dst[..max].iter_mut().zip(text.encode_utf16()) {
        *d = ch;
    }
}

fn tray_tip() -> String {
    let state = if hotkey::is_paused() {
        tr(" (en pausa)", " (paused)")
    } else {
        ""
    };
    format!("HDR Snip: {}{state}", settings::hotkey().name())
}

pub fn main_hwnd() -> HWND {
    HWND(MAIN_HWND.load(Ordering::Relaxed) as *mut _)
}

/// Datos comunes de todas las llamadas sobre el icono de la bandeja.
fn tray_data(flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: main_hwnd(),
        uID: 1,
        uFlags: flags,
        ..Default::default()
    }
}

fn notify(title: &str, text: &str, kind: NOTIFY_ICON_INFOTIP_FLAGS, file: Option<PathBuf>) {
    *LAST_SAVED.lock().unwrap() = file;
    let mut nid = tray_data(NIF_INFO);
    nid.dwInfoFlags = kind;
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

fn update_tray_tip() {
    let mut nid = tray_data(NIF_TIP);
    copy_wide(&mut nid.szTip, &tray_tip());
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn hotkey_changed(saved: Result<(), String>) {
    hotkey::apply();
    update_tray_tip();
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

fn change_language(lang: Lang) {
    if lang == settings::lang() {
        return;
    }
    let saved = settings::set_lang(lang);
    update_tray_tip();
    match saved {
        Ok(()) => notify_ready(tr("Idioma cambiado a español", "Language changed to English")),
        Err(_) => notify_settings_failed(),
    }
}

fn add_tray_icon() {
    let mut nid = tray_data(NIF_ICON | NIF_MESSAGE | NIF_TIP);
    nid.uCallbackMessage = WM_TRAY_ICON;
    nid.hIcon = HICON(TRAY_ICON.load(Ordering::Relaxed) as *mut _);
    copy_wide(&mut nid.szTip, &tray_tip());
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn show_tray_menu(hwnd: HWND) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let add = |flags, id: usize, text: &str| {
        let _ = unsafe { AppendMenuW(menu, MF_STRING | flags, id, &HSTRING::from(text)) };
    };
    let separator = || {
        let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
    };
    let check = |on| if on { MF_CHECKED } else { MF_UNCHECKED };

    add(MF_GRAYED, 0, &format!("HDR Snip {}", diag::VERSION));
    let info = capture::hdr_info_under_cursor();
    if info.hdr_enabled {
        let (nits, mult) = (info.sdr_white_mult * 80.0, info.sdr_white_mult);
        add(MF_GRAYED, 0, &format!("HDR ON · {nits:.0} nits ({mult:.2}x → sRGB)"));
    } else {
        add(MF_GRAYED, 0, tr("Monitor SDR (captura estándar)", "SDR display (standard capture)"));
    }
    separator();
    let capture = tr("Capturar ahora", "Capture now");
    add(MF_ENABLED, CMD_CAPTURE_NOW, &format!("{capture} ({})", settings::hotkey().name()));
    add(check(hotkey::is_paused()), CMD_TOGGLE_PAUSE, tr("Pausar tecla", "Pause hotkey"));
    add(MF_ENABLED, CMD_CHANGE_KEY, tr("Cambiar tecla...", "Change key..."));
    separator();
    add(MF_ENABLED, CMD_OPEN_FOLDER, tr("Abrir carpeta de capturas", "Open screenshots folder"));
    add(MF_ENABLED, CMD_CHANGE_FOLDER, tr("Cambiar carpeta...", "Change folder..."));
    add(
        check(!settings::clipboard_history()),
        CMD_HISTORY,
        tr("Excluir del historial del portapapeles", "Exclude from clipboard history"),
    );
    separator();
    let (autostart, start_menu) = (Shortcut::Autostart.exists(), Shortcut::StartMenu.exists());
    add(check(autostart), CMD_AUTOSTART, tr("Iniciar con Windows", "Start with Windows"));
    add(check(start_menu), CMD_START_MENU, tr("Mostrar en el menú Inicio", "Show in Start menu"));
    if let Ok(sub) = unsafe { CreatePopupMenu() } {
        for (lang, id, name) in
            [(Lang::En, CMD_LANG_EN, w!("English")), (Lang::Es, CMD_LANG_ES, w!("Español"))]
        {
            let _ = unsafe { AppendMenuW(sub, MF_STRING | check(lang == settings::lang()), id, name) };
        }
        // Con los dos nombres, para encontrarlo aunque no se entienda el idioma actual.
        // `DestroyMenu` también destruye el submenú.
        add(MF_POPUP, sub.0 as usize, tr("Idioma / Language", "Language / Idioma"));
    }
    separator();
    add(MF_ENABLED, CMD_EXIT, tr("Salir", "Exit"));

    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let flags = TPM_LEFTALIGN | TPM_BOTTOMALIGN;
        let _ = TrackPopupMenu(menu, flags, pt.x, pt.y, 0, hwnd, None);
        let _ = DestroyMenu(menu);
    }
}

fn trigger_snip() {
    if OVERLAY_OPEN.swap(true, Ordering::SeqCst) {
        return;
    }
    match capture::capture_desktop() {
        Ok(screen) => {
            diag::log(&format!(
                "captura abierta {}x{} monitores={} hdr={} {:.0} ms",
                screen.width,
                screen.height,
                screen.monitors.len(),
                screen.monitors.iter().filter(|m| m.hdr_info.hdr_enabled).count(),
                screen.capture_ms
            ));
            hotkey::need_hook(hotkey::FOR_OVERLAY, true);
            overlay::show_overlay(screen, || {
                hotkey::need_hook(hotkey::FOR_OVERLAY, false);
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
        WM_TRIGGER_SNIP | WM_HOTKEY => {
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
                    hotkey::toggle_pause();
                    update_tray_tip();
                }
                CMD_CHANGE_KEY => {
                    picker::open(GetModuleHandleW(None).unwrap_or_default().into());
                }
                CMD_OPEN_FOLDER => open_captures_folder(),
                CMD_CHANGE_FOLDER => change_captures_folder(hwnd),
                CMD_AUTOSTART => toggle_shortcut(Shortcut::Autostart),
                CMD_START_MENU => toggle_shortcut(Shortcut::StartMenu),
                CMD_LANG_EN => change_language(Lang::En),
                CMD_LANG_ES => change_language(Lang::Es),
                CMD_HISTORY => {
                    if settings::set_clipboard_history(!settings::clipboard_history()).is_err() {
                        notify_settings_failed();
                    }
                }
                CMD_EXIT => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(Default::default()));
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_ALREADY_OPEN => {
            notify_ready(tr("HDR Snip ya está abierto", "HDR Snip is already running"));
            LRESULT(0)
        }
        // El Explorador se reinicio: hay que volver a poner el icono.
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            add_tray_icon();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    sysdll::only_system_dlls();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // COM queda iniciado toda la vida del proceso. Si se apagara tras cada captura, Windows
        // podría descargar las DLL cuyas fábricas guarda `windows-core` y la siguiente fallaría.
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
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

    TRAY_ICON.store(load_app_icon(hinst).0 as isize, Ordering::SeqCst);
    diag::install_crash_handlers();
    diag::log(&format!("--- abierto, version {}", diag::VERSION));
    TASKBAR_CREATED.store(
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        Ordering::SeqCst,
    );
    add_tray_icon();
    if !cfg!(debug_assertions) {
        settings::repair_shortcuts();
    }
    if first_run {
        let added = !cfg!(debug_assertions)
            && !Shortcut::StartMenu.exists()
            && Shortcut::StartMenu.set(true).is_ok();
        notify_ready(if added {
            tr(
                "HDR Snip está listo y añadido al menú Inicio",
                "HDR Snip is ready and added to the Start menu",
            )
        } else {
            tr("HDR Snip está listo", "HDR Snip is ready")
        });
    }

    hotkey::start(hwnd);

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        diag::log("--- cerrado con normalidad");
    }
}
