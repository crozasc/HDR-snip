use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
    EndPaint, GdiFlush, GetDC, GetTextExtentPoint32W, InvalidateRect, ReleaseDC, SelectObject,
    SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_CENTER, DT_LEFT, DT_SINGLELINE, DT_VCENTER, FF_MODERN, FF_SWISS, FIXED_PITCH,
    FW_MEDIUM, FW_SEMIBOLD, HDC, HFONT, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, SetFocus, VIRTUAL_KEY, VK_C, VK_CONTROL, VK_DOWN,
    VK_ESCAPE, VK_F, VK_LEFT, VK_RETURN, VK_RIGHT, VK_S, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos,
    GetForegroundWindow, GetWindowRect, IsWindowVisible, PostMessageW, WM_CAPTURECHANGED,
    GetWindowLongPtrW, LoadCursorW, RegisterClassW, SetCursor, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_SIZEALL, IDC_SIZENESW,
    IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WM_CREATE, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::capture::CapturedScreen;
use crate::clipboard::{
    copy_crop_to_clipboard, prompt_save_png_dialog, save_crop_png, save_crop_to_daily_folder, write_bgra_png,
};
use crate::dib::Dib;
use crate::diag::log;
use crate::settings::{self, tr, Hotkey};
use crate::ui_draw::{Canvas, Rgba};

const COL_SURFACE: Rgba = Rgba::new(17, 19, 23, 244);
const COL_SURFACE_BORDER: Rgba = Rgba::new(255, 255, 255, 52);
const COL_OUTER_HALO: Rgba = Rgba::new(0, 0, 0, 145);
const COL_DIVIDER: Rgba = Rgba::new(255, 255, 255, 42);

// Con texto blanco encima: el contraste no debe bajar de 4,5 (lo comprueba una prueba).
const COL_PRIMARY: Rgba = Rgba::rgb(4, 116, 84);
const COL_PRIMARY_HOVER: Rgba = Rgba::rgb(4, 133, 95);
const COL_PRIMARY_RIM: Rgba = Rgba::new(255, 255, 255, 46);
const COL_PRIMARY_RIM_HOVER: Rgba = Rgba::new(255, 255, 255, 120);
const COL_PRIMARY_KBD_BG: Rgba = Rgba::new(0, 0, 0, 68);
const COL_PRIMARY_KBD_BD: Rgba = Rgba::new(255, 255, 255, 72);

const COL_SEC_HOVER_BG: Rgba = Rgba::new(255, 255, 255, 32);
const COL_SEC_HOVER_BD: Rgba = Rgba::new(255, 255, 255, 26);
const COL_SEC_KBD_BG: Rgba = Rgba::new(255, 255, 255, 26);
const COL_SEC_KBD_BD: Rgba = Rgba::new(255, 255, 255, 40);

const COL_CANCEL_HOVER_BG: Rgba = Rgba::new(244, 63, 94, 58);
const COL_CANCEL_HOVER_BD: Rgba = Rgba::new(251, 113, 133, 96);
const COL_CANCEL_KBD_HOVER_BG: Rgba = Rgba::new(244, 63, 94, 46);
const COL_CANCEL_KBD_HOVER_BD: Rgba = Rgba::new(253, 164, 175, 96);

const COL_ICON_WHITE: Rgba = Rgba::rgb(255, 255, 255);
const COL_ICON_SEC: Rgba = Rgba::rgb(236, 239, 244);
const COL_ICON_MUTED: Rgba = Rgba::rgb(203, 213, 225);
const COL_ICON_ROSE: Rgba = Rgba::rgb(253, 164, 175);

const COL_FRAME_LIGHT: Rgba = Rgba::new(229, 231, 235, 245);
const COL_FRAME_DARK: Rgba = Rgba::new(0, 0, 0, 170);
const COL_HDR_DOT: Rgba = Rgba::rgb(16, 185, 129);
const COL_WINDOW: Rgba = Rgba::rgb(52, 211, 153);

/// Los botones salen junto al cursor: durante este tiempo un clic no los pulsa.
const BAR_GUARD: Duration = Duration::from_millis(300);

const fn colorref(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragMode {
    None,
    Creating,
    Moving,
    ResizeNW,
    ResizeN,
    ResizeNE,
    ResizeE,
    ResizeSE,
    ResizeS,
    ResizeSW,
    ResizeW,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolbarBtn {
    Copy,
    Save,
    Full,
    Cancel,
}

struct ButtonLayout {
    kind: ToolbarBtn,
    rect: RECT,
    label: &'static str,
    keycap: &'static str,
    icon_cx: f32,
    text_x: i32,
    keycap_rect: RECT,
}

struct OverlayState {
    screen: CapturedScreen,
    /// Monitor donde se dibujan la ayuda y los botones.
    mon: usize,
    scale: f32,
    /// Zona del fondo con algo dibujado encima. `None`: hay que rehacerlo entero.
    drawn: Option<RECT>,
    bmp_back: Dib,
    font_ui_bold: HFONT,
    font_ui_med: HFONT,
    font_mono: HFONT,
    font_keycap: HFONT,
    has_selection: bool,
    sel: RECT,
    drag_mode: DragMode,
    anchor: POINT,
    orig_sel: RECT,
    /// Selección anterior, por si el nuevo arrastre resulta ser un clic suelto.
    prev_sel: Option<RECT>,
    hover_btn: Option<ToolbarBtn>,
    /// Ayuda de arriba tal como se dibujó; `None` si no se ve.
    hint: Option<HintLayout>,
    /// El último clic fue en un botón: el segundo de un doble clic no debe copiar.
    clicked_button: bool,
    /// El último clic seleccionó una ventana: el segundo de un doble clic la copia.
    clicked_window: bool,
    /// Botón pulsado: actúa al soltar encima de él.
    pressed_btn: Option<ToolbarBtn>,
    /// Segundo clic de un doble clic: copia al soltar si no se arrastró.
    copy_on_release: bool,
    press_pos: POINT,
    /// Cuándo aparecieron los botones, para no aceptar un clic que no iba para ellos.
    bar_since: Instant,
    /// Selección hecha con un clic (ventana o pantalla): arrastrar dentro recorta, no la mueve.
    auto_sel: bool,
    /// Ventana bajo el cursor mientras no hay selección.
    hover_win: Option<RECT>,
    /// Última posición del ratón, para la lupa.
    cursor: POINT,
    bar_rect: RECT,
    divider_x: i32,
    buttons: Vec<ButtonLayout>,
    on_close_cb: Option<Box<dyn FnOnce()>>,
}

impl OverlayState {
    #[inline]
    fn px(&self, logical: f32) -> i32 {
        (logical * self.scale).round() as i32
    }

    fn normalized_sel(&self) -> RECT {
        RECT {
            left: self
                .sel
                .left
                .min(self.sel.right)
                .clamp(0, self.screen.width as i32),
            top: self
                .sel
                .top
                .min(self.sel.bottom)
                .clamp(0, self.screen.height as i32),
            right: self
                .sel
                .left
                .max(self.sel.right)
                .clamp(0, self.screen.width as i32),
            bottom: self
                .sel
                .top
                .max(self.sel.bottom)
                .clamp(0, self.screen.height as i32),
        }
    }

    fn sel_valid(&self) -> bool {
        if !self.has_selection {
            return false;
        }
        let r = self.normalized_sel();
        (r.right - r.left) >= 4 && (r.bottom - r.top) >= 4
    }

    fn mon_rect(&self) -> RECT {
        self.screen.monitors[self.mon].rect
    }

    /// Cambia el monitor de los botones y adapta las fuentes a su escala.
    fn set_monitor(&mut self, mon: usize) {
        self.mon = mon;
        let scale = self.screen.monitors[mon].scale;
        if scale != self.scale {
            self.scale = scale;
            self.delete_fonts();
            self.create_fonts();
        }
    }

    /// Parte de la selección que se ve en el monitor de los botones.
    fn visible_sel(&self) -> RECT {
        let r = self.normalized_sel();
        let m = self.mon_rect();
        RECT {
            left: r.left.clamp(m.left, m.right),
            top: r.top.clamp(m.top, m.bottom),
            right: r.right.clamp(m.left, m.right),
            bottom: r.bottom.clamp(m.top, m.bottom),
        }
    }

    fn cursor_monitor(&self) -> usize {
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let o = self.screen.origin;
        self.screen.monitor_at(pt.x - o.x, pt.y - o.y)
    }

    /// Selecciona un monitor entero; si ya lo estaba y hay más, todos.
    fn select_full(&mut self, mon: usize) {
        let target = self.screen.monitors[mon].rect;
        let whole = self.screen.monitors.len() > 1 && self.sel_valid() && self.normalized_sel() == target;
        self.set_monitor(mon);
        self.select_rect(if whole { self.screen.full_rect() } else { target });
    }

    fn select_rect(&mut self, r: RECT) {
        self.sel = r;
        self.has_selection = true;
        self.auto_sel = true;
        self.bar_since = Instant::now();
        self.drag_mode = DragMode::None;
        self.compute_toolbar();
    }

    /// Mueve la selección o, con `resize`, su esquina inferior derecha. No sale de la imagen.
    fn nudge(&mut self, dx: i32, dy: i32, resize: bool) {
        if !self.sel_valid() || self.drag_mode != DragMode::None {
            return;
        }
        let mut r = self.normalized_sel();
        let (w, h) = (self.screen.width as i32, self.screen.height as i32);
        if resize {
            r.right = (r.right + dx).clamp((r.left + 4).min(w), w);
            r.bottom = (r.bottom + dy).clamp((r.top + 4).min(h), h);
        } else {
            let dx = dx.clamp(-r.left, w - r.right);
            let dy = dy.clamp(-r.top, h - r.bottom);
            r = RECT {
                left: r.left + dx,
                top: r.top + dy,
                right: r.right + dx,
                bottom: r.bottom + dy,
            };
        }
        self.sel = r;
        let v = self.visible_sel();
        if v.right <= v.left || v.bottom <= v.top {
            // Ha pasado entera a otro monitor: los botones la siguen.
            let center = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            self.set_monitor(self.screen.monitor_at(center.0, center.1));
        }
        self.compute_toolbar();
    }

    /// Ventana que se seleccionaría con un clic: no debajo de la ayuda.
    fn clickable_window(&self, x: i32, y: i32) -> Option<RECT> {
        let on_hint = self.hint.is_some_and(|h| {
            (h.bar.left..h.bar.right).contains(&x) && (h.bar.top..h.bar.bottom).contains(&y)
        });
        if on_hint || self.sel_valid() {
            return None;
        }
        self.screen.window_at(x, y)
    }

    /// Esquina superior izquierda de la lupa: junto al cursor y sin salir del monitor.
    fn loupe_pos(&self, side: i32) -> (i32, i32) {
        let m = self.mon_rect();
        let gap = self.px(22.0);
        let place = |at: i32, hi: i32| {
            if at + gap + side + 4 <= hi {
                at + gap
            } else {
                at - gap - side
            }
        };
        (place(self.cursor.x, m.right), place(self.cursor.y, m.bottom))
    }

    fn hit_handle(&self, x: i32, y: i32) -> DragMode {
        if !self.sel_valid() {
            return DragMode::None;
        }
        let r = self.normalized_sel();
        let pad = self.px(9.0).max(8);
        let near_l = (x - r.left).abs() <= pad;
        let near_r = (x - r.right).abs() <= pad;
        let near_t = (y - r.top).abs() <= pad;
        let near_b = (y - r.bottom).abs() <= pad;
        let in_x = x >= r.left - pad && x <= r.right + pad;
        let in_y = y >= r.top - pad && y <= r.bottom + pad;

        if near_l && near_t {
            DragMode::ResizeNW
        } else if near_r && near_t {
            DragMode::ResizeNE
        } else if near_l && near_b {
            DragMode::ResizeSW
        } else if near_r && near_b {
            DragMode::ResizeSE
        } else if near_t && in_x {
            DragMode::ResizeN
        } else if near_b && in_x {
            DragMode::ResizeS
        } else if near_l && in_y {
            DragMode::ResizeW
        } else if near_r && in_y {
            DragMode::ResizeE
        } else if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
            DragMode::Moving
        } else {
            DragMode::None
        }
    }

    fn compute_toolbar(&mut self) {
        self.buttons.clear();
        if !self.sel_valid() || self.drag_mode != DragMode::None {
            return;
        }
        let r = self.visible_sel();
        let m = self.mon_rect();
        // Con un monitor ya seleccionado, el botón pasa a seleccionarlos todos.
        let full_label = if self.screen.monitors.len() > 1 && self.normalized_sel() == m {
            tr("Todas las pantallas", "All screens")
        } else {
            tr("Pantalla completa", "Full screen")
        };

        let tmp_dc = unsafe { CreateCompatibleDC(HDC::default()) };
        let w_copy = measure_text_w(tmp_dc, self.font_ui_bold, tr("Copiar", "Copy"));
        let w_save = measure_text_w(tmp_dc, self.font_ui_med, tr("Guardar", "Save"));
        let w_full = measure_text_w(tmp_dc, self.font_ui_med, full_label);
        let w_kbd_s = measure_text_w(tmp_dc, self.font_keycap, "S");
        let w_kbd_f = measure_text_w(tmp_dc, self.font_keycap, "F");
        let w_kbd_esc = measure_text_w(tmp_dc, self.font_keycap, "Esc");
        unsafe {
            let _ = DeleteDC(tmp_dc);
        }

        let pad_outer = self.px(5.0);
        let btn_h = self.px(34.0);
        let gap = self.px(4.0);
        let div_slot = self.px(11.0);
        let icon_w = self.px(14.0);
        let kbd_h = self.px(19.0);
        let kbd_pad_x = self.px(6.0);
        let arrow_w = self.px(21.0);

        struct Spec {
            kind: ToolbarBtn,
            label: &'static str,
            keycap: &'static str,
            label_w: i32,
            kbd_w: i32,
            pad_l: i32,
            pad_r: i32,
            gap_icon_lbl: i32,
            gap_lbl_kbd: i32,
        }

        let specs = [
            Spec {
                kind: ToolbarBtn::Copy,
                label: tr("Copiar", "Copy"),
                keycap: "",
                label_w: w_copy,
                kbd_w: arrow_w,
                pad_l: self.px(11.0),
                pad_r: self.px(9.0),
                gap_icon_lbl: self.px(7.0),
                gap_lbl_kbd: self.px(8.0),
            },
            Spec {
                kind: ToolbarBtn::Save,
                label: tr("Guardar", "Save"),
                keycap: "S",
                label_w: w_save,
                kbd_w: (w_kbd_s + kbd_pad_x * 2).max(self.px(19.0)),
                pad_l: self.px(10.0),
                pad_r: self.px(9.0),
                gap_icon_lbl: self.px(6.0),
                gap_lbl_kbd: self.px(7.0),
            },
            Spec {
                kind: ToolbarBtn::Full,
                label: full_label,
                keycap: "F",
                label_w: w_full,
                kbd_w: (w_kbd_f + kbd_pad_x * 2).max(self.px(19.0)),
                pad_l: self.px(10.0),
                pad_r: self.px(9.0),
                gap_icon_lbl: self.px(6.0),
                gap_lbl_kbd: self.px(7.0),
            },
            Spec {
                kind: ToolbarBtn::Cancel,
                label: "",
                keycap: "Esc",
                label_w: 0,
                kbd_w: (w_kbd_esc + kbd_pad_x * 2).max(self.px(28.0)),
                pad_l: self.px(9.0),
                pad_r: self.px(9.0),
                gap_icon_lbl: 0,
                gap_lbl_kbd: self.px(6.0),
            },
        ];

        let btn_widths: Vec<i32> = specs
            .iter()
            .map(|sp| {
                sp.pad_l
                    + icon_w
                    + if sp.label_w > 0 {
                        sp.gap_icon_lbl + sp.label_w
                    } else {
                        0
                    }
                    + sp.gap_lbl_kbd
                    + sp.kbd_w
                    + sp.pad_r
            })
            .collect();

        let inner_w =
            btn_widths[0] + gap + btn_widths[1] + gap + btn_widths[2] + div_slot + btn_widths[3];
        let total_w = inner_w + pad_outer * 2;
        let bar_h = btn_h + pad_outer * 2;
        let margin = self.px(10.0);

        let mut bar_x = (r.right - total_w).max(r.left);
        let min_x = m.left + margin;
        bar_x = bar_x.clamp(min_x, (m.right - total_w - margin).max(min_x));
        let bar_y = if r.bottom + margin + bar_h <= m.bottom - margin {
            r.bottom + margin
        } else if r.top - margin - bar_h >= m.top + margin {
            r.top - margin - bar_h
        } else {
            (r.bottom - bar_h - self.px(14.0)).max(m.top + margin)
        };

        self.bar_rect = RECT {
            left: bar_x,
            top: bar_y,
            right: bar_x + total_w,
            bottom: bar_y + bar_h,
        };

        let mut cx = bar_x + pad_outer;
        let cy = bar_y + pad_outer;
        let kbd_y = cy + (btn_h - kbd_h) / 2;

        for (idx, sp) in specs.iter().enumerate() {
            let bw = btn_widths[idx];
            let icon_cx = (cx + sp.pad_l) as f32 + icon_w as f32 * 0.5;
            let text_x = cx + sp.pad_l + icon_w + sp.gap_icon_lbl;
            let kbd_x = cx + bw - sp.pad_r - sp.kbd_w;

            let keycap_rect = RECT {
                left: kbd_x,
                top: kbd_y,
                right: kbd_x + sp.kbd_w,
                bottom: kbd_y + kbd_h,
            };

            self.buttons.push(ButtonLayout {
                kind: sp.kind,
                rect: RECT {
                    left: cx,
                    top: cy,
                    right: cx + bw,
                    bottom: cy + btn_h,
                },
                label: sp.label,
                keycap: sp.keycap,
                icon_cx,
                text_x,
                keycap_rect,
            });

            if idx == 2 {
                self.divider_x = cx + bw + div_slot / 2;
                cx += bw + div_slot;
            } else {
                cx += bw + gap;
            }
        }
    }

    /// Botón de la ayuda bajo el punto. Solo se ve mientras no hay selección.
    fn hit_hint(&self, x: i32, y: i32) -> Option<ToolbarBtn> {
        let hint = self.hint.as_ref().filter(|_| !self.sel_valid())?;
        let inside = |r: RECT| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y);
        if inside(hint.btn_full) {
            Some(ToolbarBtn::Full)
        } else if inside(hint.btn_esc) {
            Some(ToolbarBtn::Cancel)
        } else {
            None
        }
    }

    fn hit_toolbar(&self, x: i32, y: i32) -> Option<ToolbarBtn> {
        for b in &self.buttons {
            if x >= b.rect.left && x <= b.rect.right && y >= b.rect.top && y <= b.rect.bottom {
                return Some(b.kind);
            }
        }
        None
    }
}

#[inline]
fn dim_span(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src.as_chunks::<4>().0.iter().zip(dst.as_chunks_mut::<4>().0) {
        d[0] = ((s[0] as u16 * 112) >> 8) as u8;
        d[1] = ((s[1] as u16 * 112) >> 8) as u8;
        d[2] = ((s[2] as u16 * 112) >> 8) as u8;
        d[3] = 255;
    }
}

impl OverlayState {
    /// Rehace el fondo dentro de `area`: la selección tal cual y lo demás oscurecido.
    fn compose_backdrop(&mut self, area: RECT) {
        let r = if self.sel_valid() {
            self.normalized_sel()
        } else {
            RECT::default()
        };
        let stride = self.screen.width as usize * 4;
        let src = self.screen.bgra.pixels();
        let dst = self.bmp_back.pixels_mut();
        let x_in = r.left.clamp(area.left, area.right);
        let x_out = r.right.clamp(x_in, area.right);

        for y in area.top..area.bottom {
            let at = |x: i32| y as usize * stride + x as usize * 4;
            let (from, to) = (at(area.left), at(area.right));
            if y < r.top || y >= r.bottom {
                dim_span(&src[from..to], &mut dst[from..to]);
                continue;
            }
            let (a, b) = (at(x_in), at(x_out));
            dim_span(&src[from..a], &mut dst[from..a]);
            dst[a..b].copy_from_slice(&src[a..b]);
            dim_span(&src[b..to], &mut dst[b..to]);
        }
    }

    /// Dibuja un fotograma y devuelve la zona que cambió.
    fn render_frame(&mut self, mem_dc: HDC) -> RECT {
        let w = self.screen.width as i32;
        let h = self.screen.height as i32;
        let s = self.scale;

        let sel_now = if self.sel_valid() {
            self.normalized_sel()
        } else {
            RECT::default()
        };
        let restored = match self.drawn {
            Some(last) => union(last, sel_now),
            None => self.screen.full_rect(),
        };
        self.compose_backdrop(restored);
        let m = self.mon_rect();
        let slice = unsafe {
            std::slice::from_raw_parts_mut(self.bmp_back.as_mut_ptr(), self.bmp_back.byte_len())
        };
        let mut canvas = Canvas::new(slice, w, h);

        let mut dim_pill_info: Option<(RECT, String, bool)> = None;
        let mut hint_info: Option<HintLayout> = None;

        if self.sel_valid() {
            let r = self.normalized_sel();
            let rw = r.right - r.left;
            let rh = r.bottom - r.top;

            canvas.fill_rect_i32(r.left - 1, r.top - 1, rw + 2, 1, COL_FRAME_DARK);
            canvas.fill_rect_i32(r.left - 1, r.bottom, rw + 2, 1, COL_FRAME_DARK);
            canvas.fill_rect_i32(r.left - 1, r.top, 1, rh, COL_FRAME_DARK);
            canvas.fill_rect_i32(r.right, r.top, 1, rh, COL_FRAME_DARK);

            let bt = self.px(1.5).max(1);
            canvas.fill_rect_i32(r.left, r.top, rw, bt, COL_FRAME_LIGHT);
            canvas.fill_rect_i32(r.left, r.bottom - bt, rw, bt, COL_FRAME_LIGHT);
            canvas.fill_rect_i32(r.left, r.top, bt, rh, COL_FRAME_LIGHT);
            canvas.fill_rect_i32(r.right - bt, r.top, bt, rh, COL_FRAME_LIGHT);

            let leg = self.px(13.0).min(rw / 3).min(rh / 3).max(self.px(5.0));
            let thick = self.px(2.5).max(2);
            let out = self.px(1.0).max(1);
            canvas.draw_corner_bracket(r.left - out, r.top - out, 1, 1, leg, thick);
            canvas.draw_corner_bracket(r.right + out - thick, r.top - out, -1, 1, leg, thick);
            canvas.draw_corner_bracket(r.left - out, r.bottom + out - thick, 1, -1, leg, thick);
            canvas.draw_corner_bracket(
                r.right + out - thick,
                r.bottom + out - thick,
                -1,
                -1,
                leg,
                thick,
            );

            let mid_len = self.px(12.0);
            let mid_t = self.px(2.4).max(2);
            if rw >= self.px(76.0) {
                let mx = (r.left + r.right - mid_len) / 2;
                canvas.fill_rect_i32(
                    mx - 1,
                    r.top - out - 1,
                    mid_len + 2,
                    mid_t + 2,
                    COL_FRAME_DARK,
                );
                canvas.fill_rect_i32(mx, r.top - out, mid_len, mid_t, COL_ICON_WHITE);
                canvas.fill_rect_i32(
                    mx - 1,
                    r.bottom + out - mid_t - 1,
                    mid_len + 2,
                    mid_t + 2,
                    COL_FRAME_DARK,
                );
                canvas.fill_rect_i32(mx, r.bottom + out - mid_t, mid_len, mid_t, COL_ICON_WHITE);
            }
            if rh >= self.px(76.0) {
                let my = (r.top + r.bottom - mid_len) / 2;
                canvas.fill_rect_i32(
                    r.left - out - 1,
                    my - 1,
                    mid_t + 2,
                    mid_len + 2,
                    COL_FRAME_DARK,
                );
                canvas.fill_rect_i32(r.left - out, my, mid_t, mid_len, COL_ICON_WHITE);
                canvas.fill_rect_i32(
                    r.right + out - mid_t - 1,
                    my - 1,
                    mid_t + 2,
                    mid_len + 2,
                    COL_FRAME_DARK,
                );
                canvas.fill_rect_i32(r.right + out - mid_t, my, mid_t, mid_len, COL_ICON_WHITE);
            }

            let dim_str = format!("{} × {}", rw, rh);
            let hdr = self.screen.monitors[self.mon].hdr_info.hdr_enabled;
            let dim_w = measure_text_w(mem_dc, self.font_mono, &dim_str);
            let hdr_w = if hdr {
                measure_text_w(mem_dc, self.font_ui_med, "HDR")
            } else {
                0
            };
            let pad_x = self.px(10.0);
            let dot_slot = if hdr { self.px(16.0) } else { 0 };
            let pill_w = pad_x * 2 + dim_w + dot_slot + hdr_w;
            let pill_h = self.px(25.0);
            let margin = self.px(8.0);
            let v = self.visible_sel();
            let min_x = m.left + margin;
            let px = v.left.clamp(min_x, (m.right - pill_w - margin).max(min_x));
            let py = if v.top >= m.top + pill_h + margin + self.px(2.0) {
                v.top - pill_h - margin
            } else {
                v.top + margin
            };
            let pr = RECT {
                left: px,
                top: py,
                right: px + pill_w,
                bottom: py + pill_h,
            };

            let pr_rad = 8.0 * s;
            canvas.draw_soft_shadow(
                pr.left as f32,
                pr.top as f32,
                pill_w as f32,
                pill_h as f32,
                pr_rad,
                3.0 * s,
                9.0 * s,
                0.42,
            );
            canvas.stroke_round_rect(
                pr.left as f32 - 1.0,
                pr.top as f32 - 1.0,
                pill_w as f32 + 2.0,
                pill_h as f32 + 2.0,
                pr_rad + 1.0,
                1.0,
                COL_OUTER_HALO,
            );
            canvas.fill_round_rect(
                pr.left as f32,
                pr.top as f32,
                pill_w as f32,
                pill_h as f32,
                pr_rad,
                COL_SURFACE,
            );
            canvas.stroke_round_rect(
                pr.left as f32,
                pr.top as f32,
                pill_w as f32,
                pill_h as f32,
                pr_rad,
                1.0,
                COL_SURFACE_BORDER,
            );

            if hdr {
                let dot_cx = (pr.left + pad_x + dim_w + self.px(8.0)) as f32;
                let dot_cy = pr.top as f32 + pill_h as f32 * 0.5;
                canvas.fill_circle(dot_cx, dot_cy, 2.8 * s, COL_HDR_DOT);
            }
            dim_pill_info = Some((pr, dim_str, hdr));

            if !matches!(self.drag_mode, DragMode::None | DragMode::Moving) {
                let (cells, cell) = (15, self.px(8.0));
                let at = self.loupe_pos(cells * cell);
                let center = (self.cursor.x, self.cursor.y);
                canvas.draw_loupe(self.screen.bgra.pixels(), center, at, cells, cell);
            }
        } else {
            if let Some(r) = self.hover_win {
                let t = self.px(2.0).max(2);
                for (t, col) in [(t + 1, COL_FRAME_DARK), (t, COL_WINDOW)] {
                    let (x, y) = (r.left, r.top);
                    let (rw, rh) = (r.right - r.left, r.bottom - r.top);
                    canvas.fill_rect_i32(x, y, rw, t, col);
                    canvas.fill_rect_i32(x, r.bottom - t, rw, t, col);
                    canvas.fill_rect_i32(x, y + t, t, rh - t * 2, col);
                    canvas.fill_rect_i32(r.right - t, y + t, t, rh - t * 2, col);
                }
            }
            let hl = compute_hint_layout(self, mem_dc);
            let hr = hl.bar;
            let hw = (hr.right - hr.left) as f32;
            let hh = (hr.bottom - hr.top) as f32;
            let rad = 11.0 * s;

            canvas.draw_soft_shadow(
                hr.left as f32,
                hr.top as f32,
                hw,
                hh,
                rad,
                5.0 * s,
                14.0 * s,
                0.45,
            );
            canvas.stroke_round_rect(
                hr.left as f32 - 1.0,
                hr.top as f32 - 1.0,
                hw + 2.0,
                hh + 2.0,
                rad + 1.0,
                1.0,
                COL_OUTER_HALO,
            );
            canvas.fill_round_rect(hr.left as f32, hr.top as f32, hw, hh, rad, COL_SURFACE);
            canvas.stroke_round_rect(
                hr.left as f32,
                hr.top as f32,
                hw,
                hh,
                rad,
                1.0,
                COL_SURFACE_BORDER,
            );

            let div_h = self.px(14.0);
            let div_y = hr.top + (hr.bottom - hr.top - div_h) / 2;
            canvas.fill_rect_i32(hl.div1_x, div_y, 1, div_h, COL_DIVIDER);
            canvas.fill_rect_i32(hl.div2_x, div_y, 1, div_h, COL_DIVIDER);

            for (kind, r, bg, bd) in [
                (ToolbarBtn::Full, hl.btn_full, COL_SEC_HOVER_BG, COL_SEC_HOVER_BD),
                (ToolbarBtn::Cancel, hl.btn_esc, COL_CANCEL_HOVER_BG, COL_CANCEL_HOVER_BD),
            ] {
                if self.hover_btn == Some(kind) {
                    let (x, y) = (r.left as f32, r.top as f32);
                    let (bw, bh) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
                    canvas.fill_round_rect(x, y, bw, bh, 7.0 * s, bg);
                    canvas.stroke_round_rect(x, y, bw, bh, 7.0 * s, 1.0, bd);
                }
            }

            for kr in [hl.kbd_f, hl.kbd_esc] {
                let kw = (kr.right - kr.left) as f32;
                let kh = (kr.bottom - kr.top) as f32;
                canvas.fill_round_rect(
                    kr.left as f32,
                    kr.top as f32,
                    kw,
                    kh,
                    4.5 * s,
                    COL_SEC_KBD_BG,
                );
                canvas.stroke_round_rect(
                    kr.left as f32,
                    kr.top as f32,
                    kw,
                    kh,
                    4.5 * s,
                    1.0,
                    COL_SEC_KBD_BD,
                );
            }
            hint_info = Some(hl);
        }

        if !self.buttons.is_empty() {
            let br = self.bar_rect;
            let bw = (br.right - br.left) as f32;
            let bh = (br.bottom - br.top) as f32;
            let bar_rad = 12.0 * s;

            canvas.draw_soft_shadow(
                br.left as f32,
                br.top as f32,
                bw,
                bh,
                bar_rad,
                6.0 * s,
                15.0 * s,
                0.50,
            );
            canvas.stroke_round_rect(
                br.left as f32 - 1.0,
                br.top as f32 - 1.0,
                bw + 2.0,
                bh + 2.0,
                bar_rad + 1.0,
                1.0,
                COL_OUTER_HALO,
            );
            canvas.fill_round_rect(br.left as f32, br.top as f32, bw, bh, bar_rad, COL_SURFACE);
            canvas.stroke_round_rect(
                br.left as f32,
                br.top as f32,
                bw,
                bh,
                bar_rad,
                1.0,
                COL_SURFACE_BORDER,
            );

            let div_h = self.px(18.0);
            let div_y = br.top + (br.bottom - br.top - div_h) / 2;
            canvas.fill_rect_i32(self.divider_x, div_y, 1, div_h, COL_DIVIDER);

            let btn_rad = 8.0 * s;
            let kbd_rad = 4.5 * s;

            for b in &self.buttons {
                let hovered = self.hover_btn == Some(b.kind);
                let rx = b.rect.left as f32;
                let ry = b.rect.top as f32;
                let rw = (b.rect.right - b.rect.left) as f32;
                let rh = (b.rect.bottom - b.rect.top) as f32;

                match (b.kind, hovered) {
                    (ToolbarBtn::Copy, true) => {
                        canvas.fill_round_rect(rx, ry, rw, rh, btn_rad, COL_PRIMARY_HOVER);
                        canvas.stroke_round_rect(rx, ry, rw, rh, btn_rad, 1.0, COL_PRIMARY_RIM_HOVER);
                    }
                    (ToolbarBtn::Copy, false) => {
                        canvas.fill_round_rect(rx, ry, rw, rh, btn_rad, COL_PRIMARY);
                        canvas.stroke_round_rect(rx, ry, rw, rh, btn_rad, 1.0, COL_PRIMARY_RIM);
                    }
                    (ToolbarBtn::Cancel, true) => {
                        canvas.fill_round_rect(rx, ry, rw, rh, btn_rad, COL_CANCEL_HOVER_BG);
                        canvas.stroke_round_rect(rx, ry, rw, rh, btn_rad, 1.0, COL_CANCEL_HOVER_BD);
                    }
                    (_, true) => {
                        canvas.fill_round_rect(rx, ry, rw, rh, btn_rad, COL_SEC_HOVER_BG);
                        canvas.stroke_round_rect(rx, ry, rw, rh, btn_rad, 1.0, COL_SEC_HOVER_BD);
                    }
                    _ => {}
                }

                let icon_cy = ry + rh * 0.5;
                match b.kind {
                    ToolbarBtn::Copy => {
                        canvas.draw_icon_copy(b.icon_cx, icon_cy, s, COL_ICON_WHITE)
                    }
                    ToolbarBtn::Save => canvas.draw_icon_save(b.icon_cx, icon_cy, s, COL_ICON_SEC),
                    ToolbarBtn::Full => {
                        canvas.draw_icon_fullscreen(b.icon_cx, icon_cy, s, COL_ICON_SEC)
                    }
                    ToolbarBtn::Cancel => {
                        let col = if hovered {
                            COL_ICON_ROSE
                        } else {
                            COL_ICON_MUTED
                        };
                        canvas.draw_icon_close(b.icon_cx, icon_cy, s, col);
                    }
                }

                let kr = b.keycap_rect;
                let kw = (kr.right - kr.left) as f32;
                let kh = (kr.bottom - kr.top) as f32;
                let (kbg, kbd) = match (b.kind, hovered) {
                    (ToolbarBtn::Copy, _) => (COL_PRIMARY_KBD_BG, COL_PRIMARY_KBD_BD),
                    (ToolbarBtn::Cancel, true) => {
                        (COL_CANCEL_KBD_HOVER_BG, COL_CANCEL_KBD_HOVER_BD)
                    }
                    _ => (COL_SEC_KBD_BG, COL_SEC_KBD_BD),
                };
                canvas.fill_round_rect(kr.left as f32, kr.top as f32, kw, kh, kbd_rad, kbg);
                canvas.stroke_round_rect(kr.left as f32, kr.top as f32, kw, kh, kbd_rad, 1.0, kbd);
                if b.kind == ToolbarBtn::Copy {
                    let (cx, cy) = (kr.left as f32 + kw * 0.5, kr.top as f32 + kh * 0.5);
                    canvas.draw_icon_return(cx, cy, s, COL_ICON_WHITE);
                }
            }
        }

        self.hint = hint_info;

        // Los textos van siempre dentro de los recuadros ya dibujados.
        let drawn = union(canvas.drawn(), sel_now);

        unsafe {
            SetBkMode(mem_dc, TRANSPARENT);

            if let Some((pr, dim_str, hdr)) = dim_pill_info {
                let pad_x = self.px(10.0);
                let old_f = SelectObject(mem_dc, self.font_mono);
                SetTextColor(mem_dc, colorref(248, 250, 252));
                let mut tr = RECT {
                    left: pr.left + pad_x,
                    top: pr.top,
                    right: pr.right,
                    bottom: pr.bottom,
                };
                draw_str(
                    mem_dc,
                    &dim_str,
                    &mut tr,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );

                if hdr {
                    let dim_w = measure_text_w(mem_dc, self.font_mono, &dim_str);
                    SelectObject(mem_dc, self.font_ui_med);
                    SetTextColor(mem_dc, colorref(186, 200, 218));
                    let mut hr_t = RECT {
                        left: pr.left + pad_x + dim_w + self.px(16.0),
                        top: pr.top,
                        right: pr.right,
                        bottom: pr.bottom,
                    };
                    draw_str(
                        mem_dc,
                        "HDR",
                        &mut hr_t,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                }
                SelectObject(mem_dc, old_f);
            } else if let Some(hl) = hint_info {
                let old_f = SelectObject(mem_dc, self.font_ui_med);
                SetTextColor(mem_dc, colorref(244, 246, 250));
                let mut r1 = hl.txt_drag;
                draw_str(
                    mem_dc,
                    tr("Arrastra, o pulsa una ventana", "Drag, or click a window"),
                    &mut r1,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
                SetTextColor(mem_dc, colorref(203, 213, 225));
                let mut r2 = hl.txt_full;
                draw_str(
                    mem_dc,
                    tr("Pantalla completa", "Full screen"),
                    &mut r2,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
                let mut r3 = hl.txt_esc;
                draw_str(
                    mem_dc,
                    tr("Salir", "Exit"),
                    &mut r3,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );

                SelectObject(mem_dc, self.font_keycap);
                SetTextColor(mem_dc, colorref(226, 232, 240));
                let mut kf = hl.kbd_f;
                draw_str(mem_dc, "F", &mut kf, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                let mut ke = hl.kbd_esc;
                draw_str(
                    mem_dc,
                    "Esc",
                    &mut ke,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                SelectObject(mem_dc, old_f);
            }

            if !self.buttons.is_empty() {
                let old_f = SelectObject(mem_dc, self.font_ui_med);
                for b in &self.buttons {
                    let hovered = self.hover_btn == Some(b.kind);
                    if !b.label.is_empty() {
                        if b.kind == ToolbarBtn::Copy {
                            SelectObject(mem_dc, self.font_ui_bold);
                            SetTextColor(mem_dc, colorref(255, 255, 255));
                        } else {
                            SelectObject(mem_dc, self.font_ui_med);
                            SetTextColor(mem_dc, colorref(236, 239, 244));
                        }
                        let mut tr = RECT {
                            left: b.text_x,
                            top: b.rect.top,
                            right: b.keycap_rect.left,
                            bottom: b.rect.bottom,
                        };
                        draw_str(
                            mem_dc,
                            b.label,
                            &mut tr,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                    if !b.keycap.is_empty() {
                        SelectObject(mem_dc, self.font_keycap);
                        let col = match b.kind {
                            ToolbarBtn::Copy => colorref(255, 255, 255),
                            ToolbarBtn::Cancel => {
                                if hovered {
                                    colorref(254, 205, 211)
                                } else {
                                    colorref(203, 213, 225)
                                }
                            }
                            _ => colorref(203, 213, 225),
                        };
                        SetTextColor(mem_dc, col);
                        let mut kr = b.keycap_rect;
                        draw_str(
                            mem_dc,
                            b.keycap,
                            &mut kr,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                }
                SelectObject(mem_dc, old_f);
            }
            let _ = GdiFlush();
        }
        self.drawn = Some(drawn);
        union(restored, drawn)
    }
}

fn union(a: RECT, b: RECT) -> RECT {
    if a.right <= a.left || a.bottom <= a.top {
        return b;
    }
    if b.right <= b.left || b.bottom <= b.top {
        return a;
    }
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

#[derive(Clone, Copy)]
struct HintLayout {
    bar: RECT,
    txt_drag: RECT,
    div1_x: i32,
    txt_full: RECT,
    kbd_f: RECT,
    div2_x: i32,
    txt_esc: RECT,
    kbd_esc: RECT,
    /// Zonas que se pueden pulsar: texto y tecla juntos.
    btn_full: RECT,
    btn_esc: RECT,
}

fn compute_hint_layout(st: &OverlayState, dc: HDC) -> HintLayout {
    let m = st.mon_rect();
    let w_drag = measure_text_w(dc, st.font_ui_med, tr("Arrastra, o pulsa una ventana", "Drag, or click a window"));
    let w_full = measure_text_w(dc, st.font_ui_med, tr("Pantalla completa", "Full screen"));
    let w_esc = measure_text_w(dc, st.font_ui_med, tr("Salir", "Exit"));
    let w_kf = (measure_text_w(dc, st.font_keycap, "F") + st.px(12.0)).max(st.px(19.0));
    let w_ke = (measure_text_w(dc, st.font_keycap, "Esc") + st.px(12.0)).max(st.px(28.0));

    let pad_x = st.px(14.0);
    let div_gap = st.px(11.0);
    let kbd_gap = st.px(6.0);
    let bar_h = st.px(36.0);
    let kbd_h = st.px(19.0);

    let total_w = pad_x * 2
        + w_drag
        + div_gap * 2
        + 1
        + w_full
        + kbd_gap
        + w_kf
        + div_gap * 2
        + 1
        + w_esc
        + kbd_gap
        + w_ke;

    let bx = m.left + (m.right - m.left - total_w) / 2;
    let by = m.top + st.px(22.0);
    let bar = RECT {
        left: bx,
        top: by,
        right: bx + total_w,
        bottom: by + bar_h,
    };
    let ky = by + (bar_h - kbd_h) / 2;

    let mut cx = bx + pad_x;
    let txt_drag = RECT {
        left: cx,
        top: by,
        right: cx + w_drag,
        bottom: by + bar_h,
    };
    cx += w_drag + div_gap;
    let div1_x = cx;
    cx += 1 + div_gap;
    let txt_full = RECT {
        left: cx,
        top: by,
        right: cx + w_full,
        bottom: by + bar_h,
    };
    cx += w_full + kbd_gap;
    let kbd_f = RECT {
        left: cx,
        top: ky,
        right: cx + w_kf,
        bottom: ky + kbd_h,
    };
    cx += w_kf + div_gap;
    let div2_x = cx;
    cx += 1 + div_gap;
    let txt_esc = RECT {
        left: cx,
        top: by,
        right: cx + w_esc,
        bottom: by + bar_h,
    };
    cx += w_esc + kbd_gap;
    let kbd_esc = RECT {
        left: cx,
        top: ky,
        right: cx + w_ke,
        bottom: ky + kbd_h,
    };

    let edge = st.px(4.0);
    let button = |left: i32, right: i32| RECT {
        left: left + edge,
        top: by + edge,
        right: right - edge,
        bottom: by + bar_h - edge,
    };

    HintLayout {
        bar,
        btn_full: button(div1_x, div2_x),
        btn_esc: button(div2_x, bar.right),
        txt_drag,
        div1_x,
        txt_full,
        kbd_f,
        div2_x,
        txt_esc,
        kbd_esc,
    }
}

impl Drop for OverlayState {
    fn drop(&mut self) {
        self.delete_fonts();
        if let Some(cb) = self.on_close_cb.take() {
            cb();
        }
    }
}

fn create_ui_font(face_name: &str, px_height: i32, weight: i32, monospace: bool) -> HFONT {
    let wide: Vec<u16> = face_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut face = [0u16; 32];
    let n = wide.len().min(32);
    face[..n].copy_from_slice(&wide[..n]);
    let pitch_family = if monospace {
        (FIXED_PITCH.0 | FF_MODERN.0) as u32
    } else {
        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32
    };
    unsafe {
        CreateFontW(
            -px_height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            pitch_family,
            PCWSTR(face.as_ptr()),
        )
    }
}

fn measure_text_w(dc: HDC, font: HFONT, text: &str) -> i32 {
    if text.is_empty() {
        return 0;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut sz = SIZE::default();
    unsafe {
        let old = SelectObject(dc, font);
        let _ = GetTextExtentPoint32W(dc, &wide, &mut sz);
        SelectObject(dc, old);
    }
    sz.cx
}

unsafe fn draw_str(
    dc: HDC,
    text: &str,
    rect: &mut RECT,
    flags: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    DrawTextW(dc, &mut wide, rect, flags);
}

impl OverlayState {
    fn create_fonts(&mut self) {
        let px = |size: f32| (size * self.scale).round() as i32;
        let (medium, semibold) = (FW_MEDIUM.0 as i32, FW_SEMIBOLD.0 as i32);
        self.font_ui_bold = create_ui_font("Segoe UI", px(14.0), semibold, false);
        self.font_ui_med = create_ui_font("Segoe UI", px(14.0), medium, false);
        self.font_mono = create_ui_font("Consolas", px(13.0), semibold, true);
        self.font_keycap = create_ui_font("Consolas", px(11.5), semibold, true);
    }

    fn delete_fonts(&mut self) {
        for f in [
            &mut self.font_ui_bold,
            &mut self.font_ui_med,
            &mut self.font_mono,
            &mut self.font_keycap,
        ] {
            if !f.is_invalid() {
                let _ = unsafe { DeleteObject(*f) };
                *f = HFONT::default();
            }
        }
    }
}

fn build_overlay_state(
    screen: CapturedScreen,
    on_close: Option<Box<dyn FnOnce()>>,
) -> Result<OverlayState, String> {
    if screen.monitors.is_empty() {
        return Err("sin monitores".into());
    }
    let bmp_back = Dib::new(screen.width, screen.height)
        .map_err(|e| format!("create backbuffer DIB: {e}"))?;

    let mut st = OverlayState {
        screen,
        mon: 0,
        scale: 0.0,
        drawn: None,
        bmp_back,
        font_ui_bold: HFONT::default(),
        font_ui_med: HFONT::default(),
        font_mono: HFONT::default(),
        font_keycap: HFONT::default(),
        has_selection: false,
        sel: RECT::default(),
        drag_mode: DragMode::None,
        anchor: POINT::default(),
        orig_sel: RECT::default(),
        prev_sel: None,
        hover_btn: None,
        hint: None,
        clicked_button: false,
        clicked_window: false,
        pressed_btn: None,
        copy_on_release: false,
        press_pos: POINT::default(),
        bar_since: Instant::now(),
        auto_sel: false,
        hover_win: None,
        cursor: POINT::default(),
        bar_rect: RECT::default(),
        divider_x: 0,
        buttons: Vec::new(),
        on_close_cb: on_close,
    };
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let (x, y) = (pt.x - st.screen.origin.x, pt.y - st.screen.origin.y);
    st.set_monitor(st.screen.monitor_at(x, y));
    st.hover_win = st.screen.window_at(x, y);
    Ok(st)
}

pub fn render_ui_preview_png(screen: CapturedScreen, out_path: &Path) -> Result<(), String> {
    let w = screen.width;
    let h = screen.height;
    let mut st = build_overlay_state(screen, None)?;
    let m = st.mon_rect();
    let (mw, mh) = (m.right - m.left, m.bottom - m.top);
    st.has_selection = true;
    st.sel = RECT {
        left: m.left + mw / 5,
        top: m.top + mh / 4,
        right: m.left + mw * 3 / 4,
        bottom: m.top + mh * 2 / 3,
    };
    st.compute_toolbar();

    unsafe {
        let mem_dc = CreateCompatibleDC(HDC::default());
        let old_mem = SelectObject(mem_dc, st.bmp_back.handle());
        st.render_frame(mem_dc);
        SelectObject(mem_dc, old_mem);
        let _ = DeleteDC(mem_dc);
    }

    let file = std::fs::File::create(out_path).map_err(|e| format!("create png: {e}"))?;
    let mut buf = std::io::BufWriter::new(file);
    write_bgra_png(
        st.bmp_back.pixels(),
        w,
        (0, 0, w, h),
        &mut buf,
        png::Compression::Default,
    )
}

static CURRENT: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static CLASS_REGISTERED: RefCell<bool> = const { RefCell::new(false) };
}

fn ensure_overlay_class(hinst: HINSTANCE) {
    CLASS_REGISTERED.with(|flag| {
        if *flag.borrow() {
            return;
        }
        let class_name: Vec<u16> = "HdrSnipOverlayWnd\0".encode_utf16().collect();
        unsafe {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(overlay_wnd_proc),
                hInstance: hinst,
                hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc);
        }
        *flag.borrow_mut() = true;
    });
}

pub fn show_overlay(screen: CapturedScreen, on_close: impl FnOnce() + 'static) {
    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap_or_default().into() };
    ensure_overlay_class(hinst);

    let (x, y) = (screen.origin.x, screen.origin.y);
    let (width, height) = (screen.width as i32, screen.height as i32);
    let Ok(built) = build_overlay_state(screen, None) else {
        on_close();
        return;
    };
    let mut built = built;
    built.on_close_cb = Some(Box::new(on_close));
    let state = Box::new(built);
    let state_ptr = Box::into_raw(state);

    let class_name: Vec<u16> = "HdrSnipOverlayWnd\0".encode_utf16().collect();
    let title: Vec<u16> = "HDR Snip\0".encode_utf16().collect();
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            x,
            y,
            width,
            height,
            HWND::default(),
            None,
            hinst,
            Some(state_ptr as *const core::ffi::c_void),
        );
        if let Ok(hwnd) = hwnd {
            CURRENT.store(hwnd.0 as isize, Ordering::Relaxed);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                width,
                height,
                SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
            if GetForegroundWindow() != hwnd {
                log("captura abierta sin foco; las teclas se reciben por el hook");
            }
        } else {
            let _ = Box::from_raw(state_ptr);
        }
    }
}

fn get_state<'a>(hwnd: HWND) -> Option<&'a mut OverlayState> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut OverlayState;
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &mut *ptr })
    }
}

fn execute_action(hwnd: HWND, st: &mut OverlayState, action: ToolbarBtn) {
    match action {
        ToolbarBtn::Copy => {
            if st.sel_valid() {
                let r = st.normalized_sel();
                if let Err(e) = copy_crop_to_clipboard(&st.screen, r) {
                    // La captura sigue abierta para reintentar o guardar.
                    log(&format!("copiar fallo: {e}"));
                    crate::notify_copy_failed();
                    return;
                }
            }
            log("captura cerrada: copiada");
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        ToolbarBtn::Save => {
            if st.sel_valid() {
                let r = st.normalized_sel();
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                let copied = copy_crop_to_clipboard(&st.screen, r).is_ok();
                // Si no se puede guardar en la carpeta del dia, se pregunta donde.
                let saved = save_crop_to_daily_folder(&st.screen, r).map(Some).or_else(|e| {
                    log(&format!("guardar fallo en la carpeta del dia: {e}"));
                    match prompt_save_png_dialog(HWND::default()) {
                        Some(path) => save_crop_png(&st.screen, r, &path).map(|_| Some(path)),
                        None => Ok(None),
                    }
                });
                match saved {
                    Ok(Some(path)) => crate::notify_saved(path, copied),
                    other => {
                        // Sin guardar no se pierde la captura: vuelve a mostrarse.
                        if let Err(e) = other {
                            log(&format!("guardar fallo: {e}"));
                            crate::notify_save_failed();
                        }
                        unsafe {
                            let _ = ShowWindow(hwnd, SW_SHOW);
                            let _ = SetForegroundWindow(hwnd);
                        }
                        return;
                    }
                }
            }
            log("captura cerrada: guardada");
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        ToolbarBtn::Full => {
            st.select_full(st.cursor_monitor());
            redraw(hwnd);
        }
        ToolbarBtn::Cancel => unsafe {
            log("captura cerrada: boton de cancelar");
            let _ = DestroyWindow(hwnd);
        },
    }
}

/// Teclas de la captura cuando otra ventana retiene el foco y el cursor está sobre la captura.
pub fn offer_key(pressed: Hotkey) -> bool {
    let raw = CURRENT.load(Ordering::Relaxed);
    let known = [
        VK_ESCAPE, VK_RETURN, VK_C, VK_S, VK_F, VK_LEFT, VK_UP, VK_RIGHT, VK_DOWN,
    ];
    if raw == 0
        || pressed.mods & (settings::MOD_ALT | settings::MOD_WIN) != 0
        || !known.iter().any(|k| k.0 == pressed.vk)
    {
        return false;
    }
    let hwnd = HWND(raw as *mut _);
    unsafe {
        let mut rc = RECT::default();
        let mut pt = POINT::default();
        if GetForegroundWindow() == hwnd
            || !IsWindowVisible(hwnd).as_bool()
            || GetWindowRect(hwnd, &mut rc).is_err()
            || GetCursorPos(&mut pt).is_err()
            || !(rc.left..rc.right).contains(&pt.x)
            || !(rc.top..rc.bottom).contains(&pt.y)
        {
            return false;
        }
        let _ = PostMessageW(hwnd, WM_KEYDOWN, WPARAM(pressed.vk as usize), LPARAM(0));
    }
    true
}

fn on_left_down(hwnd: HWND, st: &mut OverlayState, x: i32, y: i32) {
    st.clicked_button = false;
    st.clicked_window = false;
    st.cursor = POINT { x, y };
    st.pressed_btn = None;
    st.copy_on_release = false;
    st.press_pos = POINT { x, y };
    if let Some(btn) = st.hit_toolbar(x, y) {
        if st.bar_since.elapsed() >= BAR_GUARD {
            st.pressed_btn = Some(btn);
        }
        return;
    }
    let bar = st.bar_rect;
    if !st.buttons.is_empty()
        && (bar.left..=bar.right).contains(&x)
        && (bar.top..=bar.bottom).contains(&y)
    {
        return; // hueco entre botones
    }
    st.set_monitor(st.screen.monitor_at(x, y));
    st.prev_sel = st.sel_valid().then(|| st.normalized_sel());
    let mut hit = st.hit_handle(x, y);
    if hit == DragMode::Moving && st.auto_sel {
        hit = DragMode::None;
    }
    if hit != DragMode::None {
        st.auto_sel = false;
        st.drag_mode = hit;
        st.anchor = POINT { x, y };
        st.orig_sel = st.normalized_sel();
        st.sel = st.orig_sel;
    } else {
        st.has_selection = true;
        st.drag_mode = DragMode::Creating;
        st.anchor = POINT { x, y };
        st.sel = RECT {
            left: x,
            top: y,
            right: x,
            bottom: y,
        };
    }
    st.buttons.clear();
    unsafe {
        SetCapture(hwnd);
        redraw(hwnd);
    }
}

/// Termina el arrastre. Un clic suelto no borra la selección que ya había.
fn finish_drag(hwnd: HWND, st: &mut OverlayState) {
    if st.drag_mode == DragMode::None {
        return;
    }
    st.drag_mode = DragMode::None;
    if st.sel_valid() {
        st.auto_sel = false;
        st.bar_since = Instant::now();
    } else if let Some(prev) = st.prev_sel {
        st.sel = prev;
    }
    st.prev_sel = None;
    st.sel = st.normalized_sel();
    if st.sel_valid() {
        st.compute_toolbar();
    } else {
        st.has_selection = false;
        st.buttons.clear();
    }
    redraw(hwnd);
}

fn arrow_step(vk: u16) -> Option<(i32, i32)> {
    match VIRTUAL_KEY(vk) {
        VK_LEFT => Some((-1, 0)),
        VK_RIGHT => Some((1, 0)),
        VK_UP => Some((0, -1)),
        VK_DOWN => Some((0, 1)),
        _ => None,
    }
}

/// Pide un repintado. Basta con un píxel: `paint_overlay` averigua qué zona cambió de verdad.
fn redraw(hwnd: HWND) {
    let corner = RECT {
        left: 0,
        top: 0,
        right: 1,
        bottom: 1,
    };
    let _ = unsafe { InvalidateRect(hwnd, Some(&corner), false) };
}

fn paint_overlay(hwnd: HWND, st: &mut OverlayState) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        BeginPaint(hwnd, &mut ps);
        let _ = EndPaint(hwnd, &ps);

        // `BeginPaint` recorta a la zona invalidada; aquí hay que copiar también lo que cambió.
        let hdc = GetDC(hwnd);
        let mem_dc = CreateCompatibleDC(hdc);
        let old_mem = SelectObject(mem_dc, st.bmp_back.handle());
        let area = union(ps.rcPaint, st.render_frame(mem_dc));
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let _ = BitBlt(hdc, area.left, area.top, w, h, mem_dc, area.left, area.top, SRCCOPY);
        SelectObject(mem_dc, old_mem);
        let _ = DeleteDC(mem_dc);
        ReleaseDC(hwnd, hdc);
    }
}

fn mouse_xy(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            LRESULT(0)
        }
        // La ventana cubre monitores de escalas distintas: Windows no debe cambiar su tamaño.
        WM_ERASEBKGND | WM_DPICHANGED => LRESULT(1),
        WM_PAINT => {
            if let Some(st) = get_state(hwnd) {
                paint_overlay(hwnd, st);
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if let Some(st) = get_state(hwnd) {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let x = pt.x - st.screen.origin.x;
                let y = pt.y - st.screen.origin.y;
                let cur_id = if st.hit_toolbar(x, y).or(st.hit_hint(x, y)).is_some() {
                    IDC_HAND
                } else {
                    match st.hit_handle(x, y) {
                        DragMode::ResizeNW | DragMode::ResizeSE => IDC_SIZENWSE,
                        DragMode::ResizeNE | DragMode::ResizeSW => IDC_SIZENESW,
                        DragMode::ResizeN | DragMode::ResizeS => IDC_SIZENS,
                        DragMode::ResizeE | DragMode::ResizeW => IDC_SIZEWE,
                        DragMode::Moving if st.auto_sel => IDC_CROSS,
                        DragMode::Moving => IDC_SIZEALL,
                        _ => {
                            if st.has_selection {
                                IDC_ARROW
                            } else {
                                IDC_CROSS
                            }
                        }
                    }
                };
                if let Ok(cur) = LoadCursorW(None, cur_id) {
                    SetCursor(cur);
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            if let Some(st) = get_state(hwnd) {
                let (x, y) = mouse_xy(lparam);
                on_left_down(hwnd, st, x, y);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(st) = get_state(hwnd) {
                let (x, y) = mouse_xy(lparam);
                let sw = st.screen.width as i32;
                let sh = st.screen.height as i32;
                let cx = x.clamp(0, sw);
                let cy = y.clamp(0, sh);
                st.cursor = POINT { x: cx, y: cy };
                if st.drag_mode != DragMode::None || !st.has_selection {
                    let mon = st.screen.monitor_at(x, y);
                    if mon != st.mon {
                        st.set_monitor(mon);
                        redraw(hwnd);
                    }
                }
                match st.drag_mode {
                    DragMode::None => {
                        let hov = st.hit_toolbar(x, y).or(st.hit_hint(x, y));
                        let win = st.clickable_window(x, y);
                        if hov != st.hover_btn || win != st.hover_win {
                            st.hover_btn = hov;
                            st.hover_win = win;
                            redraw(hwnd);
                        }
                    }
                    DragMode::Creating => {
                        st.sel.right = cx;
                        st.sel.bottom = cy;
                        redraw(hwnd);
                    }
                    DragMode::Moving => {
                        let dx = cx - st.anchor.x;
                        let dy = cy - st.anchor.y;
                        let rw = st.orig_sel.right - st.orig_sel.left;
                        let rh = st.orig_sel.bottom - st.orig_sel.top;
                        let nl = (st.orig_sel.left + dx).clamp(0, (sw - rw).max(0));
                        let nt = (st.orig_sel.top + dy).clamp(0, (sh - rh).max(0));
                        st.sel = RECT {
                            left: nl,
                            top: nt,
                            right: nl + rw,
                            bottom: nt + rh,
                        };
                        redraw(hwnd);
                    }
                    DragMode::ResizeNW => {
                        st.sel.left = cx;
                        st.sel.top = cy;
                        redraw(hwnd);
                    }
                    DragMode::ResizeN => {
                        st.sel.top = cy;
                        redraw(hwnd);
                    }
                    DragMode::ResizeNE => {
                        st.sel.right = cx;
                        st.sel.top = cy;
                        redraw(hwnd);
                    }
                    DragMode::ResizeE => {
                        st.sel.right = cx;
                        redraw(hwnd);
                    }
                    DragMode::ResizeSE => {
                        st.sel.right = cx;
                        st.sel.bottom = cy;
                        redraw(hwnd);
                    }
                    DragMode::ResizeS => {
                        st.sel.bottom = cy;
                        redraw(hwnd);
                    }
                    DragMode::ResizeSW => {
                        st.sel.left = cx;
                        st.sel.bottom = cy;
                        redraw(hwnd);
                    }
                    DragMode::ResizeW => {
                        st.sel.left = cx;
                        redraw(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = get_state(hwnd) {
                // La ayuda actúa al soltar: así se puede empezar un recorte encima de ella.
                let (x, y) = mouse_xy(lparam);
                let btn = st.hit_hint(x, y).filter(|_| {
                    st.drag_mode == DragMode::Creating
                        && st.hit_hint(st.anchor.x, st.anchor.y) == st.hit_hint(x, y)
                });
                let window = (st.drag_mode == DragMode::Creating && st.prev_sel.is_none())
                    .then(|| st.clickable_window(st.anchor.x, st.anchor.y))
                    .flatten();
                let still = (x - st.press_pos.x).abs() < 4 && (y - st.press_pos.y).abs() < 4;
                let copy = std::mem::take(&mut st.copy_on_release) && still;
                if copy {
                    // El temblor del doble clic no debe desplazar la selección.
                    st.sel = st.prev_sel.unwrap_or(st.sel);
                }
                let pressed = st.pressed_btn.take().filter(|&b| st.hit_toolbar(x, y) == Some(b));
                finish_drag(hwnd, st);
                if copy {
                    execute_action(hwnd, st, ToolbarBtn::Copy);
                } else if let Some(btn) = pressed {
                    st.clicked_button = true;
                    execute_action(hwnd, st, btn);
                } else if let Some(r) = window {
                    st.select_rect(r);
                    st.clicked_window = true;
                    redraw(hwnd);
                } else if let Some(btn) = btn {
                    st.clicked_button = true;
                    st.hover_btn = None;
                    execute_action(hwnd, st, btn);
                }
            }
            let _ = ReleaseCapture();
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            if let Some(st) = get_state(hwnd) {
                let (x, y) = mouse_xy(lparam);
                let r = st.normalized_sel();
                let inside = st.sel_valid()
                    && (r.left..=r.right).contains(&x)
                    && (r.top..=r.bottom).contains(&y);
                let was_button = std::mem::take(&mut st.clicked_button);
                let same_window = std::mem::take(&mut st.clicked_window);
                let on_bar = st.hit_toolbar(x, y).is_some();
                let copy = inside && !was_button && (same_window || !on_bar);
                if on_bar && (same_window || was_button) {
                    // Los botones aparecieron bajo el cursor: el clic no era para ellos.
                    st.press_pos = POINT { x, y };
                } else {
                    on_left_down(hwnd, st, x, y);
                }
                // Copia al soltar: si en vez de eso se arrastra, es un recorte.
                st.copy_on_release = copy;
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            // Otra ventana interrumpio el arrastre: se conserva lo seleccionado hasta ahora.
            if let Some(st) = get_state(hwnd) {
                st.pressed_btn = None;
                st.copy_on_release = false;
                finish_drag(hwnd, st);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            log("captura cerrada: clic derecho");
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if let Some(st) = get_state(hwnd) {
                let vk = wparam.0 as u16;
                if vk == VK_ESCAPE.0 {
                    log("captura cerrada: tecla Esc");
                    let _ = DestroyWindow(hwnd);
                } else if vk == VK_RETURN.0 || vk == VK_C.0 || vk == VK_S.0 {
                    if !st.sel_valid() && st.drag_mode == DragMode::None {
                        // Sin selección vale la pantalla donde está el cursor.
                        st.select_full(st.cursor_monitor());
                        redraw(hwnd);
                    }
                    if st.sel_valid() {
                        let save = vk == VK_S.0;
                        let action = if save { ToolbarBtn::Save } else { ToolbarBtn::Copy };
                        execute_action(hwnd, st, action);
                    }
                } else if let Some((dx, dy)) = arrow_step(vk) {
                    // Estado real de las teclas: el aviso puede venir del hook, sin el foco.
                    let down = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
                    let step = if down(VK_SHIFT) { 10 } else { 1 };
                    st.nudge(dx * step, dy * step, down(VK_CONTROL));
                    redraw(hwnd);
                } else if vk == VK_F.0 {
                    execute_action(hwnd, st, ToolbarBtn::Full);
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            CURRENT.store(0, Ordering::Relaxed);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let _ = Box::from_raw(ptr);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::tests::{fake_desktop, rect};
    use std::cell::Cell;
    use std::rc::Rc;
    use windows::core::w;
    use windows::Win32::Graphics::Gdi::UpdateWindow;
    use windows::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SendMessageW};

    fn fake_screen(w: u32, h: u32, hdr: bool) -> CapturedScreen {
        fake_desktop(&[(rect(0, 0, w as i32, h as i32), 1.0)], hdr)
    }

    /// Las pruebas buscan la ventana por su clase: solo puede haber una abierta.
    static ONE_WINDOW: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct Ui {
        hwnd: HWND,
        closed: Rc<Cell<bool>>,
    }

    impl Ui {
        fn open(screen: CapturedScreen) -> Ui {
            let closed = Rc::new(Cell::new(false));
            let c = closed.clone();
            show_overlay(screen, move || c.set(true));
            let hwnd = unsafe { FindWindowW(w!("HdrSnipOverlayWnd"), PCWSTR::null()) }.unwrap();
            Ui { hwnd, closed }
        }
        fn send(&self, msg: u32, x: i32, y: i32) {
            let lp = LPARAM(((y as u16 as isize) << 16) | x as u16 as isize);
            unsafe { SendMessageW(self.hwnd, msg, WPARAM(0), lp) };
        }
        fn drag(&self, a: (i32, i32), b: (i32, i32)) {
            // Pulsar Guardar o Copiar tocaría los archivos y el portapapeles de verdad.
            let hit = get_state(self.hwnd).and_then(|s| s.hit_toolbar(a.0, a.1));
            assert_eq!(hit, None, "el arrastre empieza en un botón");
            self.send(WM_LBUTTONDOWN, a.0, a.1);
            self.send(WM_MOUSEMOVE, b.0, b.1);
            self.send(WM_LBUTTONUP, b.0, b.1);
        }
        fn click(&self, x: i32, y: i32) {
            self.send(WM_LBUTTONDOWN, x, y);
            self.send(WM_LBUTTONUP, x, y);
        }
        fn key(&self, vk: u16) {
            unsafe { SendMessageW(self.hwnd, WM_KEYDOWN, WPARAM(vk as usize), LPARAM(0)) };
        }
        fn selected(&self) -> bool {
            !self.closed.get()
                && get_state(self.hwnd).is_some_and(|s| s.sel_valid() && s.buttons.len() == 4)
        }
    }

    #[test]
    fn selection_survives_everyday_mistakes() {
        let _one = ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        let mut bad = Vec::new();
        let ui = Ui::open(fake_screen(1200, 800, false));
        ui.drag((200, 200), (700, 500));
        assert!(ui.selected(), "seleccion normal");

        ui.click(50, 50);
        if !ui.selected() {
            bad.push("clic fuera de la seleccion");
        }
        ui.drag((200, 200), (700, 500));
        let (x, y) = {
            let st = get_state(ui.hwnd).unwrap();
            (st.buttons[0].rect.right + 2, st.buttons[0].rect.top + 5)
        };
        ui.click(x, y);
        if !ui.selected() {
            bad.push("clic en el hueco entre botones");
        }

        ui.drag((200, 200), (700, 500));
        with_busy_clipboard(|| ui.key(VK_RETURN.0));
        if ui.closed.get() {
            bad.push("copiar con el portapapeles ocupado pierde la captura");
        }
        if !ui.closed.get() {
            ui.key(VK_ESCAPE.0);
            assert!(ui.closed.get(), "Esc cierra");
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// Ejecuta `f` con el portapapeles ocupado: copiar falla y no se toca el de verdad.
    fn with_busy_clipboard(f: impl FnOnce()) {
        let (tx, rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let t = std::thread::spawn(move || unsafe {
            let owner = CreateWindowExW(
                Default::default(), w!("STATIC"), w!("x"), WS_POPUP, 0, 0, 1, 1,
                HWND::default(), None, None, None,
            )
            .unwrap();
            OpenClipboard(owner).unwrap();
            tx.send(()).unwrap();
            let _ = done_rx.recv_timeout(std::time::Duration::from_secs(5));
            let _ = CloseClipboard();
            let _ = DestroyWindow(owner);
        });
        rx.recv().unwrap();
        f();
        done_tx.send(()).unwrap();
        t.join().unwrap();
    }

    #[test]
    fn enter_without_selection_takes_the_screen() {
        let _one = ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        let ui = Ui::open(fake_screen(1200, 800, false));
        with_busy_clipboard(|| ui.key(VK_RETURN.0));
        assert!(ui.selected());
        assert_eq!(get_state(ui.hwnd).unwrap().normalized_sel(), rect(0, 0, 1200, 800));
        ui.key(VK_ESCAPE.0);
    }

    #[test]
    fn click_selects_the_window_in_front() {
        let _one = ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        let mut screen = fake_screen(1200, 800, false);
        let (front, back) = (rect(300, 200, 700, 500), rect(100, 100, 1000, 700));
        screen.windows = vec![front, back];
        let ui = Ui::open(screen);
        let st = || get_state(ui.hwnd).unwrap();

        ui.send(WM_MOUSEMOVE, 400, 300);
        assert_eq!(st().hover_win, Some(front));
        ui.send(WM_MOUSEMOVE, 1100, 750);
        assert_eq!(st().hover_win, None);
        ui.click(1100, 750);
        assert!(!st().sel_valid(), "fuera de las ventanas no selecciona");

        ui.click(200, 600);
        assert!(ui.selected());
        assert_eq!(st().normalized_sel(), back);
        // El segundo clic del doble clic intenta copiar, no crea otra selección.
        with_busy_clipboard(|| {
            ui.send(WM_LBUTTONDBLCLK, 200, 600);
            ui.send(WM_LBUTTONUP, 201, 600);
        });
        assert_eq!((st().normalized_sel(), st().drag_mode), (back, DragMode::None));

        // Con una selección hecha, un clic fuera la conserva; arrastrar sobre ventanas recorta.
        ui.click(1100, 50);
        assert_eq!(st().normalized_sel(), back);
        ui.drag((1100, 50), (1150, 90));
        assert_eq!(st().normalized_sel(), rect(1100, 50, 1150, 90));
        ui.key(VK_ESCAPE.0);
    }

    #[test]
    fn quick_clicks_never_close_the_capture() {
        let _one = ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        let mut screen = fake_screen(1200, 800, false);
        let full = rect(0, 0, 1200, 760);
        screen.windows = vec![full];
        let ui = Ui::open(screen);
        let st = || get_state(ui.hwnd).unwrap();
        let cancel = || {
            let r = st().buttons[3].rect;
            ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
        };

        // Clic y, enseguida, arrastre: Windows lo envía como doble clic, pero es un recorte.
        ui.click(300, 300);
        assert_eq!(st().normalized_sel(), full);
        ui.send(WM_LBUTTONDBLCLK, 300, 300);
        assert!(!ui.closed.get());
        ui.send(WM_MOUSEMOVE, 600, 500);
        ui.send(WM_LBUTTONUP, 600, 500);
        assert!(ui.selected());
        assert_eq!(st().normalized_sel(), rect(300, 300, 600, 500));

        // Un clic que cae en la X recién aparecida no cancela.
        let (x, y) = cancel();
        ui.click(x, y);
        assert!(ui.selected());

        // Pasado un momento actúa, pero al soltar encima.
        std::thread::sleep(BAR_GUARD + Duration::from_millis(20));
        ui.send(WM_LBUTTONDOWN, x, y);
        ui.send(WM_LBUTTONUP, 50, 50);
        assert!(ui.selected(), "soltar fuera se arrepiente");
        ui.click(x, y);
        assert!(ui.closed.get());
    }

    #[test]
    fn arrows_adjust_the_selection() {
        let mut st = build_overlay_state(two_monitors(), None).unwrap();
        st.set_monitor(0);
        st.nudge(1, 1, false);
        assert!(!st.sel_valid(), "sin selección no hacen nada");
        st.select_rect(rect(100, 100, 300, 200));
        st.nudge(1, 0, false);
        st.nudge(0, -10, false);
        assert_eq!(st.sel, rect(101, 90, 301, 190));
        st.nudge(10, 1, true);
        assert_eq!(st.sel, rect(101, 90, 311, 191));
        st.nudge(-9999, -9999, true);
        assert_eq!(st.sel, rect(101, 90, 105, 94), "tamaño mínimo");
        st.nudge(-9999, -9999, false);
        assert_eq!(st.sel, rect(0, 0, 4, 4), "no sale de la imagen");
        st.nudge(9999, 0, false);
        assert_eq!((st.sel, st.mon), (rect(2096, 0, 2100, 4), 1), "los botones la siguen");
        assert_eq!(arrow_step(VK_UP.0), Some((0, -1)));
    }

    #[test]
    fn loupe_stays_on_its_monitor() {
        let mut st = build_overlay_state(two_monitors(), None).unwrap();
        for (mon, x, y) in [(0, 0, 0), (0, 1199, 799), (1, 1200, 0), (1, 2099, 599), (0, 600, 400)] {
            st.set_monitor(mon);
            st.cursor = POINT { x, y };
            let side = 15 * st.px(8.0);
            let (l, t) = st.loupe_pos(side);
            let m = st.mon_rect();
            assert!(l >= m.left && t >= m.top && l + side <= m.right && t + side <= m.bottom);
        }
    }

    /// Dos monitores: 1200x800 al 100 % y, a su derecha, 900x600 al 150 %.
    fn two_monitors() -> CapturedScreen {
        let mut s = fake_desktop(
            &[(rect(0, 0, 1200, 800), 1.0), (rect(1200, 0, 2100, 600), 1.5)],
            false,
        );
        for (i, b) in s.bgra.pixels_mut().iter_mut().enumerate() {
            *b = (i / 7 % 251) as u8;
        }
        s
    }

    #[test]
    fn selection_and_buttons_work_across_monitors() {
        let _one = ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        let ui = Ui::open(two_monitors());
        let st = || get_state(ui.hwnd).unwrap();
        let inside = |r: RECT, m: RECT| {
            r.left >= m.left && r.right <= m.right && r.top >= m.top && r.bottom <= m.bottom
        };

        ui.drag((1000, 100), (1500, 400));
        assert_eq!(st().normalized_sel(), rect(1000, 100, 1500, 400), "cruza de uno a otro");
        assert_eq!((st().mon, st().scale), (1, 1.5));
        assert!(ui.selected() && inside(st().bar_rect, st().mon_rect()));

        // Al revés, los botones quedan en el primero.
        ui.drag((1700, 500), (900, 450));
        assert_eq!((st().mon, st().scale), (0, 1.0));
        assert!(ui.selected() && inside(st().bar_rect, st().mon_rect()));

        // Pantalla completa: primero un monitor y luego todos.
        st().select_full(1);
        assert_eq!(st().normalized_sel(), rect(1200, 0, 2100, 600));
        st().select_full(1);
        assert_eq!(st().normalized_sel(), rect(0, 0, 2100, 800));
        assert!(inside(st().bar_rect, st().mon_rect()));
        st().select_full(0);
        assert_eq!(st().normalized_sel(), rect(0, 0, 1200, 800));
        ui.key(VK_ESCAPE.0);
        assert!(ui.closed.get());
    }

    #[test]
    #[ignore = "abre una ventana en la pantalla un instante: cargo test -- --ignored"]
    fn window_shows_what_was_drawn() {
        let _one = ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        // Fuera de la pantalla Windows no guarda el contenido: tiene que verse.
        let mut screen = fake_desktop(
            &[(rect(0, 0, 700, 500), 1.0), (rect(700, 0, 1200, 400), 1.5)],
            false,
        );
        for (i, b) in screen.bgra.pixels_mut().iter_mut().enumerate() {
            *b = (i / 7 % 251) as u8;
        }
        screen.origin = POINT { x: 0, y: 0 };
        let ui = Ui::open(screen);
        let paint = || unsafe {
            let _ = UpdateWindow(ui.hwnd);
        };
        paint();
        for (a, b) in [((500, 100), (900, 300)), ((100, 450), (400, 200)), ((50, 50), (90, 80))] {
            ui.drag(a, b);
            paint();
            let st = get_state(ui.hwnd).unwrap();
            let shown = Dib::new(1200, 500).unwrap();
            unsafe {
                let from = GetDC(ui.hwnd);
                let dc = CreateCompatibleDC(from);
                let old = SelectObject(dc, shown.handle());
                BitBlt(dc, 0, 0, 1200, 500, from, 0, 0, SRCCOPY).unwrap();
                let _ = GdiFlush();
                SelectObject(dc, old);
                let _ = DeleteDC(dc);
                ReleaseDC(ui.hwnd, from);
            }
            let differ = shown
                .pixels()
                .chunks_exact(4)
                .zip(st.bmp_back.pixels().chunks_exact(4))
                .filter(|(a, b)| a[..3] != b[..3])
                .count();
            assert_eq!(differ, 0, "{a:?} a {b:?}");
        }
        ui.key(VK_ESCAPE.0);
    }

    #[test]
    fn help_bar_can_be_clicked() {
        let _one = ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        let draw = |ui: &Ui| {
            let st = get_state(ui.hwnd).unwrap();
            unsafe {
                let dc = CreateCompatibleDC(HDC::default());
                let old = SelectObject(dc, st.bmp_back.handle());
                st.render_frame(dc);
                SelectObject(dc, old);
                let _ = DeleteDC(dc);
            }
            st.hint.expect("la ayuda se ve")
        };
        let middle = |r: RECT| ((r.left + r.right) / 2, (r.top + r.bottom) / 2);

        let ui = Ui::open(fake_screen(1200, 800, false));
        let hint = draw(&ui);
        let (x, y) = middle(hint.btn_full);

        // Pasar por encima lo resalta y un clic en el texto de arrastrar no hace nada.
        ui.send(WM_MOUSEMOVE, x, y);
        assert_eq!(get_state(ui.hwnd).unwrap().hover_btn, Some(ToolbarBtn::Full));
        let (tx, ty) = middle(hint.txt_drag);
        ui.click(tx, ty);
        assert!(!ui.selected() && !ui.closed.get());

        // Un arrastre que empieza encima recorta en vez de pulsar.
        ui.drag((x, y), (x + 200, y + 200));
        assert_eq!(get_state(ui.hwnd).unwrap().normalized_sel(), rect(x, y, x + 200, y + 200));
        ui.key(VK_ESCAPE.0);

        // Doble clic en "Pantalla completa": selecciona, pero no copia ni cierra.
        let ui = Ui::open(fake_screen(1200, 800, false));
        draw(&ui);
        ui.click(x, y);
        assert_eq!(get_state(ui.hwnd).unwrap().normalized_sel(), rect(0, 0, 1200, 800));
        ui.send(WM_LBUTTONDBLCLK, x, y);
        ui.send(WM_LBUTTONUP, x, y);
        assert!(ui.selected());
        ui.key(VK_ESCAPE.0);

        // Pulsar en un botón y soltar en el otro no hace nada; "Salir" cierra.
        let ui = Ui::open(fake_screen(1200, 800, false));
        draw(&ui);
        let (ex, ey) = middle(hint.btn_esc);
        ui.drag((x, y), (ex, y + 1));
        assert!(!ui.selected() && !ui.closed.get());
        ui.click(ex, ey);
        assert!(ui.closed.get());
    }

    #[test]
    fn button_text_has_enough_contrast() {
        let linear = |c: u8| {
            let c = c as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        for c in [COL_PRIMARY, COL_PRIMARY_HOVER] {
            let light = 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b);
            let contrast = 1.05 / (light + 0.05);
            println!("{c:?}: {contrast:.2}");
            assert!(contrast >= 4.5);
        }
    }

    #[test]
    fn partial_repaint_matches_a_full_one() {
        let mut st = build_overlay_state(two_monitors(), None).unwrap();
        let dc = unsafe { CreateCompatibleDC(HDC::default()) };
        let old = unsafe { SelectObject(dc, st.bmp_back.handle()) };
        let steps = [
            (0, None),
            (1, None),
            (0, Some(rect(100, 100, 300, 250))),
            (1, Some(rect(100, 100, 1500, 500))),
            (0, Some(rect(900, 700, 1200, 800))),
            (1, Some(rect(0, 0, 2100, 800))),
            (1, Some(rect(1300, 20, 1340, 60))),
            (0, None),
            (1, Some(rect(1300, 100, 1900, 400))),
            (0, Some(rect(300, 300, 700, 500))),
            (0, None),
        ];
        for (i, (mon, sel)) in steps.into_iter().enumerate() {
            st.set_monitor(mon);
            st.has_selection = sel.is_some();
            st.sel = sel.unwrap_or_default();
            st.compute_toolbar();
            // Los últimos pasos llevan lupa o una ventana resaltada.
            st.hover_win = (i % 3 == 1).then(|| rect(40, 60, 1900, 560));
            st.drag_mode = if i >= 8 { DragMode::ResizeSE } else { DragMode::None };
            st.cursor = POINT {
                x: st.sel.right,
                y: st.sel.bottom,
            };
            st.render_frame(dc);
            let partial = st.bmp_back.pixels().to_vec();
            st.drawn = None;
            st.render_frame(dc);
            // El canal alfa no se usa y GDI lo pone a cero en los textos.
            let same = partial
                .chunks_exact(4)
                .zip(st.bmp_back.pixels().chunks_exact(4))
                .all(|(a, b)| a[..3] == b[..3]);
            assert!(same, "paso {i}");
        }
        unsafe {
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
        }
    }

    #[test]
    fn any_selection_can_be_drawn() {
        let mut seed = 12345u32;
        let mut rnd = |n: i32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as i32 % n
        };
        for (w, h, scale, hdr) in [
            (640, 480, 1.0, false),
            (480, 640, 1.5, true),
            (320, 200, 3.0, true),
        ] {
            let mut st = build_overlay_state(fake_screen(w, h, hdr), None).unwrap();
            st.scale = scale;
            let dc = unsafe { CreateCompatibleDC(HDC::default()) };
            let old = unsafe { SelectObject(dc, st.bmp_back.handle()) };
            let (w, h) = (w as i32, h as i32);
            for i in 0..150 {
                st.has_selection = true;
                st.drag_mode = DragMode::None;
                st.sel = RECT {
                    left: rnd(w + 60) - 30,
                    top: rnd(h + 60) - 30,
                    right: rnd(w + 60) - 30,
                    bottom: if i % 10 == 0 { h } else { rnd(h + 60) - 30 },
                };
                st.compute_toolbar();
                if i % 3 == 0 {
                    st.drag_mode = DragMode::Creating;
                    st.cursor = POINT {
                        x: st.sel.right.clamp(0, w),
                        y: st.sel.bottom.clamp(0, h),
                    };
                }
                st.render_frame(dc);
            }
            unsafe {
                SelectObject(dc, old);
                let _ = DeleteDC(dc);
            }
        }
    }
}