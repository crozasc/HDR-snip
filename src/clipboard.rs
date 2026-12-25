use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::ptr::copy_nonoverlapping;

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, RECT, SYSTEMTIME};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

use crate::capture::CapturedScreen;
use crate::from_wide;
use crate::settings::{self, tr};

const CF_DIB: u32 = 8;

/// Avisos para que una copia no se guarde en el historial (Win + V) ni se envíe a otros equipos.
/// Los dos últimos son los de Windows, con un cero de 32 bits; el primero, además, lo respetan
/// otros gestores de portapapeles.
const PRIVATE_FORMATS: [PCWSTR; 3] = [
    w!("ExcludeClipboardContentFromMonitorProcessing"),
    w!("CanIncludeInClipboardHistory"),
    w!("CanUploadToCloudClipboard"),
];

struct GlobalBuf(HGLOBAL);

impl GlobalBuf {
    /// Reserva `size` bytes y se los pasa a `fill` para que los escriba.
    fn new(size: usize, fill: impl FnOnce(*mut u8)) -> Result<Self, String> {
        let mem = unsafe { GlobalAlloc(GMEM_MOVEABLE, size) }
            .map_err(|_| "No se pudo reservar memoria para el portapapeles")?;
        let buf = Self(mem);
        unsafe {
            let ptr = GlobalLock(buf.0).cast::<u8>();
            if ptr.is_null() {
                return Err("No se pudo bloquear la memoria del portapapeles".into());
            }
            fill(ptr);
            let _ = GlobalUnlock(buf.0);
        }
        Ok(buf)
    }

    fn from_bytes(data: &[u8]) -> Result<Self, String> {
        Self::new(data.len(), |ptr| unsafe {
            copy_nonoverlapping(data.as_ptr(), ptr, data.len())
        })
    }

    fn from_crop_dib(screen: &CapturedScreen, rect: RECT) -> Result<Self, String> {
        let (x0, y0, cw, ch) = screen.clamp_crop(rect);
        let row_bytes = (cw as usize) * 4;
        let image_len = row_bytes * (ch as usize);
        let hdr = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cw as i32,
            biHeight: ch as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: image_len as u32,
            ..Default::default()
        };
        let hdr_size = std::mem::size_of::<BITMAPINFOHEADER>();
        let pixels = screen.bgra.pixels();
        let stride = (screen.width as usize) * 4;
        let left_off = (x0 as usize) * 4;

        Self::new(hdr_size + image_len, |ptr| unsafe {
            std::ptr::write_unaligned(ptr.cast::<BITMAPINFOHEADER>(), hdr);
            let px_dst = ptr.add(hdr_size);
            for (dst_row, src_y) in (y0 as usize..(y0 + ch) as usize).rev().enumerate() {
                let src = &pixels[src_y * stride + left_off..][..row_bytes];
                copy_nonoverlapping(src.as_ptr(), px_dst.add(dst_row * row_bytes), row_bytes);
            }
        })
    }

    fn publish(mut self, format: u32) -> Result<(), String> {
        let res = unsafe { SetClipboardData(format, HANDLE(self.0 .0)) };
        if res.is_ok() {
            self.0 = HGLOBAL::default();
            Ok(())
        } else {
            Err("No se pudo copiar la imagen al portapapeles".into())
        }
    }
}

impl Drop for GlobalBuf {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = GlobalFree(self.0);
            }
        }
    }
}

fn write_bgra_png(
    bgra: &[u8],
    frame_width: u32,
    crop: (u32, u32, u32, u32),
    out: &mut dyn Write,
    compression: png::Compression,
) -> Result<(), String> {
    let (x0, y0, cw, ch) = crop;
    let mut encoder = png::Encoder::new(&mut *out, cw, ch);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(compression);
    // Elige el mejor filtro para cada fila: ocupa menos y, en capturas sencillas, tarda menos.
    encoder.set_adaptive_filter(png::AdaptiveFilterType::Adaptive);
    // Los píxeles ya son sRGB: así los programas de edición no tienen que suponerlo.
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    let mut stream = writer.stream_writer().map_err(|e| e.to_string())?;

    let stride = (frame_width as usize) * 4;
    let left_off = (x0 as usize) * 4;
    let row_bgra_len = (cw as usize) * 4;
    let mut row_rgb = vec![0u8; (cw as usize) * 3];

    for y in y0 as usize..(y0 + ch) as usize {
        let src = &bgra[y * stride + left_off..y * stride + left_off + row_bgra_len];
        for (px, dst) in src.as_chunks::<4>().0.iter().zip(row_rgb.as_chunks_mut::<3>().0) {
            dst[0] = px[2];
            dst[1] = px[1];
            dst[2] = px[0];
        }
        stream.write_all(&row_rgb).map_err(|e| e.to_string())?;
    }
    stream.finish().map_err(|e| e.to_string())?;
    // Al soltarlos, `Writer` y `BufWriter` callan los errores (disco lleno): se cierran a mano.
    writer.finish().map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}

/// Escribe en un archivo temporal y lo renombra: nunca deja un PNG a medias con el nombre final.
pub fn save_crop_png(screen: &CapturedScreen, rect: RECT, path: &Path) -> Result<(), String> {
    let crop = screen.clamp_crop(rect);
    let mut name = path.file_name().ok_or("nombre de archivo")?.to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let written = File::create(&tmp)
        .map_err(|e| e.to_string())
        .and_then(|file| {
            write_bgra_png(
                screen.bgra.pixels(),
                screen.width,
                crop,
                &mut BufWriter::new(file),
                png::Compression::Default,
            )
        })
        .and_then(|()| std::fs::rename(&tmp, path).map_err(|e| e.to_string()));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Con el portapapeles abierto, pide que lo copiado no pase al historial ni a otros equipos.
fn mark_private() -> Result<(), String> {
    for name in PRIVATE_FORMATS {
        let format = unsafe { RegisterClipboardFormatW(name) };
        if format == 0 {
            return Err("No se pudo excluir la copia del historial".into());
        }
        GlobalBuf::from_bytes(&0u32.to_le_bytes())?.publish(format)?;
    }
    Ok(())
}

pub fn copy_crop_to_clipboard(screen: &CapturedScreen, rect: RECT) -> Result<(), String> {
    let dib_buf = GlobalBuf::from_crop_dib(screen, rect)?;

    let crop = screen.clamp_crop(rect);
    let (_, _, cw, ch) = crop;
    let mut png_bytes = Vec::with_capacity(((cw as usize) * (ch as usize)).min(4 * 1024 * 1024));
    write_bgra_png(
        screen.bgra.pixels(),
        screen.width,
        crop,
        &mut png_bytes,
        png::Compression::Fast,
    )?;
    let png_buf = GlobalBuf::from_bytes(&png_bytes)?;
    drop(png_bytes);
    let keep_private = !settings::clipboard_history();

    // Sin ventana dueña, Windows no garantiza que `SetClipboardData` funcione.
    let owner = crate::main_hwnd();
    unsafe {
        // Otro programa puede tenerlo abierto un instante: se reintenta unos 300 ms.
        let mut tries = 0;
        while OpenClipboard(owner).is_err() {
            tries += 1;
            if tries == 10 {
                return Err("No se pudo abrir el portapapeles de Windows".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let _ = EmptyClipboard();
        // Si no se puede excluir del historial, no se copia: el usuario pidió que no quedara ahí.
        let excluded = if keep_private { mark_private() } else { Ok(()) };
        let result = excluded.and_then(|()| dib_buf.publish(CF_DIB));
        if result.is_ok() {
            let cf_png = RegisterClipboardFormatW(w!("PNG"));
            if cf_png != 0 {
                let _ = png_buf.publish(cf_png);
            }
        }

        let _ = CloseClipboard();
        result
    }
}

/// Nombre de archivo, sin extensión, para una captura hecha en ese momento.
fn capture_name(st: &SYSTEMTIME) -> String {
    format!(
        "{}_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        tr("Captura", "Screenshot"),
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// Crea `<base>\AAAA-MM-DD` y devuelve un nombre libre dentro, sin pisar capturas anteriores.
fn daily_path_in(base: &Path, st: &SYSTEMTIME) -> Result<PathBuf, String> {
    let dir = base.join(format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = capture_name(st);
    let mut path = dir.join(format!("{stem}.png"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}_{n}.png"));
        n += 1;
    }
    Ok(path)
}

/// Guarda en `<carpeta de capturas>\AAAA-MM-DD` y devuelve la ruta.
pub fn save_crop_to_daily_folder(screen: &CapturedScreen, rect: RECT) -> Result<PathBuf, String> {
    let base = settings::captures_dir().ok_or("No se encontró la carpeta Imágenes")?;
    let path = daily_path_in(&base, &unsafe { GetLocalTime() })?;
    save_crop_png(screen, rect, &path)?;
    Ok(path)
}

pub fn prompt_save_png_dialog() -> Option<PathBuf> {
    let mut file_buf = [0u16; 1024];
    let default_name = capture_name(&unsafe { GetLocalTime() }) + ".png";
    for (dst, src) in file_buf.iter_mut().zip(default_name.encode_utf16()) {
        *dst = src;
    }
    let filter = HSTRING::from(tr(
        "Imagen PNG (*.png)\0*.png\0Todos los archivos (*.*)\0*.*\0",
        "PNG image (*.png)\0*.png\0All files (*.*)\0*.*\0",
    ));
    let init_dir = HSTRING::from(settings::pictures_dir().unwrap_or_default().as_os_str());

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrInitialDir: PCWSTR(init_dir.as_ptr()),
        lpstrDefExt: w!("png"),
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe { GetSaveFileNameW(&mut ofn) }
        .as_bool()
        .then(|| PathBuf::from(from_wide(&file_buf)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_folder_is_created_and_names_never_collide() {
        assert!(settings::captures_dir().expect("dir").parent().unwrap().is_dir());
        let base = std::env::temp_dir().join(format!("hdr-snip-test-{}", std::process::id()));
        let st = SYSTEMTIME {
            wYear: 2026,
            wMonth: 1,
            wDay: 5,
            wHour: 9,
            wMinute: 7,
            wSecond: 3,
            ..Default::default()
        };
        let a = daily_path_in(&base, &st).expect("a");
        assert_eq!(a, base.join("2026-01-05").join("Screenshot_2026-01-05_09-07-03.png"));
        std::fs::write(&a, b"x").expect("write");
        let b = daily_path_in(&base, &st).expect("b");
        assert_eq!(b, base.join("2026-01-05").join("Screenshot_2026-01-05_09-07-03_2.png"));
        std::fs::remove_dir_all(&base).expect("cleanup");
    }

    #[test]
    fn full_disk_is_reported() {
        struct FullDisk;
        impl Write for FullDisk {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("disco lleno"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let px = vec![200u8; 200 * 100 * 4];
        let mut out = BufWriter::new(FullDisk);
        let res = write_bgra_png(&px, 200, (0, 0, 200, 100), &mut out, png::Compression::Default);
        assert!(res.is_err());
    }

    /// Usa una estación de ventanas propia, con su propio portapapeles: el del usuario no se toca.
    /// Cambia todo el proceso, así que va sola.
    #[test]
    #[ignore = "va sola: cargo test history_option -- --ignored"]
    fn history_option_marks_the_copy() {
        use windows::Win32::System::DataExchange::{GetClipboardData, IsClipboardFormatAvailable};
        use windows::Win32::System::StationsAndDesktops::{
            CreateDesktopW, CreateWindowStationW, SetProcessWindowStation, SetThreadDesktop,
        };
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_POPUP};

        let all = 0x1000_0000; // GENERIC_ALL
        let owner = unsafe {
            let station = CreateWindowStationW(PCWSTR::null(), 0, all, None).unwrap();
            SetProcessWindowStation(station).unwrap();
            let desktop = CreateDesktopW(
                w!("prueba"), PCWSTR::null(), None, Default::default(), all, None,
            )
            .unwrap();
            SetThreadDesktop(desktop).unwrap();
            CreateWindowExW(
                Default::default(), w!("STATIC"), w!("x"), WS_POPUP, 0, 0, 1, 1, None, None, None, None,
            )
            .unwrap()
        };
        crate::MAIN_HWND.store(owner.0 as isize, std::sync::atomic::Ordering::SeqCst);
        let screen = fake_desktop(&[(rect(0, 0, 8, 8), 1.0)], false);
        for allowed in [true, false, true] {
            let _ = settings::set_clipboard_history(allowed);
            copy_crop_to_clipboard(&screen, rect(0, 0, 8, 8)).unwrap();
            unsafe {
                OpenClipboard(owner).unwrap();
                assert!(IsClipboardFormatAvailable(CF_DIB).is_ok());
                assert!(IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("PNG"))).is_ok());
                for name in PRIVATE_FORMATS {
                    let format = RegisterClipboardFormatW(name);
                    assert_eq!(IsClipboardFormatAvailable(format).is_ok(), !allowed);
                    if !allowed {
                        let mem = HGLOBAL(GetClipboardData(format).unwrap().0);
                        assert_eq!(*GlobalLock(mem).cast::<u32>(), 0);
                        let _ = GlobalUnlock(mem);
                    }
                }
                CloseClipboard().unwrap();
            }
        }
    }

    use crate::capture::tests::{fake_desktop, rect};
    use crate::dib::Dib;

    #[test]
    fn dib_and_streaming_png_crop_preserve_exact_rgb() {
        assert!(Dib::new(0, 10).is_err());
        let mut dib = Dib::new(4, 4).expect("dib");
        assert_eq!(dib.pixels().len(), 4 * 4 * 4);
        // Paint pixel (2, 1) as R=255, G=128, B=64 (stored BGRA: 64, 128, 255, 255)
        let off = (1 * 4 + 2) * 4;
        dib.pixels_mut()[off..off + 4].copy_from_slice(&[64, 128, 255, 255]);

        let mut png_bytes = Vec::new();
        write_bgra_png(
            dib.pixels(),
            4,
            (2, 1, 1, 1),
            &mut png_bytes,
            png::Compression::Fast,
        )
        .expect("png");

        let decoder = png::Decoder::new(png_bytes.as_slice());
        let mut reader = decoder.read_info().expect("read png");
        let mut decoded = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut decoded).expect("frame");
        assert_eq!((info.width, info.height), (1, 1));
        assert!(reader.info().srgb.is_some(), "el archivo dice que es sRGB");
        assert_eq!(&decoded[..3], &[255, 128, 64]);

        // Also validate zero-copy CF_DIB packing + GlobalFree Drop guard
        let mut screen = fake_desktop(&[(rect(0, 0, 4, 4), 1.0)], false);
        screen.bgra = dib;
        let crop_rect = RECT {
            left: 1,
            top: 1,
            right: 3,
            bottom: 3,
        };
        let _dib_buf = GlobalBuf::from_crop_dib(&screen, crop_rect).expect("cf_dib");
    }
}
