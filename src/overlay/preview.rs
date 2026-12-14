use super::Bitmap;
use phoenix_print::Frame;
use std::{
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::{null, null_mut},
    slice,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Shell::ShellExecuteW,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

pub struct Preview {
    pub hwnd: HWND,
    file: PathBuf,
    close: RECT,
}

impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

impl Preview {
    pub fn show(frame: &Frame, file: PathBuf) -> Option<Self> {
        unsafe {
            let mut point = POINT::default();
            GetCursorPos(&mut point);
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (mut dpi, mut dpi_y) = (0, 0);
            if GetMonitorInfoW(monitor, &mut info) == 0
                || GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) < 0
            {
                return None;
            }
            let px = |n: i32| (n * dpi as i32 + 48) / 96;
            let width = px(320);
            let scale =
                (width as f64 / frame.width as f64).min(px(180) as f64 / frame.height as f64);
            let iw = ((frame.width as f64 * scale).round() as i32).max(1);
            let ih = ((frame.height as f64 * scale).round() as i32).max(1);
            let photo = ih.max(px(68));
            let height = photo + px(56);
            let left = info.rcWork.right - width - px(14);
            let top = info.rcWork.bottom - height - px(14);
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: GetModuleHandleW(null()),
                hCursor: LoadCursorW(null_mut(), IDC_HAND),
                lpszClassName: w!("PhoenixPrint.Preview"),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return None;
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                class.lpszClassName,
                w!("Phoenix Print — Captura salva e copiada"),
                WS_POPUP,
                left,
                top,
                width,
                height,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            if hwnd.is_null() {
                return None;
            }
            let preview = Self {
                hwnd,
                file,
                close: RECT {
                    left: left + width - px(48),
                    right: left + width,
                    top: top + photo,
                    bottom: top + height,
                },
            };
            let (canvas, bits) = Bitmap::dib(width, height).ok()?;
            let pixels =
                slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (width * height) as usize);
            let (image, footer) = pixels.split_at_mut((width * photo) as usize);
            footer.fill([0x24, 0x1e, 0x1c, 255]);
            thumbnail(frame, image, width as usize, iw as usize, ih as usize);
            let dc = canvas.dc;
            let size = px(24);
            let icon = crate::tray::icon(size);
            if !icon.is_null() {
                DrawIconEx(
                    dc,
                    px(14),
                    photo + px(16),
                    icon,
                    size,
                    size,
                    0,
                    null_mut(),
                    DI_NORMAL,
                );
                DestroyIcon(icon);
            }
            SetBkMode(dc, TRANSPARENT as i32);
            let label = |x, y, size, weight, color, text: &str| {
                let font = CreateFontW(
                    -px(size),
                    0,
                    0,
                    0,
                    weight,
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
                let old = SelectObject(dc, font);
                let text: Vec<_> = text.encode_utf16().collect();
                SetTextColor(dc, color);
                TextOutW(dc, px(x), photo + px(y), text.as_ptr(), text.len() as i32);
                SelectObject(dc, old);
                DeleteObject(font);
            };
            label(50, 8, 14, 600, 0xffffff, "Captura salva e copiada");
            label(
                50,
                28,
                12,
                400,
                0xc9c4c1,
                &format!("{} × {} px   ·   Abrir PNG", frame.width, frame.height),
            );
            label(289, 12, 22, 400, 0xdad5d2, "×");
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, px(16), px(16));
            // Keep the preview visible even when the image matches the desktop.
            SetDCBrushColor(dc, 0x504947);
            FrameRgn(dc, region, GetStockObject(DC_BRUSH), 1, 1);
            if SetWindowRgn(hwnd, region, 0) == 0 {
                DeleteObject(region);
            }
            canvas.present(hwnd, width, height).ok()?;
            if SetTimer(hwnd, 1, 4000, None) == 0 {
                return None;
            }
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(preview)
        }
    }

    pub fn click(self, point: POINT) -> Result<(), &'static str> {
        if unsafe { PtInRect(&self.close, point) } != 0 {
            return Ok(());
        }
        let path: Vec<_> = self.file.as_os_str().encode_wide().chain([0]).collect();
        drop(self);
        if unsafe {
            ShellExecuteW(
                null_mut(),
                w!("open"),
                path.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        } as isize
            <= 32
        {
            return Err("Não foi possível abrir o PNG. Confira a pasta Capturas de Tela.");
        }
        Ok(())
    }
}

// Draw directly into the small top-down DIB. Blend in premultiplied space
// so transparent window corners don't leave a dark fringe on the checkerboard.
fn thumbnail(frame: &Frame, dest: &mut [[u8; 4]], stride: usize, width: usize, height: usize) {
    let top = (dest.len() / stride - height) / 2;
    let left = (stride - width) / 2;
    if dest.len() != width * height {
        dest.fill([0x19, 0x16, 0x15, 255]);
    }
    let source = frame.pixels();
    let sw = frame.width as usize;
    let sh = frame.height as usize;
    let sample = |i: usize, input: usize, output: usize| {
        let v =
            ((i as f32 + 0.5) * input as f32 / output as f32 - 0.5).clamp(0.0, (input - 1) as f32);
        (v as usize, (v as usize + 1).min(input - 1), v.fract())
    };
    for y in 0..height {
        let (a, b, fy) = sample(y, sh, height);
        for x in 0..width {
            let (l, r, fx) = sample(x, sw, width);
            let bg = if (x / 8 + y / 8).is_multiple_of(2) {
                64.0
            } else {
                82.0
            };
            let mut rgb = [0.0; 3];
            for (offset, weight) in [
                (a * sw + l, (1.0 - fx) * (1.0 - fy)),
                (a * sw + r, fx * (1.0 - fy)),
                (b * sw + l, (1.0 - fx) * fy),
                (b * sw + r, fx * fy),
            ] {
                let p = source[offset];
                let alpha = p[3] as f32 / 255.0;
                for c in 0..3 {
                    rgb[c] += weight * (bg + (p[c] as f32 - bg) * alpha);
                }
            }
            dest[(y + top) * stride + x + left] = [
                rgb[2].round() as u8,
                rgb[1].round() as u8,
                rgb[0].round() as u8,
                255,
            ];
        }
    }
}
