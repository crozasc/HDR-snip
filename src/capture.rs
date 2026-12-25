use std::time::{Duration, Instant};

use half::f16;
use windows::core::{Interface, Result};
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{
    BOOL, ERROR_TIMEOUT, E_FAIL, E_POINTER, HWND, LPARAM, POINT, RECT, RPC_E_CHANGED_MODE,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFOEXW,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetCursorPos, GetLayeredWindowAttributes, GetWindowLongPtrW,
    IsIconic, IsWindowVisible, GWL_EXSTYLE, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA,
    WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use crate::diag::log;
use crate::dib::Dib;

/// Brillo lineal (medio flotante de 16 bits) a sRGB de 8 bits, para los 65536 valores posibles.
/// `white` es el blanco SDR del monitor: lo que brilla más se queda en blanco.
fn hdr_table(white: f32) -> Box<[u8; 65536]> {
    let inv = 1.0 / white.max(0.5);
    let mut table = Box::new([0u8; 65536]);
    for (bits, slot) in table.iter_mut().enumerate() {
        let x = (f16::from_bits(bits as u16).to_f32() * inv).clamp(0.0, 1.0);
        let srgb = if x <= 0.0031308 {
            x * 12.92
        } else {
            1.055 * x.powf(1.0 / 2.4) - 0.055
        };
        *slot = (srgb * 255.0).round() as u8;
    }
    table
}

#[derive(Debug, Clone)]
pub struct DisplayHdrInfo {
    #[allow(dead_code)]
    pub hdr_supported: bool,
    pub hdr_enabled: bool,
    pub sdr_white_mult: f32,
    pub sdr_white_nits: f32,
    #[allow(dead_code)]
    pub device_name: String,
}

impl Default for DisplayHdrInfo {
    fn default() -> Self {
        Self {
            hdr_supported: false,
            hdr_enabled: false,
            sdr_white_mult: 1.0,
            sdr_white_nits: 80.0,
            device_name: String::new(),
        }
    }
}

/// Un monitor dentro de la imagen capturada.
#[derive(Debug, Clone)]
pub struct MonitorArea {
    /// Posición dentro de la imagen, no en el escritorio.
    pub rect: RECT,
    /// 1.0 = 96 ppp.
    pub scale: f32,
    pub hdr_info: DisplayHdrInfo,
}

/// Todos los monitores en una sola imagen, colocados como en el escritorio.
pub struct CapturedScreen {
    pub width: u32,
    pub height: u32,
    /// Esquina superior izquierda de la imagen en el escritorio.
    pub origin: POINT,
    pub monitors: Vec<MonitorArea>,
    /// Ventanas visibles dentro de la imagen, de la más cercana a la más lejana.
    pub windows: Vec<RECT>,
    pub bgra: Dib,
    pub capture_ms: f64,
}

impl CapturedScreen {
    pub fn clamp_crop(&self, rect: RECT) -> (u32, u32, u32, u32) {
        let max_w = self.width as i32;
        let max_h = self.height as i32;
        let x0 = rect.left.clamp(0, max_w.saturating_sub(1)) as u32;
        let y0 = rect.top.clamp(0, max_h.saturating_sub(1)) as u32;
        let x1 = rect.right.clamp(x0 as i32 + 1, max_w) as u32;
        let y1 = rect.bottom.clamp(y0 as i32 + 1, max_h) as u32;
        (x0, y0, x1 - x0, y1 - y0)
    }

    /// Monitor que contiene el punto o, si cae en un hueco entre pantallas, el más cercano.
    pub fn monitor_at(&self, x: i32, y: i32) -> usize {
        let away = |v: i32, lo: i32, hi: i32| (lo - v).max(v - hi + 1).max(0) as i64;
        (0..self.monitors.len())
            .min_by_key(|&i| {
                let r = self.monitors[i].rect;
                let (dx, dy) = (away(x, r.left, r.right), away(y, r.top, r.bottom));
                dx * dx + dy * dy
            })
            .unwrap_or(0)
    }

    /// Ventana que se ve en ese punto.
    pub fn window_at(&self, x: i32, y: i32) -> Option<RECT> {
        let inside = |r: &&RECT| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y);
        self.windows.iter().find(inside).copied()
    }

    pub fn full_rect(&self) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        }
    }
}

fn monitor_info(hmon: HMONITOR) -> Option<(RECT, String)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _ as *mut _) }.as_bool() {
        return None;
    }
    let name = &info.szDevice;
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Some((
        info.monitorInfo.rcMonitor,
        String::from_utf16_lossy(&name[..len]),
    ))
}

/// HDR del monitor donde está el cursor, para el menú de la bandeja.
pub fn hdr_info_under_cursor() -> DisplayHdrInfo {
    let mut pt = POINT::default();
    let hmon = unsafe {
        let _ = GetCursorPos(&mut pt);
        MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY)
    };
    query_display_hdr_info(&monitor_info(hmon).map(|(_, name)| name).unwrap_or_default())
}

fn all_monitors() -> Vec<HMONITOR> {
    unsafe extern "system" fn add(hm: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        (*(data.0 as *mut Vec<HMONITOR>)).push(hm);
        BOOL(1)
    }
    let mut list: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(add),
            LPARAM(&mut list as *mut _ as isize),
        );
    }
    list
}

/// Posición de la ventana en el escritorio, o `None` si no se ve o no se puede pulsar.
fn window_rect(hwnd: HWND) -> Option<RECT> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_EX_TRANSPARENT.0 != 0 {
            return None;
        }
        let (mut alpha, mut flags) = (255u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
        if style & WS_EX_LAYERED.0 != 0
            && GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && flags.0 & LWA_ALPHA.0 != 0
            && alpha == 0
        {
            return None;
        }
        // Windows oculta así las apps en segundo plano y las de otros escritorios virtuales.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        if cloaked != 0 {
            return None;
        }
        let mut class = [0u16; 32];
        let len = GetClassNameW(hwnd, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..len]);
        if matches!(class.as_str(), "Progman" | "WorkerW") {
            return None; // el escritorio
        }
        // Sin la sombra ni el borde invisible que sí incluye `GetWindowRect`.
        let mut r = RECT::default();
        let size = std::mem::size_of::<RECT>() as u32;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            size,
        )
        .ok()?;
        Some(r)
    }
}

/// Ventanas visibles recortadas a la imagen, en el orden en que se tapan unas a otras.
fn visible_windows(desktop: RECT) -> Vec<RECT> {
    unsafe extern "system" fn add(hwnd: HWND, data: LPARAM) -> BOOL {
        if let Some(r) = window_rect(hwnd) {
            (*(data.0 as *mut Vec<RECT>)).push(r);
        }
        BOOL(1)
    }
    let mut list: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&mut list as *mut _ as isize));
    }
    list.into_iter()
        .map(|r| RECT {
            left: r.left.max(desktop.left) - desktop.left,
            top: r.top.max(desktop.top) - desktop.top,
            right: r.right.min(desktop.right) - desktop.left,
            bottom: r.bottom.min(desktop.bottom) - desktop.top,
        })
        .filter(|r| r.right - r.left >= 16 && r.bottom - r.top >= 16)
        .collect()
}

fn monitor_scale(hmon: HMONITOR) -> f32 {
    let (mut x, mut y) = (96u32, 96u32);
    match unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        Ok(()) => (x as f32 / 96.0).clamp(1.0, 3.0),
        Err(_) => 1.0,
    }
}

pub fn query_display_hdr_info(target_device: &str) -> DisplayHdrInfo {
    unsafe {
        let mut num_paths = 0u32;
        let mut num_modes = 0u32;
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut num_paths, &mut num_modes)
            .is_err()
            || num_paths == 0
        {
            return DisplayHdrInfo::default();
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); num_paths as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); num_modes.max(1) as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut num_paths,
            paths.as_mut_ptr(),
            &mut num_modes,
            modes.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return DisplayHdrInfo::default();
        }

        let mut fallback: Option<DisplayHdrInfo> = None;
        for path in &paths[..num_paths as usize] {
            let mut src_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            let gdi_name = if DisplayConfigGetDeviceInfo(&mut src_name.header) == 0 {
                let len = src_name
                    .viewGdiDeviceName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(src_name.viewGdiDeviceName.len());
                String::from_utf16_lossy(&src_name.viewGdiDeviceName[..len])
            } else {
                String::new()
            };

            let mut adv = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size: std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            let adv_ok = DisplayConfigGetDeviceInfo(&mut adv.header) == 0;

            let mut sdr = DISPLAYCONFIG_SDR_WHITE_LEVEL {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                    size: std::mem::size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            let sdr_ok = DisplayConfigGetDeviceInfo(&mut sdr.header) == 0;

            let val = if adv_ok { adv.Anonymous.value } else { 0 };
            let hdr_supported = (val & 1) != 0;
            let hdr_enabled = (val & 2) != 0;
            let mult = if sdr_ok && sdr.SDRWhiteLevel > 0 {
                (sdr.SDRWhiteLevel as f32 / 1000.0).max(0.5)
            } else {
                1.0
            };
            let info = DisplayHdrInfo {
                hdr_supported,
                hdr_enabled,
                sdr_white_mult: mult,
                sdr_white_nits: (mult * 80.0).max(40.0),
                device_name: gdi_name.clone(),
            };
            if !target_device.is_empty() && gdi_name.eq_ignore_ascii_case(target_device) {
                return info;
            }
            if fallback.is_none() {
                fallback = Some(info);
            }
        }
        fallback.unwrap_or_default()
    }
}

struct CaptureApartment(bool);

impl CaptureApartment {
    fn enter() -> Result<Self> {
        match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => Ok(Self(true)),
            Err(err) if err.code() == RPC_E_CHANGED_MODE => Ok(Self(false)),
            Err(err) => Err(err),
        }
    }
}

impl Drop for CaptureApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() };
        }
    }
}

/// Captura en marcha de un monitor. Se cierra al soltarla.
struct MonitorCapture {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    hdr: bool,
}

impl Drop for MonitorCapture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

impl MonitorCapture {
    fn start(device: &IDirect3DDevice, hmon: HMONITOR, hdr: bool) -> Result<Self> {
        let interop: IGraphicsCaptureItemInterop =
            windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(hmon)? };
        let format = if hdr {
            DirectXPixelFormat::R16G16B16A16Float
        } else {
            DirectXPixelFormat::B8G8R8A8UIntNormalized
        };
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(device, format, 2, item.Size()?)?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetIsCursorCaptureEnabled(false);
        session.StartCapture()?;
        Ok(Self { pool, session, hdr })
    }

    /// Espera el primer fotograma y lo copia en `area`, dentro de la imagen de ancho `width`.
    fn copy_into(
        &self,
        ctx: &ID3D11DeviceContext,
        deadline: Instant,
        area: &MonitorArea,
        image: &mut [u8],
        width: usize,
    ) -> Result<()> {
        let frame = loop {
            if let Ok(f) = self.pool.TryGetNextFrame() {
                break f;
            }
            if Instant::now() >= deadline {
                return Err(ERROR_TIMEOUT.to_hresult().into());
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let tex: ID3D11Texture2D = unsafe { access.GetInterface()? };

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { tex.GetDesc(&mut desc) };
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.MiscFlags = 0;

        let mut staging: Option<ID3D11Texture2D> = None;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let staging = unsafe {
            ctx.GetDevice()?
                .CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.ok_or(E_POINTER)?;
            ctx.CopyResource(&staging, &tex);
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            staging
        };

        let r = area.rect;
        // La resolución pudo cambiar justo ahora: se copia solo lo que cabe.
        let w = (desc.Width as usize).min((r.right - r.left) as usize);
        let h = (desc.Height as usize).min((r.bottom - r.top) as usize);
        let bytes_per_px = if self.hdr { 8 } else { 4 };
        let table = self.hdr.then(|| hdr_table(area.hdr_info.sdr_white_mult));
        for y in 0..h {
            let start = ((r.top as usize + y) * width + r.left as usize) * 4;
            let dst = &mut image[start..start + w * 4];
            // SAFETY: la textura mapeada tiene `desc.Height` filas de `RowPitch` bytes.
            let src = unsafe {
                let row = (mapped.pData as *const u8).add(y * mapped.RowPitch as usize);
                std::slice::from_raw_parts(row, w * bytes_per_px)
            };
            match &table {
                Some(table) => hdr_row(src, dst, table),
                None => sdr_row(src, dst),
            }
        }
        unsafe { ctx.Unmap(&staging, 0) };
        let _ = frame.Close();
        Ok(())
    }
}

/// RGBA de medios flotantes a BGRA de 8 bits.
fn hdr_row(src: &[u8], dst: &mut [u8], table: &[u8; 65536]) {
    let value = |lo: u8, hi: u8| table[u16::from_le_bytes([lo, hi]) as usize];
    for (s, d) in src.as_chunks::<8>().0.iter().zip(dst.as_chunks_mut::<4>().0) {
        *d = [
            value(s[4], s[5]),
            value(s[2], s[3]),
            value(s[0], s[1]),
            255,
        ];
    }
}

fn sdr_row(src: &[u8], dst: &mut [u8]) {
    dst.copy_from_slice(src);
    for px in dst.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
}

/// Rectángulo que abarca todos los monitores, en coordenadas del escritorio.
fn bounding_rect(rects: impl IntoIterator<Item = RECT>) -> Option<RECT> {
    rects.into_iter().reduce(|a, b| RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    })
}

fn create_device() -> Result<(IDirect3DDevice, ID3D11DeviceContext)> {
    let mut device: Option<ID3D11Device> = None;
    let mut ctx: Option<ID3D11DeviceContext> = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut ctx),
        )?;
        let dxgi: IDXGIDevice = device.ok_or(E_POINTER)?.cast()?;
        let winrt = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        Ok((winrt, ctx.ok_or(E_POINTER)?))
    }
}

/// Captura todos los monitores a la vez. Si uno falla queda en negro; si fallan todos, da error.
pub fn capture_desktop() -> Result<CapturedScreen> {
    let t0 = Instant::now();
    let found: Vec<(HMONITOR, RECT, String)> = all_monitors()
        .into_iter()
        .filter_map(|hm| monitor_info(hm).map(|(rect, name)| (hm, rect, name)))
        .collect();
    let desktop = bounding_rect(found.iter().map(|f| f.1)).ok_or(E_FAIL)?;
    let width = (desktop.right - desktop.left) as u32;
    let height = (desktop.bottom - desktop.top) as u32;

    let monitors: Vec<MonitorArea> = found
        .iter()
        .map(|(hm, r, name)| MonitorArea {
            rect: RECT {
                left: r.left - desktop.left,
                top: r.top - desktop.top,
                right: r.right - desktop.left,
                bottom: r.bottom - desktop.top,
            },
            scale: monitor_scale(*hm),
            hdr_info: query_display_hdr_info(name),
        })
        .collect();

    let _apartment = CaptureApartment::enter()?;
    let (device, ctx) = create_device()?;
    let mut bgra = Dib::new(width, height)?;
    let image = bgra.pixels_mut();
    if monitors.len() > 1 {
        // Los huecos entre monitores de distinto tamaño quedan en negro opaco.
        for px in image.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }

    let windows = visible_windows(desktop);

    // Se arrancan todas antes de esperar a ninguna: así son casi del mismo instante.
    let captures: Vec<Result<MonitorCapture>> = found
        .iter()
        .zip(&monitors)
        .map(|((hm, _, _), area)| MonitorCapture::start(&device, *hm, area.hdr_info.hdr_enabled))
        .collect();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut done = 0;
    let mut last_error = E_FAIL.into();
    for (i, (capture, area)) in captures.into_iter().zip(&monitors).enumerate() {
        let result =
            capture.and_then(|c| c.copy_into(&ctx, deadline, area, image, width as usize));
        match result {
            Ok(()) => done += 1,
            Err(e) => {
                log(&format!("no se pudo capturar el monitor {}: {e}", i + 1));
                last_error = e;
            }
        }
    }
    if done == 0 {
        return Err(last_error);
    }

    Ok(CapturedScreen {
        width,
        height,
        origin: POINT {
            x: desktop.left,
            y: desktop.top,
        },
        monitors,
        windows,
        bgra,
        capture_ms: t0.elapsed().as_secs_f64() * 1000.0,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows::Win32::System::Com::CoIncrementMTAUsage;
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };

    /// Escritorio de mentira con los monitores indicados: posición y escala.
    pub fn fake_desktop(rects: &[(RECT, f32)], hdr: bool) -> CapturedScreen {
        let all = bounding_rect(rects.iter().map(|r| r.0)).unwrap();
        assert_eq!((all.left, all.top), (0, 0));
        let (width, height) = (all.right as u32, all.bottom as u32);
        CapturedScreen {
            width,
            height,
            origin: POINT {
                x: -30000,
                y: -30000,
            },
            monitors: rects
                .iter()
                .map(|&(rect, scale)| MonitorArea {
                    rect,
                    scale,
                    hdr_info: DisplayHdrInfo {
                        hdr_enabled: hdr,
                        ..Default::default()
                    },
                })
                .collect(),
            windows: Vec::new(),
            bgra: Dib::new(width, height).unwrap(),
            capture_ms: 0.0,
        }
    }

    pub fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn hdr_white_level_maps_to_white() {
        let table = hdr_table(2.5);
        let at = |x: f32| table[f16::from_f32(x).to_bits() as usize];
        assert_eq!((at(0.0), at(2.5), at(9.0), at(-1.0)), (0, 255, 255, 0));
        // Gris medio: 0.2140 lineal es 127-128 en sRGB.
        assert!((127..=128).contains(&at(0.2140 * 2.5)));
        let px: Vec<u8> = [2.5f32, 0.0, 9.0, 1.0]
            .iter()
            .flat_map(|&v| f16::from_f32(v).to_bits().to_le_bytes())
            .collect();
        let mut out = [0u8; 4];
        hdr_row(&px, &mut out, &table);
        assert_eq!(out, [255, 0, 255, 255], "RGBA pasa a BGRA");
    }

    #[test]
    #[ignore = "necesita pantalla: cargo test -- --ignored"]
    fn real_desktop_is_captured() {
        // `main` deja COM iniciado mientras vive el proceso. Cada prueba va en un hilo que termina, y
        // al apagarse COM Windows descarga DLL que aún usan sus propios hilos.
        unsafe { CoIncrementMTAUsage() }.unwrap();
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        for _ in 0..5 {
            let s = capture_desktop().unwrap();
            println!("ventanas: {:?}", s.windows);
            println!("{}x{} {:.0} ms {:?}", s.width, s.height, s.capture_ms, s.monitors);
            assert!(s.bgra.pixels().as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        }
    }

    #[test]
    fn points_belong_to_the_nearest_monitor() {
        // El segundo es más bajo: a su derecha abajo hay un hueco.
        let s = fake_desktop(&[(rect(0, 0, 800, 600), 1.0), (rect(800, 0, 1200, 300), 1.5)], false);
        assert_eq!((s.width, s.height), (1200, 600));
        assert_eq!(s.monitor_at(799, 10), 0);
        assert_eq!(s.monitor_at(800, 10), 1);
        assert_eq!(s.monitor_at(1100, 350), 1);
        assert_eq!(s.monitor_at(810, 590), 0);
    }

    #[test]
    fn bounds_cover_monitors_left_of_the_main_one() {
        let b = bounding_rect([rect(0, 0, 1920, 1080), rect(-2560, -200, 0, 1240)]).unwrap();
        assert_eq!(b, rect(-2560, -200, 1920, 1240));
    }
}
