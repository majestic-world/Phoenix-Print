#![cfg(windows)]
//! Run with an interactive, disposable Windows session and Phoenix Print closed.
//! This test owns the foreground and replaces the session clipboard.
use std::{
    io::Cursor,
    process::{Child, Command},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{DataExchange::*, Memory::*},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

struct App(Child);
impl Drop for App {
    fn drop(&mut self) {
        unsafe {
            let hwnd = FindWindowW(w!("PhoenixPrint.Owner"), null());
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == self.0.id() {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
        for _ in 0..50 {
            if self.0.try_wait().unwrap().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[track_caller]
fn until(mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    unsafe {
        while !ready() {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            assert!(start.elapsed() < Duration::from_secs(5), "tempo esgotado");
            thread::sleep(Duration::from_millis(2));
        }
    }
}

fn key(vk: u16, up: bool) {
    unsafe {
        let mut event = INPUT {
            r#type: INPUT_KEYBOARD,
            ..Default::default()
        };
        event.Anonymous.ki = KEYBDINPUT {
            wVk: vk,
            wScan: MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16,
            dwFlags: (if up { KEYEVENTF_KEYUP } else { 0 })
                | (if vk == VK_SNAPSHOT {
                    KEYEVENTF_EXTENDEDKEY
                } else {
                    0
                }),
            ..Default::default()
        };
        assert_eq!(SendInput(1, &event, size_of::<INPUT>() as i32), 1);
    }
}

fn png_clipboard() -> (u32, u32, Vec<u8>) {
    unsafe {
        until(|| OpenClipboard(null_mut()) != 0);
        let h = GetClipboardData(RegisterClipboardFormatW(w!("PNG")));
        assert!(!h.is_null());
        let data = GlobalLock(h);
        assert!(!data.is_null());
        let png = std::slice::from_raw_parts(data.cast::<u8>(), GlobalSize(h)).to_vec();
        GlobalUnlock(h);
        assert!(!GetClipboardData(17).is_null(), "CF_DIBV5");
        CloseClipboard();
        let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut data).unwrap();
        (info.width, info.height, data)
    }
}

// An Alt release can open DefWindowProc's modal system menu. The fixture has
// no menu and must keep pumping messages while the clipboard is inspected.
unsafe extern "system" fn fixture(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_SYSCOMMAND && w as u32 & 0xfff0 == SC_KEYMENU {
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

#[test]
#[ignore = "requires an isolated interactive Windows desktop and disposable clipboard"]
fn capture_on_windows() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        assert!(
            FindWindowW(w!("PhoenixPrint.Owner"), null()).is_null(),
            "Feche o Phoenix Print antes do teste"
        );
        let start = Instant::now();
        let launch = || {
            Command::new(env!("CARGO_BIN_EXE_phoenix-print"))
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        };
        let mut app = App(launch());
        let mut errors = app.0.stderr.take().unwrap();
        thread::spawn(move || std::io::copy(&mut errors, &mut std::io::stderr()));
        until(|| !FindWindowW(w!("PhoenixPrint.Owner"), null()).is_null());
        let mut duplicate = launch();
        until(|| duplicate.try_wait().unwrap().is_some());
        assert!(app.0.try_wait().unwrap().is_none());
        let bg = CreateWindowExW(
            0,
            w!("STATIC"),
            null(),
            WS_POPUP | WS_VISIBLE,
            30,
            30,
            610,
            410,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        let class = WNDCLASSW {
            lpfnWndProc: Some(fixture),
            lpszClassName: w!("PhoenixPrint.Fixture"),
            hbrBackground: GetStockObject(BLACK_BRUSH),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let target = CreateWindowExW(
            0,
            class.lpszClassName,
            w!("Phoenix Print • Teste"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            60,
            60,
            480,
            300,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!target.is_null());
        if SetForegroundWindow(target) == 0 {
            SetWindowPos(target, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let point = POINT { x: 220, y: 180 };
            assert_eq!(WindowFromPoint(point), target);
            SetCursorPos(point.x, point.y);
            mouse_event(MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
            SetWindowPos(target, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        }
        until(|| GetForegroundWindow() == target);
        let mut bounds = RECT::default();
        assert_eq!(
            DwmGetWindowAttribute(
                target,
                DWMWA_EXTENDED_FRAME_BOUNDS as _,
                (&raw mut bounds).cast(),
                size_of::<RECT>() as u32
            ),
            0
        );
        UpdateWindow(target);
        UpdateWindow(bg);
        eprintln!("Janela controlada pronta em {:?}", start.elapsed());
        let mut first = None;
        for color in [0x0000ff, 0x00ff00] {
            let dc = GetDC(bg);
            let brush = CreateSolidBrush(color);
            FillRect(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: 610,
                    bottom: 410,
                },
                brush,
            );
            DeleteObject(brush);
            ReleaseDC(bg, dc);
            DwmFlush();
            let before = GetClipboardSequenceNumber();
            assert_eq!(GetForegroundWindow(), target);
            let now = Instant::now();
            key(VK_MENU, false);
            key(VK_SNAPSHOT, false);
            key(VK_SNAPSHOT, true);
            key(VK_MENU, true);
            until(|| {
                GetClipboardSequenceNumber() != before
                    && IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("PNG"))) != 0
            });
            let elapsed = now.elapsed();
            let (w, h, rgba) = png_clipboard();
            eprintln!(
                "janela {w}×{h} {elapsed:?} desde início {:?}",
                start.elapsed()
            );
            assert_eq!(
                (w, h),
                (
                    (bounds.right - bounds.left) as u32,
                    (bounds.bottom - bounds.top) as u32
                )
            );
            let mid = (h / 2 * w + w / 2) as usize * 4;
            assert_eq!(&rgba[mid..mid + 4], &[0, 0, 0, 255]);
            assert_eq!(rgba[3], 0);
            assert!(
                rgba[..w as usize * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| (1..255).contains(&p[3]))
            );
            let corners = rgba[..40].to_vec();
            if let Some(previous) = first {
                assert_eq!(corners, previous);
            }
            first = Some(corners);
        }
        let overlay = || FindWindowW(w!("PhoenixPrint.Selection"), null());
        let select = || {
            let now = Instant::now();
            key(VK_SNAPSHOT, false);
            key(VK_SNAPSHOT, true);
            until(|| {
                !overlay().is_null()
                    && IsWindowVisible(overlay()) != 0
                    && WindowFromPoint(POINT { x: 220, y: 180 }) == overlay()
            });
            assert_eq!(WindowFromPoint(POINT { x: 220, y: 180 }), overlay());
            now.elapsed()
        };
        let before = GetClipboardSequenceNumber();
        let elapsed = select();
        eprintln!("Primeira seleção {elapsed:?}");
        let original = overlay();
        key(VK_SNAPSHOT, false);
        key(VK_SNAPSHOT, true);
        assert_eq!(overlay(), original);
        key(VK_ESCAPE, false);
        key(VK_ESCAPE, true);
        until(|| overlay().is_null());
        assert_eq!(GetClipboardSequenceNumber(), before);

        select();
        SetCursorPos(200, 160);
        mouse_event(MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        until(|| overlay().is_null());
        assert_eq!(GetClipboardSequenceNumber(), before);

        let mut selections = Vec::new();
        let mut copies = Vec::new();
        for i in 0..if std::env::var_os("PHOENIX_BENCH").is_some() {
            20
        } else {
            2
        } {
            until(|| GetForegroundWindow() == target);
            selections.push(select());
            let (start, end) = if i % 2 == 0 {
                ((120, 140), (420, 280))
            } else {
                ((420, 280), (120, 140))
            };
            SetCursorPos(start.0, start.1);
            mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
            SetCursorPos(end.0, end.1);
            if i == 0 && std::env::var_os("PHOENIX_PREVIEW").is_some() {
                let pause = Instant::now();
                until(|| pause.elapsed() > Duration::from_secs(4));
            }
            let before = GetClipboardSequenceNumber();
            let now = Instant::now();
            mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
            until(|| {
                GetClipboardSequenceNumber() != before
                    && IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("PNG"))) != 0
            });
            copies.push(now.elapsed());
            let (w, h, rgba) = png_clipboard();
            assert_eq!((w, h), (300, 140));
            assert!(rgba.as_chunks::<4>().0.iter().all(|p| *p == [0, 0, 0, 255]));
        }
        selections.sort();
        copies.sort();
        let p95 = (selections.len() * 95).div_ceil(100) - 1;
        eprintln!(
            "n={} seleção p95 {:?}, cópia p95 {:?}",
            selections.len(),
            selections[p95],
            copies[p95]
        );
        DestroyWindow(target);
        DestroyWindow(bg);
    }
}
