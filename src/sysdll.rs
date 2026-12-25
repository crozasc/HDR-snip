//! `d3d11.dll` y `dwmapi.dll`, cargadas siempre desde System32. Enlazadas de la forma normal,
//! Windows las buscaría antes en la carpeta del programa: con la versión portátil abierta en
//! Descargas, se ejecutaría cualquier DLL con ese nombre que hubiera allí.

use std::ffi::c_void;

use windows::core::{s, w, Error, IInspectable, Interface, Result, HRESULT, PCSTR, PCWSTR};
use windows::Win32::Foundation::{E_POINTER, HANDLE, HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_FLAG,
    D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
    LOAD_LIBRARY_SEARCH_USER_DIRS,
};

type CreateDevice = unsafe extern "system" fn(
    *mut c_void,
    D3D_DRIVER_TYPE,
    HMODULE,
    D3D11_CREATE_DEVICE_FLAG,
    *const D3D_FEATURE_LEVEL,
    u32,
    u32,
    *mut Option<ID3D11Device>,
    *mut D3D_FEATURE_LEVEL,
    *mut Option<ID3D11DeviceContext>,
) -> HRESULT;
type ToWinRt = unsafe extern "system" fn(*mut c_void, *mut Option<IInspectable>) -> HRESULT;
type GetAttribute = unsafe extern "system" fn(HWND, u32, *mut c_void, u32) -> HRESULT;
type SetAttribute = unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> HRESULT;

/// Quita la carpeta del programa de la búsqueda de las DLL que se carguen a partir de ahora.
pub fn only_system_dlls() {
    let _ = unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS)
    };
}

/// Dirección de una función. La DLL no se libera nunca: cargarla otra vez no cuesta nada.
fn function(dll: PCWSTR, name: PCSTR) -> Result<unsafe extern "system" fn() -> isize> {
    unsafe {
        let module = LoadLibraryExW(dll, HANDLE::default(), LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        GetProcAddress(module, name).ok_or_else(Error::from_win32)
    }
}

pub fn create_d3d_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut ctx) = (None, None);
    unsafe {
        // SAFETY: el tipo es el de la función en la documentación de Windows, como en las demás.
        let create: CreateDevice =
            std::mem::transmute(function(w!("d3d11.dll"), s!("D3D11CreateDevice"))?);
        create(
            std::ptr::null_mut(),
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            std::ptr::null(),
            0,
            D3D11_SDK_VERSION,
            &mut device,
            std::ptr::null_mut(),
            &mut ctx,
        )
        .ok()?;
    }
    Ok((device.ok_or(E_POINTER)?, ctx.ok_or(E_POINTER)?))
}

/// El mismo dispositivo, en la forma que piden las funciones de captura.
pub fn winrt_device(dxgi: &IDXGIDevice) -> Result<IInspectable> {
    let mut result = None;
    unsafe {
        let convert: ToWinRt = std::mem::transmute(function(
            w!("d3d11.dll"),
            s!("CreateDirect3D11DeviceFromDXGIDevice"),
        )?);
        convert(dxgi.as_raw(), &mut result).ok()?;
    }
    Ok(result.ok_or(E_POINTER)?)
}

/// Lee un atributo de la ventana. `T` debe ser el tipo que Windows documenta para `attr`.
pub unsafe fn dwm_get<T>(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: &mut T) -> Result<()> {
    let get: GetAttribute =
        std::mem::transmute(function(w!("dwmapi.dll"), s!("DwmGetWindowAttribute"))?);
    let size = std::mem::size_of::<T>() as u32;
    get(hwnd, attr.0 as u32, (value as *mut T).cast(), size).ok()
}

/// Cambia un atributo de la ventana. `T` debe ser el tipo que Windows documenta para `attr`.
pub unsafe fn dwm_set<T>(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: &T) -> Result<()> {
    let set: SetAttribute =
        std::mem::transmute(function(w!("dwmapi.dll"), s!("DwmSetWindowAttribute"))?);
    let size = std::mem::size_of::<T>() as u32;
    set(hwnd, attr.0 as u32, (value as *const T).cast(), size).ok()
}
