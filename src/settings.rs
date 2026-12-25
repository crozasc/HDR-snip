//! Ajustes del usuario: idioma, tecla, carpeta de capturas e inicio con Windows.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::Mutex;

use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyNameTextW, GetKeyboardLayoutList, MapVirtualKeyExW, MapVirtualKeyW, ToUnicodeEx, HKL,
    MAPVK_VK_TO_VSC,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Pictures, FOLDERID_Programs, FOLDERID_RoamingAppData, FOLDERID_Startup, FileOpenDialog, IFileOpenDialog,
    IShellLinkW, SHGetKnownFolderPath, ShellLink, SLGP_RAWPATH, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
    KF_FLAG_DEFAULT, SIGDN_FILESYSPATH,
};

pub const MOD_CTRL: u8 = 1;
pub const MOD_ALT: u8 = 2;
pub const MOD_SHIFT: u8 = 4;
pub const MOD_WIN: u8 = 8;

const VK_SNAPSHOT: u16 = 0x2C;

/// 0 = español, 1 = inglés.
static LANG: AtomicU8 = AtomicU8::new(0);
static HOTKEY: AtomicU32 = AtomicU32::new(VK_SNAPSHOT as u32);
static CONFIG: Mutex<Config> = Mutex::new(Config::new());

pub fn tr(es: &'static str, en: &'static str) -> &'static str {
    if LANG.load(Ordering::Relaxed) == 0 {
        es
    } else {
        en
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    pub vk: u16,
    pub mods: u8,
    pub ext: bool,
}

impl Hotkey {
    const DEFAULT: Hotkey = Hotkey {
        vk: VK_SNAPSHOT,
        mods: 0,
        ext: false,
    };

    pub fn pack(self) -> u32 {
        self.vk as u32 | (self.mods as u32) << 16 | (self.ext as u32) << 24
    }

    pub fn unpack(v: u32) -> Self {
        Hotkey {
            vk: v as u16,
            mods: (v >> 16) as u8,
            ext: (v >> 24) & 1 != 0,
        }
    }

    /// Teclas de navegación: comparten código con el teclado numérico sin Bloq Num.
    pub fn is_nav(self) -> bool {
        matches!(self.vk, 0x21..=0x28 | 0x2D | 0x2E)
    }

    pub fn matches(self, pressed: Hotkey) -> bool {
        self.vk == pressed.vk
            && self.mods == pressed.mods
            && (!self.is_nav() || self.ext == pressed.ext)
    }

    /// Las teclas de escribir necesitan Ctrl, Alt o Win para no estropear la escritura.
    pub fn is_allowed(self) -> bool {
        let standalone = matches!(self.vk, 0x13 | 0x2C | 0x2D | 0x91 | 0x70..=0x87)
            || matches!(self.vk, 0x21..=0x24);
        standalone || self.mods & (MOD_CTRL | MOD_ALT | MOD_WIN) != 0
    }

    /// Ctrl + Alt equivale a AltGr: `true` si la combinación escribe un carácter (como la @).
    pub fn types_with_altgr(self) -> bool {
        if self.mods & (MOD_CTRL | MOD_ALT | MOD_WIN) != MOD_CTRL | MOD_ALT {
            return false;
        }
        let mut keys = [0u8; 256];
        keys[0x11] = 0x80;
        keys[0x12] = 0x80;
        if self.mods & MOD_SHIFT != 0 {
            keys[0x10] = 0x80;
        }
        let mut layouts = [HKL::default(); 16];
        unsafe {
            let n = GetKeyboardLayoutList(Some(&mut layouts)).clamp(0, 16) as usize;
            layouts[..n].iter().any(|&layout| {
                let mut out = [0u16; 8];
                let scan = MapVirtualKeyExW(self.vk as u32, MAPVK_VK_TO_VSC, layout);
                // 4: no cambia el estado del teclado. Negativo: es una tecla muerta.
                let n = ToUnicodeEx(self.vk as u32, scan, &keys, &mut out, 4, layout);
                n < 0 || (n > 0 && out[0] >= 0x20)
            })
        }
    }

    pub fn name(self) -> String {
        let mut s = String::new();
        for (bit, label) in [
            (MOD_CTRL, "Ctrl + "),
            (MOD_ALT, "Alt + "),
            (MOD_SHIFT, "Shift + "),
            (MOD_WIN, "Win + "),
        ] {
            if self.mods & bit != 0 {
                s.push_str(label);
            }
        }
        let key = match self.vk {
            0x2C => tr("Impr Pant", "Print Screen").to_string(),
            0x13 => tr("Pausa", "Pause").to_string(),
            0x91 => tr("Bloq Despl", "Scroll Lock").to_string(),
            0x21 if self.ext => tr("Re Pág", "Page Up").to_string(),
            0x22 if self.ext => tr("Av Pág", "Page Down").to_string(),
            0x23 if self.ext => tr("Fin (End)", "End").to_string(),
            0x24 if self.ext => tr("Inicio (Home)", "Home").to_string(),
            0x2D if self.ext => tr("Insertar", "Insert").to_string(),
            0x2E if self.ext => tr("Suprimir", "Delete").to_string(),
            0x70..=0x87 => format!("F{}", self.vk - 0x6F),
            0x30..=0x39 | 0x41..=0x5A => char::from(self.vk as u8).to_string(),
            _ => self.system_name(),
        };
        s.push_str(&key);
        s
    }

    fn system_name(self) -> String {
        let mut buf = [0u16; 64];
        let n = unsafe {
            let scan = MapVirtualKeyW(self.vk as u32, MAPVK_VK_TO_VSC);
            GetKeyNameTextW(
                ((scan << 16) | ((self.ext as u32) << 24)) as i32,
                &mut buf,
            )
        };
        if n > 0 {
            String::from_utf16_lossy(&buf[..n as usize])
        } else {
            format!("#{}", self.vk)
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
struct Config {
    hotkey: Hotkey,
    folder: Option<PathBuf>,
    lang: Option<u8>,
}

impl Config {
    const fn new() -> Self {
        Config {
            hotkey: Hotkey::DEFAULT,
            folder: None,
            lang: None,
        }
    }

    fn parse(text: &str) -> Self {
        let mut c = Config::new();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "tecla" => {
                    let p: Vec<u16> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if let [vk @ 1..=254, mods @ 0..=15, ext @ 0..=1] = p[..] {
                        let hk = Hotkey {
                            vk,
                            mods: mods as u8,
                            ext: ext == 1,
                        };
                        if hk.is_allowed() {
                            c.hotkey = hk;
                        }
                    }
                }
                "carpeta" if !v.is_empty() => c.folder = Some(PathBuf::from(v)),
                "idioma" => {
                    c.lang = match v {
                        "es" => Some(0),
                        "en" => Some(1),
                        _ => None,
                    }
                }
                _ => {}
            }
        }
        c
    }

    fn to_text(&self) -> String {
        format!(
            "; HDR Snip. La tecla y la carpeta se cambian desde el icono de la bandeja.\r\n\
             ; idioma / language: auto, es, en\r\n\
             tecla={},{},{}\r\ncarpeta={}\r\nidioma={}\r\n",
            self.hotkey.vk,
            self.hotkey.mods,
            self.hotkey.ext as u8,
            self.folder
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            match self.lang {
                Some(0) => "es",
                Some(_) => "en",
                None => "auto",
            }
        )
    }
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, HANDLE::default()).ok()?;
        let dir = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as *const _));
        dir
    }
}

fn portable_ini() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("hdr-snip.ini"))
}

fn appdata_ini() -> Option<PathBuf> {
    Some(
        known_folder(&FOLDERID_RoamingAppData)?
            .join("hdr-snip")
            .join("hdr-snip.ini"),
    )
}

/// Carga los ajustes. Devuelve `true` si es la primera vez que se usa.
pub fn load() -> bool {
    let text = [portable_ini(), appdata_ini()]
        .into_iter()
        .flatten()
        .find_map(|p| std::fs::read_to_string(p).ok());
    let first_run = text.is_none();
    let cfg = Config::parse(&text.unwrap_or_default());
    let lang = cfg.lang.unwrap_or_else(|| {
        // Los 10 bits bajos son el idioma principal; 0x0A es español.
        let id = unsafe { GetUserDefaultUILanguage() };
        (id & 0x3FF != 0x0A) as u8
    });
    LANG.store(lang, Ordering::Relaxed);
    HOTKEY.store(cfg.hotkey.pack(), Ordering::Relaxed);
    *CONFIG.lock().unwrap() = cfg;
    if first_run {
        let _ = save();
    }
    first_run
}

fn save() -> Result<(), String> {
    let text = CONFIG.lock().unwrap().to_text();
    if let Some(p) = portable_ini() {
        if std::fs::write(p, &text).is_ok() {
            return Ok(());
        }
    }
    let p = appdata_ini().ok_or("AppData")?;
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(p, text).map_err(|e| e.to_string())
}

/// El registro va junto al `.ini` que se esté usando.
pub fn log_path() -> Option<PathBuf> {
    let ini = portable_ini()
        .filter(|p| p.exists())
        .or_else(|| appdata_ini().filter(|p| p.exists()))?;
    Some(ini.with_extension("log"))
}

pub fn hotkey() -> Hotkey {
    Hotkey::unpack(HOTKEY.load(Ordering::Relaxed))
}

pub fn set_hotkey(hk: Hotkey) -> Result<(), String> {
    HOTKEY.store(hk.pack(), Ordering::Relaxed);
    CONFIG.lock().unwrap().hotkey = hk;
    save()
}

/// Carpeta elegida por el usuario o, si no hay, `Imágenes\Screenshots`.
pub fn captures_dir() -> Option<PathBuf> {
    let chosen = CONFIG.lock().unwrap().folder.clone();
    chosen.or_else(|| Some(known_folder(&FOLDERID_Pictures)?.join("Screenshots")))
}

pub fn set_captures_dir(dir: PathBuf) -> Result<(), String> {
    CONFIG.lock().unwrap().folder = Some(dir);
    save()
}

struct ComSta(bool);

impl ComSta {
    fn enter() -> Self {
        ComSta(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for ComSta {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub fn pick_folder(owner: HWND) -> Option<PathBuf> {
    let _com = ComSta::enter();
    unsafe {
        let dlg: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let title = HSTRING::from(tr(
            "Elige dónde guardar las capturas",
            "Choose where to save screenshots",
        ));
        let _ = dlg.SetTitle(&title);
        dlg.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        dlg.Show(owner).ok()?;
        let raw = dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as *const _));
        path
    }
}

#[derive(Clone, Copy)]
pub enum Shortcut {
    /// Carpeta de inicio: se abre al iniciar sesión.
    Autostart,
    /// Menú Inicio: permite buscarlo y anclarlo.
    StartMenu,
}

impl Shortcut {
    fn link(self) -> Option<PathBuf> {
        let folder = match self {
            Shortcut::Autostart => &FOLDERID_Startup,
            Shortcut::StartMenu => &FOLDERID_Programs,
        };
        Some(known_folder(folder)?.join("HDR Snip.lnk"))
    }

    pub fn exists(self) -> bool {
        self.link().is_some_and(|p| p.exists())
    }

    pub fn set(self, on: bool) -> Result<(), String> {
        let link = self.link().ok_or("carpeta del sistema")?;
        if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            create_shortcut(&link, &exe).map_err(|e| e.to_string())
        } else {
            std::fs::remove_file(link).map_err(|e| e.to_string())
        }
    }
}

fn create_shortcut(link: &Path, target: &Path) -> windows::core::Result<()> {
    let _com = ComSta::enter();
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        sl.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(dir) = target.parent() {
            sl.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        let file: IPersistFile = sl.cast()?;
        let name = HSTRING::from(link.as_os_str());
        file.Save(PCWSTR(name.as_ptr()), true)
    }
}

fn shortcut_target(link: &Path) -> windows::core::Result<PathBuf> {
    let _com = ComSta::enter();
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = sl.cast()?;
        file.Load(&HSTRING::from(link.as_os_str()), STGM_READ)?;
        let mut buf = [0u16; 1024];
        sl.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Ok(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    }
}

/// Si se movió el programa, sus accesos directos apuntan a un archivo que ya no existe.
pub fn repair_shortcuts() {
    for which in [Shortcut::Autostart, Shortcut::StartMenu] {
        let lost = which.link().filter(|l| l.exists()).is_some_and(|l| {
            shortcut_target(&l).is_ok_and(|t| !t.as_os_str().is_empty() && !t.exists())
        });
        if lost {
            let result = which.set(true);
            crate::diag::log(&format!("acceso directo reparado: {}", result.is_ok()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hk(vk: u16, mods: u8, ext: bool) -> Hotkey {
        Hotkey { vk, mods, ext }
    }

    #[test]
    fn config_round_trips_and_bad_values_fall_back() {
        let c = Config {
            hotkey: hk(0x23, 0, true),
            folder: Some(PathBuf::from(r"D:\Mis fotos\ñandú=1")),
            lang: Some(1),
        };
        assert_eq!(Config::parse(&c.to_text()), c);
        assert_eq!(Config::parse(&Config::new().to_text()), Config::new());
        // "65,0,0" es la A sola: no se acepta porque impediría escribir.
        for bad in ["", "tecla=", "tecla=999,0,0", "tecla=65,0,0", "tecla=a,b", "xx"] {
            assert_eq!(Config::parse(bad), Config::new(), "{bad}");
        }
    }

    #[test]
    fn hotkey_matching_and_rules() {
        let end = hk(0x23, 0, true);
        assert_eq!(Hotkey::unpack(end.pack()), end);
        assert!(end.matches(end));
        assert!(!end.matches(hk(0x23, 0, false)), "1 del teclado numerico");
        assert!(!end.matches(hk(0x23, MOD_SHIFT, true)));
        assert!(Hotkey::DEFAULT.matches(hk(0x2C, 0, true)));
        assert!(!hk(0x41, MOD_SHIFT, false).is_allowed());
        assert!(!hk(0x0D, 0, false).is_allowed());
        assert!(hk(0x53, MOD_WIN | MOD_SHIFT, false).is_allowed());
        assert_eq!(hk(0x53, MOD_WIN | MOD_SHIFT, false).name(), "Shift + Win + S");
        assert_eq!(hk(0x7B, 0, false).name(), "F12");
        assert_eq!(Hotkey::DEFAULT.name(), "Impr Pant");
    }

    #[test]
    fn altgr_check_only_concerns_ctrl_alt() {
        assert!(!hk(0x32, MOD_CTRL, false).types_with_altgr());
        assert!(!hk(0x74, MOD_CTRL | MOD_ALT, false).types_with_altgr(), "Ctrl+Alt+F5");
        // Depende de la distribución: en España sale la E (€) y el 2 (@); en Latinoamérica, la Q (@).
        let typing: String = (0x30..=0x5A)
            .filter(|&vk| hk(vk, MOD_CTRL | MOD_ALT, false).types_with_altgr())
            .map(|vk| char::from(vk as u8))
            .collect();
        println!("Con AltGr escriben: {typing}");
    }

    #[test]
    fn shortcut_is_written() {
        let link = std::env::temp_dir().join(format!("hdr-snip-{}.lnk", std::process::id()));
        let exe = std::env::current_exe().unwrap();
        create_shortcut(&link, &exe).expect("shortcut");
        assert_eq!(shortcut_target(&link).unwrap(), exe);
        std::fs::remove_file(&link).unwrap();
    }
}
