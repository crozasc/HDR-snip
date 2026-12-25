//! Tecla de captura. Se registra con `RegisterHotKey`; el hook de teclado va en su propio hilo y
//! solo está puesto cuando hace falta (Impr Pant, tecla ocupada, elegir tecla o captura abierta).

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU16, AtomicU32, AtomicU8, Ordering};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, SendInput, UnregisterHotKey, HOT_KEY_MODIFIERS, INPUT,
    INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_NOREPEAT, VIRTUAL_KEY, VK_CONTROL,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, PeekMessageW, PostMessageW, PostThreadMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, WH_KEYBOARD_LL, WM_APP,
    WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::diag::log;
use crate::settings::{self, Hotkey};
use crate::{overlay, picker};

/// Motivos por los que hace falta el hook.
pub const FOR_TRIGGER: u8 = 1;
pub const FOR_PICKER: u8 = 2;
pub const FOR_OVERLAY: u8 = 4;

const HOTKEY_ID: i32 = 1;
const WM_SYNC_HOOK: u32 = WM_APP + 30;

static NEEDED: AtomicU8 = AtomicU8::new(0);
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static PAUSED: AtomicBool = AtomicBool::new(false);
/// Tecla retenida: tampoco se dejan pasar sus repeticiones ni el momento de soltarla.
static SWALLOWED_VK: AtomicU16 = AtomicU16::new(0);

fn main_hwnd() -> HWND {
    HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _)
}

fn sync_hook() {
    let thread = HOOK_THREAD.load(Ordering::SeqCst);
    if thread != 0 {
        let _ = unsafe { PostThreadMessageW(thread, WM_SYNC_HOOK, WPARAM(0), LPARAM(0)) };
    }
}

/// Pide o deja de pedir el hook por uno de los motivos `FOR_*`.
pub fn need_hook(reason: u8, on: bool) {
    if on {
        NEEDED.fetch_or(reason, Ordering::SeqCst);
    } else {
        NEEDED.fetch_and(!reason, Ordering::SeqCst);
    }
    sync_hook();
}

/// Arranca el hilo del hook y activa la tecla. `main` recibe `WM_HOTKEY`.
pub fn start(main: HWND) {
    MAIN_HWND.store(main.0 as isize, Ordering::SeqCst);
    let (ready, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let mut msg = MSG::default();
        // Crea la cola de mensajes antes de avisar de que el hilo está listo.
        let _ = PeekMessageW(&mut msg, HWND::default(), WM_APP, WM_APP, PM_NOREMOVE);
        HOOK_THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        let _ = ready.send(());
        hook_loop();
    });
    let _ = wait.recv();
    apply();
}

unsafe fn hook_loop() {
    let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
    let mut hook: Option<HHOOK> = None;
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
        if msg.message != WM_SYNC_HOOK {
            continue;
        }
        let wanted = NEEDED.load(Ordering::SeqCst) != 0;
        if wanted && hook.is_none() {
            SWALLOWED_VK.store(0, Ordering::SeqCst);
            match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hinst, 0) {
                Ok(h) => hook = Some(h),
                Err(e) => log(&format!("no se pudo poner el hook de teclado: {e}")),
            }
        } else if !wanted && SWALLOWED_VK.load(Ordering::SeqCst) == 0 {
            // Con una tecla aún pulsada se espera a que se suelte.
            if let Some(h) = hook.take() {
                let _ = UnhookWindowsHookEx(h);
            }
        }
    }
}

/// Teclas con las que `RegisterHotKey` no sirve aunque diga que sí:
/// - Impr Pant y las combinaciones con Win: Windows 11 se las queda y abre su propio recorte.
/// - Las de navegación: no las distingue del teclado numérico.
/// - F12 está reservada por Windows.
fn only_by_hook(hk: Hotkey) -> bool {
    hk.vk == 0x2C
        || hk.mods & settings::MOD_WIN != 0
        || hk.is_nav()
        || (hk.vk == 0x7B && hk.mods == 0)
}

fn register(hwnd: HWND, hk: Hotkey) -> bool {
    // Los bits de `Hotkey::mods` van en otro orden que los de Windows.
    let mut mods = MOD_NOREPEAT.0;
    for (ours, theirs) in [
        (settings::MOD_ALT, 1),
        (settings::MOD_CTRL, 2),
        (settings::MOD_SHIFT, 4),
        (settings::MOD_WIN, 8),
    ] {
        if hk.mods & ours != 0 {
            mods |= theirs;
        }
    }
    unsafe { RegisterHotKey(hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(mods), hk.vk as u32) }.is_ok()
}

/// Activa la tecla de los ajustes, o ninguna si está en pausa. Solo desde el hilo principal.
pub fn apply() {
    let hwnd = main_hwnd();
    let _ = unsafe { UnregisterHotKey(hwnd, HOTKEY_ID) };
    let hk = settings::hotkey();
    let by_hook = !is_paused() && (only_by_hook(hk) || !register(hwnd, hk));
    if by_hook {
        log("la tecla se recibe por el hook");
    }
    need_hook(FOR_TRIGGER, by_hook);
}

pub fn is_paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}

pub fn toggle_pause() {
    PAUSED.fetch_xor(true, Ordering::Relaxed);
    apply();
}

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

/// Decide si la tecla pulsada es para el programa. En ese caso no llega a las demás ventanas.
fn take_key(pressed: Hotkey) -> bool {
    if is_modifier(pressed.vk) {
        return false;
    }
    if picker::offer_key(pressed) {
        mask_menu_keys();
        return true;
    }
    if overlay::offer_key(pressed) {
        return true;
    }
    if NEEDED.load(Ordering::SeqCst) & FOR_TRIGGER == 0 || !settings::hotkey().matches(pressed) {
        return false;
    }
    if pressed.mods & (settings::MOD_WIN | settings::MOD_ALT) != 0 {
        mask_menu_keys();
    }
    // Con una captura abierta, la ventana principal ignora el aviso.
    let _ = unsafe { PostMessageW(main_hwnd(), crate::WM_TRIGGER_SNIP, WPARAM(0), LPARAM(0)) };
    true
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let vk = kb.vkCode as u16;
        let held = vk != 0 && SWALLOWED_VK.load(Ordering::SeqCst) == vk;
        match wparam.0 as u32 {
            WM_KEYUP | WM_SYSKEYUP if held => {
                SWALLOWED_VK.store(0, Ordering::SeqCst);
                sync_hook();
                return LRESULT(1);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if held => return LRESULT(1),
            WM_KEYDOWN | WM_SYSKEYDOWN if take_key(pressed_hotkey(kb)) => {
                SWALLOWED_VK.store(vk, Ordering::SeqCst);
                return LRESULT(1);
            }
            _ => {}
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, PM_REMOVE, WM_HOTKEY, WS_POPUP,
    };

    fn send(vk: u16, up: bool) {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    ..Default::default()
                },
            },
        };
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    }

    /// Avisos recibidos (por registro, por hook) durante un momento.
    fn received() -> (u32, u32) {
        let (mut by_register, mut by_hook) = (0, 0);
        let end = Instant::now() + Duration::from_millis(300);
        let mut msg = MSG::default();
        while Instant::now() < end {
            while unsafe { PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE) }.as_bool() {
                match msg.message {
                    WM_HOTKEY => by_register += 1,
                    crate::WM_TRIGGER_SNIP => by_hook += 1,
                    _ => {
                        unsafe { DispatchMessageW(&msg) };
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (by_register, by_hook)
    }

    #[test]
    fn windows_keeps_some_keys_for_itself() {
        assert!(only_by_hook(Hotkey::unpack(0x2C)));
        assert!(only_by_hook(Hotkey::unpack(0x53 | (settings::MOD_WIN as u32) << 16)));
        assert!(!only_by_hook(Hotkey::unpack(0x77)), "F8 se registra");
    }

    /// Mantiene pulsada Ctrl + F22 (con repetición) y la suelta.
    fn press() -> (u32, u32) {
        received();
        for (vk, up) in [(0x11, false), (0x85, false), (0x85, false), (0x85, true), (0x11, true)] {
            send(vk, up);
        }
        received()
    }

    #[test]
    #[ignore = "envía pulsaciones reales: cargo test -- --ignored"]
    fn key_arrives_by_register_or_by_hook() {
        let window = || unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("prueba"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                HWND::default(),
                None,
                None,
                None,
            )
            .unwrap()
        };
        let (main, other) = (window(), window());
        let hk = Hotkey {
            vk: 0x85,
            mods: settings::MOD_CTRL,
            ext: false,
        };
        settings::set_hotkey(hk).unwrap();
        start(main);
        assert_eq!(press(), (1, 0), "registrada");
        toggle_pause();
        assert_eq!(press(), (0, 0), "en pausa");
        assert!(register(other, hk), "la pausa la deja libre");
        toggle_pause();
        assert_eq!(press(), (0, 1), "ocupada por otro programa: hook");
        unsafe {
            UnregisterHotKey(other, HOTKEY_ID).unwrap();
            apply();
            assert_eq!(press(), (1, 0), "registrada otra vez");
            // Impr Pant, la de fábrica: siempre por el hook, para que Windows no se la quede.
            settings::set_hotkey(Hotkey::unpack(0x2C)).unwrap();
            apply();
            received();
            send(0x2C, false);
            send(0x2C, true);
            assert_eq!(received(), (0, 1), "Impr Pant");
            need_hook(FOR_TRIGGER, false);
            let _ = UnregisterHotKey(main, HOTKEY_ID);
            let _ = DestroyWindow(other);
            let _ = DestroyWindow(main);
        }
    }
}
