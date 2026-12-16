pub mod preview;
mod toolbar;

use phoenix_print::{Frame, Rect, Shape, Surface};
use std::{
    ptr::{null, null_mut},
    slice,
    sync::atomic::{AtomicIsize, Ordering},
};
use toolbar::Toolbar;
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CANCEL: u32 = WM_APP + 10;
const CHECK_FOCUS: u32 = WM_APP + 11;
static ACTIVE_OVERLAY: AtomicIsize = AtomicIsize::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Print,
    Text,
}

pub fn foreground_changed(hwnd: HWND) {
    // The non-activating overlay must release its temporary Escape binding
    // if the user switches applications before clicking.
    let overlay = ACTIVE_OVERLAY.load(Ordering::Relaxed) as HWND;
    if !overlay.is_null() && hwnd != overlay {
        unsafe {
            PostMessageW(overlay, CHECK_FOCUS, 0, 0);
        }
    }
}
const ERROR: &str = "Não foi possível congelar a tela. Confira os monitores e tente novamente.";

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_DISPLAYCHANGE | WM_CANCELMODE | WM_KILLFOCUS | WM_CLOSE | WM_CAPTURECHANGED => {
                PostMessageW(hwnd, CANCEL, 0, 0);
                0
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as _,
            WM_SETCURSOR => 1, // The selection loop sets the cursor for each hit target.
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

fn desktop() -> Rect {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        Rect::new(
            x,
            y,
            x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

// A single device bitmap freezes the virtual desktop. Only the final crop
// needs a CPU-readable copy. No graphics objects survive a selection.
struct Bitmap {
    dc: HDC,
    bmp: HBITMAP,
}
impl Bitmap {
    fn new(dc: HDC, bmp: HBITMAP) -> Result<Self, &'static str> {
        unsafe {
            let image = Self {
                dc: CreateCompatibleDC(dc),
                bmp,
            };
            if bmp.is_null() || image.dc.is_null() || SelectObject(image.dc, bmp).is_null() {
                return Err(ERROR);
            }
            Ok(image)
        }
    }
    fn freeze(bounds: Rect) -> Result<Self, &'static str> {
        unsafe {
            let dc = GetDC(null_mut());
            if dc.is_null() {
                return Err(ERROR);
            }
            let (w, h) = (bounds.width(), bounds.height());
            let image = Self::new(dc, CreateCompatibleBitmap(dc, w, h)).and_then(|image| {
                if BitBlt(
                    image.dc,
                    0,
                    0,
                    w,
                    h,
                    dc,
                    bounds.left,
                    bounds.top,
                    SRCCOPY | CAPTUREBLT,
                ) == 0
                {
                    Err(ERROR)
                } else {
                    Ok(image)
                }
            });
            ReleaseDC(null_mut(), dc);
            image
        }
    }
    fn crop(&self, rect: Rect) -> Result<Frame, &'static str> {
        let (width, height) = (rect.width(), rect.height());
        let (buffer, bits) = Self::dib(width, height)?;
        unsafe {
            if BitBlt(
                buffer.dc, 0, 0, width, height, self.dc, rect.left, rect.top, SRCCOPY,
            ) == 0
                || GdiFlush() == 0
            {
                return Err(ERROR);
            }
            let stride = width as usize * 4;
            let data = slice::from_raw_parts(bits, stride * height as usize);
            Surface::new(data, stride, rect)
                .crop(rect, Shape::Desktop)
                .ok_or(ERROR)
        }
    }
    fn dib(width: i32, height: i32) -> Result<(Self, *mut u8), &'static str> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        unsafe {
            let bmp = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            Ok((Self::new(null_mut(), bmp)?, bits.cast()))
        }
    }
    fn present(&self, hwnd: HWND, w: i32, h: i32) -> Result<(), &'static str> {
        let size = SIZE { cx: w, cy: h };
        if unsafe {
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                null(),
                &size,
                self.dc,
                &POINT::default(),
                0,
                null(),
                ULW_OPAQUE,
            )
        } == 0
        {
            return Err(ERROR);
        }
        Ok(())
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bmp);
        }
    }
}

struct Overlay {
    hwnd: HWND,
    screen: Bitmap,
    canvas: Bitmap,
    foreground: HWND,
    bounds: Rect,
    font: HFONT,
    outline: HPEN,
    toolbar: Toolbar,
    cross: HCURSOR,
    arrow: HCURSOR,
}
impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            if GetCapture() == self.hwnd {
                ReleaseCapture();
            }
            ACTIVE_OVERLAY.store(0, Ordering::Relaxed);
            UnregisterHotKey(self.hwnd, VK_ESCAPE as i32);
            DestroyWindow(self.hwnd);
            DeleteObject(self.font);
            DeleteObject(self.outline);
        }
    }
}

impl Overlay {
    fn open() -> Result<Self, &'static str> {
        let bounds = desktop();
        let screen = Bitmap::freeze(bounds)?;
        let toolbar = Toolbar::new(bounds)?;
        unsafe {
            let canvas = Bitmap::new(
                screen.dc,
                CreateCompatibleBitmap(screen.dc, bounds.width(), bounds.height()),
            )?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: GetModuleHandleW(null()),
                hCursor: LoadCursorW(null_mut(), IDC_CROSS),
                lpszClassName: w!("PhoenixPrint.Selection"),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(ERROR);
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                class.lpszClassName,
                w!("Phoenix Print — Seleção"),
                WS_POPUP,
                bounds.left,
                bounds.top,
                bounds.width(),
                bounds.height(),
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            if hwnd.is_null() {
                return Err(ERROR);
            }
            let square = DWMWCP_DONOTROUND;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as _,
                (&raw const square).cast(),
                size_of_val(&square) as u32,
            );
            let font = CreateFontW(
                -((14 * GetDpiForWindow(hwnd) as i32) / 96),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET as _,
                0,
                0,
                CLEARTYPE_QUALITY as _,
                0,
                w!("Segoe UI"),
            );
            let dash = [4, 3];
            let outline = ExtCreatePen(
                (PS_GEOMETRIC | PS_USERSTYLE | PS_ENDCAP_FLAT) as u32,
                2,
                &LOGBRUSH {
                    lbStyle: BS_SOLID,
                    lbColor: 0xdedede,
                    lbHatch: 0,
                },
                dash.len() as u32,
                dash.as_ptr(),
            );
            let overlay = Self {
                hwnd,
                screen,
                canvas,
                foreground: GetForegroundWindow(),
                bounds,
                font,
                outline,
                toolbar,
                cross: class.hCursor,
                arrow: LoadCursorW(null_mut(), IDC_ARROW),
            };
            if outline.is_null() {
                return Err(ERROR);
            }
            // Publish the first complete frame before making the popup visible.
            overlay.paint(None, Some(Mode::Print))?;
            // A tray app does not necessarily have foreground activation rights.
            // Allow Esc before the first click without taking focus from the target.
            if RegisterHotKey(hwnd, VK_ESCAPE as i32, MOD_NOREPEAT, VK_ESCAPE as u32) != 0 {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            } else {
                ShowWindow(hwnd, SW_SHOW);
                if SetForegroundWindow(hwnd) == 0 {
                    return Err(
                        "Não foi possível ativar a seleção. Libere a tecla Esc e tente novamente.",
                    );
                }
            }
            ACTIVE_OVERLAY.store(hwnd as isize, Ordering::Relaxed);
            let mut cursor = POINT::default();
            GetCursorPos(&mut cursor);
            let over_toolbar = overlay
                .toolbar
                .contains((cursor.x - bounds.left, cursor.y - bounds.top));
            overlay.set_cursor(over_toolbar);
            Ok(overlay)
        }
    }

    fn set_cursor(&self, over_toolbar: bool) {
        unsafe { SetCursor(if over_toolbar { self.arrow } else { self.cross }) };
    }

    fn paint(&self, area: Option<Rect>, mode: Option<Mode>) -> Result<(), &'static str> {
        unsafe {
            // Never clear the visible surface. The compositor keeps showing
            // the previous frame while the next selection is being composed.
            let dc = self.canvas.dc;
            let (w, h) = (self.bounds.width(), self.bounds.height());
            let shade = BLENDFUNCTION {
                SourceConstantAlpha: 144,
                ..Default::default()
            };
            if PatBlt(dc, 0, 0, w, h, BLACKNESS) == 0
                || GdiAlphaBlend(dc, 0, 0, w, h, self.screen.dc, 0, 0, w, h, shade) == 0
            {
                return Err(ERROR);
            }
            if let Some(r) = area {
                if BitBlt(
                    dc,
                    r.left,
                    r.top,
                    r.width(),
                    r.height(),
                    self.screen.dc,
                    r.left,
                    r.top,
                    SRCCOPY,
                ) == 0
                {
                    return Err(ERROR);
                }
                // Anchor each dash sequence at the top or left so the opposite
                // edge can move without making the stationary edges crawl.
                let left = (r.left - 1).max(1);
                let top = (r.top - 1).max(1);
                let right = (r.right + 1).min(w - 1);
                let bottom = (r.bottom + 1).min(h - 1);
                let point = |x, y| POINT { x, y };
                let edges = [
                    point(left - 1, top),
                    point(right + 1, top),
                    point(left - 1, bottom),
                    point(right + 1, bottom),
                    point(left, top - 1),
                    point(left, bottom + 1),
                    point(right, top - 1),
                    point(right, bottom + 1),
                ];
                let previous = SelectObject(dc, self.outline);
                let drawn = PolyPolyline(dc, edges.as_ptr(), [2; 4].as_ptr(), 4);
                SelectObject(dc, previous);
                if drawn == 0 {
                    return Err(ERROR);
                }
                let text: Vec<_> = format!("{} × {} px", r.width(), r.height())
                    .encode_utf16()
                    .collect();
                let previous = SelectObject(dc, self.font);
                let mut size = SIZE::default();
                GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size);
                let x = r.left.min(w - size.cx - 20).max(0);
                let y = if r.top >= size.cy + 20 {
                    r.top - size.cy - 20
                } else {
                    (r.bottom + 8).min(h - size.cy - 12)
                };
                let label = RECT {
                    left: x,
                    top: y,
                    right: x + size.cx + 20,
                    bottom: y + size.cy + 12,
                };
                let brush = GetStockObject(DC_BRUSH);
                SetDCBrushColor(dc, 0x241e1c);
                FillRect(dc, &label, brush);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, 0xffffff);
                TextOutW(dc, x + 10, y + 6, text.as_ptr(), text.len() as i32);
                SelectObject(dc, previous);
            }
            if let Some(mode) = mode {
                self.toolbar.paint(dc, mode);
            }
            self.canvas.present(self.hwnd, w, h)
        }
    }

    fn select(&self, tray: &mut crate::tray::Tray) -> Result<Option<(Mode, Rect)>, &'static str> {
        let mut start = None;
        let mut area = None;
        let mut mode = Mode::Print;
        let mut pressed = None;
        let mut msg = MSG::default();
        let extent = Rect::new(0, 0, self.bounds.width(), self.bounds.height());
        unsafe {
            loop {
                if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                    PostQuitMessage(0);
                    return Ok(None);
                }
                if msg.hwnd == self.hwnd
                    && msg.message == WM_HOTKEY
                    && msg.wParam == VK_ESCAPE as usize
                {
                    return Ok(None);
                }
                if msg.message == WM_TIMER && msg.wParam == crate::tray::RESTORE {
                    tray.restore();
                    continue;
                }
                if msg.message == WM_HOTKEY || msg.message == crate::tray::EVENT {
                    continue;
                }
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
                    return Ok(None);
                }
                if msg.hwnd == self.hwnd {
                    let point = (msg.pt.x - self.bounds.left, msg.pt.y - self.bounds.top);
                    match msg.message {
                        CANCEL | WM_RBUTTONDOWN => return Ok(None),
                        CHECK_FOCUS => {
                            // Foreground events can be delayed or repeated by Windows.
                            let active = GetForegroundWindow();
                            if !active.is_null() && active != self.foreground && active != self.hwnd
                            {
                                return Ok(None);
                            }
                            continue;
                        }
                        WM_LBUTTONDOWN if self.toolbar.contains(point) => {
                            pressed = self.toolbar.hit(point);
                        }
                        WM_LBUTTONDOWN => {
                            SetCapture(self.hwnd);
                            start = Some(point);
                            self.set_cursor(false);
                            self.paint(None, None)?;
                        }
                        WM_LBUTTONUP => {
                            if let Some(origin) = start {
                                return Ok(extent.drag(origin, point).map(|rect| (mode, rect)));
                            }
                            if let Some(next) = pressed.take()
                                && self.toolbar.hit(point) == Some(next)
                                && next != mode
                            {
                                mode = next;
                                self.paint(None, Some(mode))?;
                            }
                        }
                        WM_MOUSEMOVE => {
                            if let Some(origin) = start {
                                let next = extent.drag(origin, point);
                                if next != area {
                                    self.paint(next, None)?;
                                    area = next;
                                }
                            } else {
                                self.set_cursor(self.toolbar.contains(point));
                            }
                        }
                        _ => {}
                    }
                }
                DispatchMessageW(&msg);
            }
        }
    }
}

pub fn capture(tray: &mut crate::tray::Tray) -> Result<Option<(Mode, Frame)>, &'static str> {
    let overlay = Overlay::open()?;
    let Some((mode, area)) = overlay.select(tray)? else {
        return Ok(None);
    };
    if desktop() != overlay.bounds {
        return Ok(None);
    }
    unsafe {
        ShowWindow(overlay.hwnd, SW_HIDE);
    }
    overlay.screen.crop(area).map(|frame| Some((mode, frame)))
}
