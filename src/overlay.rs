use phoenix_print::{Frame, Rect, Shape, Surface};
use std::{
    ptr::{null, null_mut},
    slice,
    sync::atomic::{AtomicIsize, Ordering},
};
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
static ACTIVE_OVERLAY: AtomicIsize = AtomicIsize::new(0);

pub fn foreground_changed(hwnd: HWND) {
    // The non-activating overlay must release its temporary Escape binding
    // if the user switches applications before clicking.
    let overlay = ACTIVE_OVERLAY.load(Ordering::Relaxed) as HWND;
    if !overlay.is_null() && hwnd != overlay {
        unsafe {
            PostMessageW(overlay, CANCEL, 0, 0);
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
            WM_ERASEBKGND => 1,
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
            let bmp = CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let buffer = Self::new(self.dc, bmp)?;
            if BitBlt(
                buffer.dc, 0, 0, width, height, self.dc, rect.left, rect.top, SRCCOPY,
            ) == 0
                || GdiFlush() == 0
            {
                return Err(ERROR);
            }
            let stride = width as usize * 4;
            let data = slice::from_raw_parts(bits.cast::<u8>(), stride * height as usize);
            Surface::new(data, stride, rect)
                .crop(rect, Shape::Desktop)
                .ok_or(ERROR)
        }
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
    bounds: Rect,
    font: HFONT,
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
        }
    }
}

impl Overlay {
    fn open() -> Result<Self, &'static str> {
        let bounds = desktop();
        let screen = Bitmap::freeze(bounds)?;
        unsafe {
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
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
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
            let overlay = Self {
                hwnd,
                screen,
                bounds,
                font,
            };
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
            SetCursor(class.hCursor);
            overlay.paint(None);
            Ok(overlay)
        }
    }

    fn paint(&self, area: Option<Rect>) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(self.hwnd, &mut ps);
            let (w, h) = (self.bounds.width(), self.bounds.height());
            PatBlt(dc, 0, 0, w, h, BLACKNESS);
            let shade = BLENDFUNCTION {
                SourceConstantAlpha: 144,
                ..Default::default()
            };
            GdiAlphaBlend(dc, 0, 0, w, h, self.screen.dc, 0, 0, w, h, shade);
            if let Some(r) = area {
                BitBlt(
                    dc,
                    r.left,
                    r.top,
                    r.width(),
                    r.height(),
                    self.screen.dc,
                    r.left,
                    r.top,
                    SRCCOPY,
                );
                let brush = GetStockObject(DC_BRUSH);
                SetDCBrushColor(dc, 0x3d71ff);
                let outline = RECT {
                    left: r.left - 1,
                    top: r.top - 1,
                    right: r.right + 1,
                    bottom: r.bottom + 1,
                };
                FrameRect(dc, &outline, brush);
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
                SetDCBrushColor(dc, 0x241e1c);
                FillRect(dc, &label, brush);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, 0xffffff);
                TextOutW(dc, x + 10, y + 6, text.as_ptr(), text.len() as i32);
                SelectObject(dc, previous);
            }
            EndPaint(self.hwnd, &ps);
        }
    }

    fn select(&self, tray: &mut crate::tray::Tray) -> Option<Rect> {
        let mut start = None;
        let mut area = None;
        let mut msg = MSG::default();
        let extent = Rect::new(0, 0, self.bounds.width(), self.bounds.height());
        unsafe {
            loop {
                if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                    PostQuitMessage(0);
                    return None;
                }
                if msg.hwnd == self.hwnd
                    && msg.message == WM_HOTKEY
                    && msg.wParam == VK_ESCAPE as usize
                {
                    return None;
                }
                if msg.message == WM_TIMER && msg.wParam == crate::tray::RESTORE {
                    tray.restore();
                    continue;
                }
                if msg.message == WM_HOTKEY || msg.message == crate::tray::EVENT {
                    continue;
                }
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
                    return None;
                }
                if msg.hwnd == self.hwnd {
                    // Both ends snap identically to the exclusive desktop boundary.
                    let point = (
                        (msg.pt.x - self.bounds.left)
                            + i32::from(msg.pt.x == self.bounds.right - 1),
                        (msg.pt.y - self.bounds.top)
                            + i32::from(msg.pt.y == self.bounds.bottom - 1),
                    );
                    match msg.message {
                        CANCEL | WM_RBUTTONDOWN => return None,
                        WM_PAINT => {
                            self.paint(area);
                            continue;
                        }
                        WM_LBUTTONDOWN => {
                            SetCapture(self.hwnd);
                            start = Some(point);
                        }
                        WM_MOUSEMOVE | WM_LBUTTONUP if start.is_some() => {
                            area = extent.selection(start.unwrap(), point);
                            if msg.message == WM_LBUTTONUP {
                                return area;
                            }
                            InvalidateRect(self.hwnd, null(), 0);
                        }
                        _ => {}
                    }
                }
                DispatchMessageW(&msg);
            }
        }
    }
}

pub fn capture(tray: &mut crate::tray::Tray) -> Result<Option<Frame>, &'static str> {
    let overlay = Overlay::open()?;
    let Some(area) = overlay.select(tray) else {
        return Ok(None);
    };
    if desktop() != overlay.bounds {
        return Ok(None);
    }
    unsafe {
        ShowWindow(overlay.hwnd, SW_HIDE);
    }
    overlay.screen.crop(area).map(Some)
}
