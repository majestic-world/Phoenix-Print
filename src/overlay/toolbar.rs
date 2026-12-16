use super::{ERROR, Mode};
use phoenix_print::Rect;
use std::ptr::null_mut;
use windows_sys::{
    Win32::{
        Foundation::{COLORREF, POINT, RECT},
        Graphics::Gdi::*,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::GetCursorPos,
        },
    },
    core::w,
};

pub(super) struct Toolbar {
    bounds: Rect,
    print: Rect,
    text: Rect,
    dpi: i32,
    font: HFONT,
}

impl Toolbar {
    pub(super) fn new(desktop: Rect) -> Result<Self, &'static str> {
        let mut cursor = POINT::default();
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut dy) = (96, 96);
        unsafe {
            GetCursorPos(&mut cursor);
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(monitor, &mut screen) == 0 {
                return Err(ERROR);
            }
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
        }
        let dpi = dpi as i32;
        let px = |dip| (dip * dpi + 48) / 96;
        let screen = screen.rcMonitor;
        let x = screen.left - desktop.left + (screen.right - screen.left - px(254)) / 2;
        let y = screen.top - desktop.top + px(20);
        let rect = |l, t, r, b| Rect::new(x + px(l), y + px(t), x + px(r), y + px(b));
        let font = unsafe {
            CreateFontW(
                -px(14),
                0,
                0,
                0,
                FW_SEMIBOLD as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                w!("Segoe UI"),
            )
        };
        if font.is_null() {
            return Err(ERROR);
        }
        Ok(Self {
            bounds: rect(0, 0, 254, 48),
            print: rect(6, 6, 94, 42),
            text: rect(100, 6, 248, 42),
            dpi,
            font,
        })
    }

    pub(super) fn contains(&self, point: (i32, i32)) -> bool {
        contains(self.bounds, point)
    }

    pub(super) fn hit(&self, point: (i32, i32)) -> Option<Mode> {
        if contains(self.print, point) {
            Some(Mode::Print)
        } else if contains(self.text, point) {
            Some(Mode::Text)
        } else {
            None
        }
    }

    pub(super) fn paint(&self, dc: HDC, selected: Mode) {
        let px = |dip| (dip * self.dpi + 48) / 96;
        unsafe {
            let saved = SaveDC(dc);
            SelectObject(dc, GetStockObject(DC_PEN));
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SelectObject(dc, self.font);
            SetBkMode(dc, TRANSPARENT as i32);
            SetDCPenColor(dc, rgb(0x484848));
            SetDCBrushColor(dc, rgb(0x202020));
            rounded(dc, self.bounds, px(16));
            for (mode, button, label) in [
                (Mode::Print, self.print, w!("Print")),
                (Mode::Text, self.text, w!("Extrair texto")),
            ] {
                if mode == selected {
                    SetDCPenColor(dc, rgb(0x516575));
                    SetDCBrushColor(dc, rgb(0x303d48));
                    rounded(dc, button, px(10));
                    let mid = (button.left + button.right) / 2;
                    let accent = Rect::new(
                        mid - px(9),
                        button.bottom - px(4),
                        mid + px(9),
                        button.bottom - px(2),
                    );
                    SetDCPenColor(dc, rgb(0x65caff));
                    SetDCBrushColor(dc, rgb(0x65caff));
                    rounded(dc, accent, px(2));
                }
                let ink = rgb(if mode == selected { 0xf5fbff } else { 0xd8d8d8 });
                SetDCPenColor(dc, ink);
                let brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
                let x = button.left + px(12);
                let y = button.top + px(9);
                let point = |a, b| POINT {
                    x: x + px(a),
                    y: y + px(b),
                };
                match mode {
                    Mode::Print => {
                        let body = [
                            point(1, 5),
                            point(5, 5),
                            point(7, 2),
                            point(13, 2),
                            point(15, 5),
                            point(19, 5),
                            point(19, 17),
                            point(1, 17),
                            point(1, 5),
                        ];
                        Polyline(dc, body.as_ptr(), body.len() as i32);
                        Ellipse(dc, x + px(7), y + px(7), x + px(14), y + px(14));
                    }
                    Mode::Text => {
                        let marks = [
                            [point(1, 6), point(1, 2), point(5, 2)],
                            [point(15, 2), point(19, 2), point(19, 6)],
                            [point(1, 13), point(1, 17), point(5, 17)],
                            [point(15, 17), point(19, 17), point(19, 13)],
                        ];
                        PolyPolyline(dc, marks.as_ptr().cast(), [3; 4].as_ptr(), 4);
                        for (a, b, h) in [(5, 16, 6), (5, 16, 10), (5, 13, 14)] {
                            MoveToEx(dc, x + px(a), y + px(h), null_mut());
                            LineTo(dc, x + px(b), y + px(h));
                        }
                    }
                }
                SelectObject(dc, brush);
                SetTextColor(dc, ink);
                let mut text = RECT {
                    left: x + px(28),
                    top: button.top,
                    right: button.right,
                    bottom: button.bottom,
                };
                DrawTextW(
                    dc,
                    label,
                    -1,
                    &mut text,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            }
            RestoreDC(dc, saved);
        }
    }
}

impl Drop for Toolbar {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.font) };
    }
}

fn contains(rect: Rect, (x, y): (i32, i32)) -> bool {
    (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y)
}

unsafe fn rounded(dc: HDC, rect: Rect, corner: i32) {
    unsafe {
        RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            corner,
            corner,
        )
    };
}

const fn rgb(hex: u32) -> COLORREF {
    ((hex & 0xff) << 16) | (hex & 0xff00) | (hex >> 16)
}
