//! Registro local (`hdr-snip.log`, junto a los ajustes) para saber por qué se cerró una captura.
//! No guarda imágenes, rutas ni títulos de ventanas.

use std::io::Write;

use windows::Win32::System::Diagnostics::Debug::{
    SetUnhandledExceptionFilter, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_LOG: u64 = 200 * 1024;

pub fn log(msg: &str) {
    let Some(path) = crate::settings::log_path() else {
        return;
    };
    let fresh = std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!fresh)
        .truncate(fresh)
        .open(path);
    if let Ok(mut f) = file {
        let t = unsafe { GetLocalTime() };
        let _ = writeln!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {msg}\r",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        );
    }
}

unsafe extern "system" fn on_crash(info: *const EXCEPTION_POINTERS) -> i32 {
    if let Some(rec) = info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) {
        let base = GetModuleHandleW(None).map_or(0, |h| h.0 as usize);
        let addr = rec.ExceptionAddress as usize;
        log(&format!(
            "ERROR GRAVE codigo={:#010x} direccion={addr:#x} desplazamiento={:#x}",
            rec.ExceptionCode.0,
            addr.wrapping_sub(base)
        ));
    }
    EXCEPTION_CONTINUE_SEARCH
}

pub fn install_crash_handlers() {
    std::panic::set_hook(Box::new(|info| log(&format!("ERROR GRAVE {info}"))));
    unsafe {
        SetUnhandledExceptionFilter(Some(on_crash));
    }
}
