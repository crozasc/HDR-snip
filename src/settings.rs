//! Ajustes del usuario: idioma, tecla, carpeta de capturas e inicio con Windows.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::Mutex;

use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Lang {
    En,
    Es,
}

static LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);
static HOTKEY: AtomicU32 = AtomicU32::new(VK_SNAPSHOT as u32);
/// Si las capturas copiadas pueden quedar en el historial del portapapeles de Windows.
static HISTORY: AtomicBool = AtomicBool::new(true);
static CONFIG: Mutex<Config> = Mutex::new(Config::new());

pub fn tr(es: &'static str, en: &'static str) -> &'static str {
    match lang() {
        Lang::Es => es,
        Lang::En => en,
    }
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == Lang::Es as u8 {
        Lang::Es
    } else {
        Lang::En
    }
}

pub fn set_lang(lang: Lang) -> Result<(), String> {
    LANG.store(lang as u8, Ordering::Relaxed);
    CONFIG.lock().unwrap().lang = lang;
    save()
}

/// Idioma de Windows, si es uno de los que tiene el programa; si no, inglés.
fn system_lang() -> Lang {
    // Los 10 bits bajos son el idioma principal; 0x0A es español.
    if unsafe { GetUserDefaultUILanguage() } & 0x3FF == 0x0A {
        Lang::Es
    } else {
        Lang::En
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
    lang: Lang,
    history: bool,
}

impl Config {
    const fn new() -> Self {
        Config {
            hotkey: Hotkey::DEFAULT,
            folder: None,
            lang: Lang::En,
            history: true,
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
                // U+FFFD: el archivo no estaba en UTF-8 y la ruta no se puede recuperar.
                "carpeta" if !v.is_empty() && !v.contains('\u{fffd}') => c.folder = Some(PathBuf::from(v)),
                "historial" => c.history = v != "0",
                "idioma" => {
                    c.lang = match v {
                        "es" => Lang::Es,
                        // Lo escribían las versiones que seguían el idioma de Windows.
                        "auto" => system_lang(),
                        _ => Lang::En,
                    }
                }
                _ => {}
            }
        }
        c
    }

    fn to_text(&self) -> String {
        format!(
            "; HDR Snip. Change these settings from the tray icon.\r\n\
             ; tecla = key, carpeta = folder, idioma = language (en, es)\r\n\
             ; historial = allow clipboard history (0, 1)\r\n\
             tecla={},{},{}\r\ncarpeta={}\r\nidioma={}\r\nhistorial={}\r\n",
            self.hotkey.vk,
            self.hotkey.mods,
            self.hotkey.ext as u8,
            self.folder
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            match self.lang {
                Lang::Es => "es",
                Lang::En => "en",
            },
            self.history as u8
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

/// El instalador deja un `.ini` solo con el idioma; el programa siempre escribe también la tecla.
fn is_first_run(text: &str) -> bool {
    !text.lines().any(|l| l.trim_start().starts_with("tecla"))
}

/// Carga los ajustes. Devuelve `true` si es la primera vez que se usa.
pub fn load() -> bool {
    let text = [portable_ini(), appdata_ini()]
        .into_iter()
        .flatten()
        .find_map(|p| std::fs::read(p).ok())
        // Guardado a mano en otra codificación no debe parecer que no hay ajustes.
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let text = text.unwrap_or_default();
    let first_run = is_first_run(&text);
    let cfg = Config::parse(&text);
    LANG.store(cfg.lang as u8, Ordering::Relaxed);
    HOTKEY.store(cfg.hotkey.pack(), Ordering::Relaxed);
    HISTORY.store(cfg.history, Ordering::Relaxed);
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

pub fn clipboard_history() -> bool {
    HISTORY.load(Ordering::Relaxed)
}

pub fn set_clipboard_history(allowed: bool) -> Result<(), String> {
    HISTORY.store(allowed, Ordering::Relaxed);
    CONFIG.lock().unwrap().history = allowed;
    save()
}

pub fn pictures_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_Pictures)
}

/// Carpeta elegida por el usuario o, si no hay, `Imágenes\Screenshots`.
pub fn captures_dir() -> Option<PathBuf> {
    let chosen = CONFIG.lock().unwrap().folder.clone();
    chosen.or_else(|| Some(pictures_dir()?.join("Screenshots")))
}

pub fn set_captures_dir(dir: PathBuf) -> Result<(), String> {
    CONFIG.lock().unwrap().folder = Some(dir);
    save()
}

pub fn pick_folder(owner: HWND) -> Option<PathBuf> {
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
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = sl.cast()?;
        file.Load(&HSTRING::from(link.as_os_str()), STGM_READ)?;
        let mut buf = [0u16; 1024];
        sl.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        Ok(PathBuf::from(crate::from_wide(&buf)))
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
    use windows::Win32::System::Com::CoIncrementMTAUsage;

    fn hk(vk: u16, mods: u8, ext: bool) -> Hotkey {
        Hotkey { vk, mods, ext }
    }

    #[test]
    fn config_round_trips_and_bad_values_fall_back() {
        let c = Config {
            hotkey: hk(0x23, 0, true),
            folder: Some(PathBuf::from(r"D:\Mis fotos\ñandú=1")),
            lang: Lang::Es,
            history: false,
        };
        assert_eq!(Config::parse(&c.to_text()), c);
        assert!(Config::parse("tecla=44,0,0").history, "ajustes de versiones anteriores");
        assert_eq!(Config::parse(&Config::new().to_text()), Config::new());
        // "65,0,0" es la A sola: no se acepta porque impediría escribir.
        for bad in ["", "tecla=", "tecla=999,0,0", "tecla=65,0,0", "tecla=a,b", "xx", "carpeta=D:\\Im\u{fffd}genes"] {
            assert_eq!(Config::parse(bad), Config::new(), "{bad}");
        }
    }

    #[test]
    fn language_defaults_to_english_and_the_installer_line_wins() {
        assert_eq!(Config::parse("").lang, Lang::En);
        assert_eq!(Config::parse("idioma=xx").lang, Lang::En);
        assert_eq!(Config::parse("idioma=auto").lang, system_lang());
        // Primera instalación: solo está el idioma.
        let only_lang = "\r\nidioma=es\r\n";
        assert_eq!(Config::parse(only_lang).lang, Lang::Es);
        assert!(is_first_run("") && is_first_run(only_lang));
        // Sobre unos ajustes que ya existían: se añade al final y no toca lo demás.
        let old = Config { hotkey: hk(0x78, 0, false), ..Config::new() };
        let text = old.to_text() + only_lang;
        assert_eq!(Config::parse(&text), Config { lang: Lang::Es, ..old });
        assert!(!is_first_run(&text));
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
        assert_eq!(Hotkey::DEFAULT.name(), "Print Screen");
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
        unsafe { CoIncrementMTAUsage() }.unwrap();
        let link = std::env::temp_dir().join(format!("hdr-snip-{}.lnk", std::process::id()));
        let exe = std::env::current_exe().unwrap();
        create_shortcut(&link, &exe).expect("shortcut");
        assert_eq!(shortcut_target(&link).unwrap(), exe);
        std::fs::remove_file(&link).unwrap();
    }
}
