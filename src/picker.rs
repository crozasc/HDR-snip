//! Ventana pequeña para elegir la tecla de captura. Las teclas llegan desde el hook de `hotkey`.

use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    InvalidateRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_WORDBREAK, PAINTSTRUCT,
    TRANSPARENT,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetForegroundWindow,
    GetSystemMetrics, LoadCursorW, PostMessageW, RegisterClassW, SetForegroundWindow, ShowWindow,
    IDC_ARROW, SM_CXSCREEN,
    SM_CYSCREEN, SW_SHOW, WM_APP, WM_CLOSE, WM_DESTROY, WM_PAINT, WNDCLASSW, WS_CAPTION,
    WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU,
};

use crate::hotkey;
use crate::settings::{self, tr, Hotkey};

const WM_KEY_PICKED: u32 = WM_APP + 20;

static PICK_HWND: AtomicIsize = AtomicIsize::new(0);
/// Por qué no valió la última tecla: 0 nada, 1 se usa para escribir, 2 es AltGr.
static REJECTED: AtomicU8 = AtomicU8::new(0);

fn current() -> Option<HWND> {
    let raw = PICK_HWND.load(Ordering::Relaxed);
    (raw != 0).then_some(HWND(raw as *mut _))
}

/// Si la ventana está esperando una tecla, se la entrega y devuelve `true`.
pub fn offer_key(pressed: Hotkey) -> bool {
    let Some(hwnd) = current() else {
        return false;
    };
    unsafe {
        if GetForegroundWindow() != hwnd {
            return false;
        }
        let _ = PostMessageW(
            hwnd,
            WM_KEY_PICKED,
            WPARAM(pressed.pack() as usize),
            LPARAM(0),
        );
    }
    true
}

pub fn open(hinst: HINSTANCE) {
    unsafe {
        if let Some(hwnd) = current() {
            let _ = SetForegroundWindow(hwnd);
            return;
        }
        REJECTED.store(0, Ordering::Relaxed);
        let class = HSTRING::from("HdrSnipPickWnd");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let s = GetDpiForSystem() as i32;
        let (w, h) = (440 * s / 96, 190 * s / 96);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST,
            &class,
            &HSTRING::from(tr("HDR Snip: cambiar tecla", "HDR Snip: change key")),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
            w,
            h,
            HWND::default(),
            None,
            hinst,
            None,
        );
        if let Ok(hwnd) = hwnd {
            PICK_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
            hotkey::need_hook(hotkey::FOR_PICKER, true);
            // Barra de título oscura, como el resto de la ventana.
            let dark = BOOL(1);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const _ as *const _,
                std::mem::size_of::<BOOL>() as u32,
            );
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let bg = CreateSolidBrush(COLORREF(0x0017_1311));
    FillRect(dc, &rc, bg);
    let _ = DeleteObject(bg);

    let s = GetDpiForSystem() as i32;
    let font = CreateFontW(
        -(17 * s / 96),
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        &HSTRING::from("Segoe UI"),
    );
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT);

    let main = format!(
        "{}\n{}",
        tr(
            "Pulsa la nueva tecla o combinación",
            "Press the new key or combination"
        ),
        tr("Esc para cancelar", "Esc to cancel")
    );
    let rejected = REJECTED.load(Ordering::Relaxed);
    let (note, color) = if rejected != 0 {
        (
            if rejected == 2 {
                tr(
                    "Ctrl + Alt es como AltGr y con esa tecla escribe un carácter. Prueba otra.",
                    "Ctrl + Alt works as AltGr and types a character with that key. Try another.",
                )
            } else {
                tr(
                    "Esa tecla se usa para escribir. Combínala con Ctrl, Alt o Win.",
                    "That key is used for typing. Combine it with Ctrl, Alt or Win.",
                )
            }
            .to_string(),
            COLORREF(0x0070_80FF),
        )
    } else {
        (
            format!(
                "{}: {}",
                tr("Tecla actual", "Current key"),
                settings::hotkey().name()
            ),
            COLORREF(0x00D0_C0B0),
        )
    };
    let pad = 16 * s / 96;
    let mut r = RECT {
        left: pad,
        top: pad,
        right: rc.right - pad,
        bottom: rc.bottom,
    };
    SetTextColor(dc, COLORREF(0x00FF_FFFF));
    let mut t: Vec<u16> = main.encode_utf16().collect();
    DrawTextW(dc, &mut t, &mut r, DT_CENTER | DT_WORDBREAK);
    r.top = pad + 62 * s / 96;
    SetTextColor(dc, color);
    let mut t: Vec<u16> = note.encode_utf16().collect();
    DrawTextW(dc, &mut t, &mut r, DT_CENTER | DT_WORDBREAK);

    SelectObject(dc, old);
    let _ = DeleteObject(font);
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_KEY_PICKED => {
            let hk = Hotkey::unpack(wp.0 as u32);
            if hk.vk == 0x1B {
                let _ = DestroyWindow(hwnd);
            } else if hk.is_allowed() && !hk.types_with_altgr() {
                let _ = DestroyWindow(hwnd);
                crate::hotkey_changed(settings::set_hotkey(hk));
            } else {
                let why = if hk.is_allowed() { 2 } else { 1 };
                REJECTED.store(why, Ordering::Relaxed);
                let _ = InvalidateRect(hwnd, None, true);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PICK_HWND.store(0, Ordering::Relaxed);
            hotkey::need_hook(hotkey::FOR_PICKER, false);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
