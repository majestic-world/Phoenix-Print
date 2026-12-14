#![cfg(windows)]
//! Run with an interactive, disposable Windows session and Phoenix Print closed.
//! This test owns the foreground and replaces the session clipboard.
use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    io::Cursor,
    os::windows::{ffi::OsStringExt, io::AsRawHandle},
    path::PathBuf,
    process::{Child, Command},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows::core::PWSTR;
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::CoTaskMemFree, DataExchange::*, Memory::*, ProcessStatus::*, Threading::*},
        UI::{
            Accessibility::NotifyWinEvent,
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::{FOLDERID_Screenshots, KF_FLAG_CREATE, SHGetKnownFolderPath},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

struct Resources {
    private_kib: usize,
    handles: u32,
    cpu_ticks: u64,
}
impl std::fmt::Display for Resources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} KiB privados, {} handles",
            self.private_kib, self.handles
        )
    }
}
fn resources(app: &App) -> Resources {
    unsafe {
        let process = app.0.as_raw_handle();
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let mut handles = 0;
        assert_ne!(
            GetProcessMemoryInfo(
                process,
                (&raw mut counters).cast(),
                size_of_val(&counters) as u32
            ),
            0
        );
        assert_ne!(GetProcessHandleCount(process, &mut handles), 0);
        let mut created = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        assert_ne!(
            GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user),
            0
        );
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) + u64::from(t.dwLowDateTime);
        Resources {
            private_kib: counters.PrivateUsage / 1024,
            handles,
            cpu_ticks: ticks(kernel) + ticks(user),
        }
    }
}

fn p95(samples: &mut [Duration]) -> Duration {
    samples.sort();
    samples[(samples.len() * 95).div_ceil(100) - 1]
}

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

fn wait_for_png(before: u32) {
    until(|| unsafe {
        GetClipboardSequenceNumber() != before
            && IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("PNG"))) != 0
    });
}

struct Screenshots {
    folder: PathBuf,
    existing: HashSet<PathBuf>,
}
impl Screenshots {
    fn new() -> Self {
        let folder = unsafe {
            let mut path = null_mut();
            assert_eq!(
                SHGetKnownFolderPath(
                    &FOLDERID_Screenshots,
                    KF_FLAG_CREATE as u32,
                    null_mut(),
                    &mut path
                ),
                0
            );
            let folder = PathBuf::from(OsString::from_wide(PWSTR(path).as_wide()));
            CoTaskMemFree(path.cast());
            folder
        };
        eprintln!("Validando PNGs em {}", folder.display());
        let existing = fs::read_dir(&folder)
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        Self { folder, existing }
    }
    fn verify(&self, png: &[u8]) {
        // Each completed capture adds one file. Never touch pre-existing files
        // or remove anything unless its contents match this fixture's clipboard.
        let mut files = fs::read_dir(&self.folder)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| {
                p.extension().is_some_and(|ext| ext == "png") && !self.existing.contains(p)
            });
        let path = files.next().expect("PNG não salvo");
        assert!(
            files.next().is_none(),
            "PNG extra após cancelar ou repetir atalho"
        );
        let bytes = fs::read(&path).unwrap();
        assert!(
            bytes.ends_with(b"IEND\xaeB`\x82") && png.starts_with(&bytes),
            "PNG salvo diferente do clipboard"
        );
        fs::remove_file(path).unwrap();
    }
}

fn preview() -> HWND {
    unsafe { FindWindowW(w!("PhoenixPrint.Preview"), null()) }
}

fn png_clipboard(saved: &Screenshots) -> (u32, u32, Vec<u8>) {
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
        saved.verify(&png);
        until(|| !preview().is_null() && IsWindowVisible(preview()) != 0);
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
        let mut position = POINT::default();
        assert_ne!(GetCursorPos(&mut position), 0);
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
        let bench = std::env::var_os("PHOENIX_BENCH").is_some();
        let count = if bench { 20 } else { 4 };
        let saved = Screenshots::new();
        capture_windows(&app, target, bg, bounds, count, bench, &saved);
        select_regions(target, count, &saved);
        if bench {
            measure_idle(&app, "após a série");
        }
        check_square_windows(target, &saved);
        if bench {
            measure_idle(&app, "após maximizar");
        }
        DestroyWindow(target);
        DestroyWindow(bg);
        SetCursorPos(position.x, position.y);
    }
}

fn capture_windows(
    app: &App,
    target: HWND,
    bg: HWND,
    bounds: RECT,
    count: usize,
    bench: bool,
    saved: &Screenshots,
) {
    unsafe {
        let mut windows = Vec::new();
        let mut first = None;
        if bench {
            eprintln!("Repouso inicial: {}", resources(app));
        }
        for i in 0..count {
            let color = if i % 2 == 0 { 0x0000ff } else { 0x00ff00 };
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
            wait_for_png(before);
            let elapsed = now.elapsed();
            let (w, h, rgba) = png_clipboard(saved);
            if i == 0 {
                eprintln!("Primeira janela {w}×{h} {elapsed:?}");
            }
            windows.push(elapsed);
            if bench && (i == 1 || i == count - 1) {
                eprintln!("Após {} janelas: {}", i + 1, resources(app));
            }
            assert_eq!(
                (w, h),
                (
                    (bounds.right - bounds.left) as u32,
                    (bounds.bottom - bounds.top) as u32
                )
            );
            let mid = (h / 2 * w + w / 2) as usize * 4;
            assert_eq!(&rgba[mid..mid + 4], &[0, 0, 0, 255]);
            for y in [0, h - 1] {
                for right in [false, true] {
                    let alpha = |offset: u32| {
                        let x = if right { w - 1 - offset } else { offset };
                        rgba[(y * w + x) as usize * 4 + 3]
                    };
                    assert!(
                        (0..4).all(|i| alpha(i) == 0),
                        "sombra no canto: y={y}, direita={right}"
                    );
                    assert!(
                        (4..w / 2).any(|i| (1..255).contains(&alpha(i))),
                        "borda sem suavização: y={y}, direita={right}"
                    );
                }
            }
            let corners = rgba[..40].to_vec();
            if let Some(previous) = first {
                assert_eq!(corners, previous);
            }
            first = Some(corners);
        }
        eprintln!("n={count} janela p95 {:?}", p95(&mut windows));
    }
}

fn select_regions(target: HWND, count: usize, saved: &Screenshots) {
    unsafe {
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
            assert!(
                preview().is_null(),
                "a prévia não deve entrar no próximo recorte"
            );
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
        DwmFlush();
        assert_eq!(GetClipboardSequenceNumber(), before);

        select();
        SetCursorPos(200, 160);
        mouse_event(MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        until(|| overlay().is_null());
        DwmFlush();
        assert_eq!(GetClipboardSequenceNumber(), before);

        select();
        PostMessageW(overlay(), WM_DISPLAYCHANGE, 32, 0);
        until(|| overlay().is_null());
        DwmFlush();
        assert_eq!(GetClipboardSequenceNumber(), before);

        select();
        SetCursorPos(
            GetSystemMetrics(SM_CXSCREEN) - 1,
            GetSystemMetrics(SM_CYSCREEN) - 1,
        );
        mouse_event(MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        until(|| overlay().is_null());
        DwmFlush();
        assert_eq!(GetClipboardSequenceNumber(), before);

        let mut selections = Vec::new();
        let mut copies = Vec::new();
        for i in 0..count {
            until(|| GetForegroundWindow() == target);
            selections.push(select());
            let (start, end) = match i % 4 {
                0 => ((120, 140), (420, 280)),
                1 => ((420, 280), (120, 140)),
                2 => ((120, 280), (420, 140)),
                _ => ((420, 140), (120, 280)),
            };
            SetCursorPos(start.0, start.1);
            mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
            let hwnd = overlay();
            let mut samples = Vec::new();
            let mut border = Vec::new();
            if i == 0 {
                // Repeated foreground events for the same app must not dismiss
                // a drag. Check the composed frame, not just the window handle.
                NotifyWinEvent(
                    EVENT_SYSTEM_FOREGROUND,
                    target,
                    OBJID_WINDOW,
                    CHILDID_SELF as i32,
                );
                let dc = GetDC(null_mut());
                SetCursorPos(250, 230);
                DwmFlush();
                for x in (250..410).step_by(8) {
                    SetCursorPos(x, 240);
                    DwmFlush();
                    samples.push((overlay(), GetPixel(dc, 55, 380)));
                }
                // Sample two full dash periods on the black fixture, across
                // both pixels of each stroke and the inside of the selection.
                for offset in 0..14 {
                    border.push([
                        GetPixel(dc, 118, 170 + offset),
                        GetPixel(dc, 119, 170 + offset),
                        GetPixel(dc, 120, 170 + offset),
                        GetPixel(dc, 160 + offset, 138),
                        GetPixel(dc, 160 + offset, 139),
                        GetPixel(dc, 160 + offset, 140),
                    ]);
                }
                ReleaseDC(null_mut(), dc);
            }
            SetCursorPos(end.0, end.1);
            let before = GetClipboardSequenceNumber();
            let now = Instant::now();
            mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
            wait_for_png(before);
            copies.push(now.elapsed());
            let (w, h, rgba) = png_clipboard(saved);
            assert_eq!((w, h), (300, 140));
            assert!(rgba.as_chunks::<4>().0.iter().all(|p| *p == [0, 0, 0, 255]));
            if let Some(&(_, shade)) = samples.first() {
                assert_ne!(shade, 0);
                assert_ne!(shade, 0x00ff00);
                assert!(
                    samples
                        .iter()
                        .all(|&(window, outside)| window == hwnd && outside == shade),
                    "{samples:?}"
                );
                assert_eq!(border[..7], border[7..]);
                for edge in [0, 3] {
                    for row in &border {
                        assert_eq!(row[edge], row[edge + 1]);
                        assert_eq!(row[edge + 2], 0);
                    }
                    let light = border.iter().filter(|row| row[edge] >= 0xc0c0c0).count();
                    assert_eq!(light, 8, "{border:?}");
                    assert_eq!(border.iter().filter(|row| row[edge] == 0).count(), 6);
                }
                eprintln!("Seleção visível e estável durante 20 movimentos");
            }
        }
        eprintln!(
            "n={count} p95 seleção {:?}, cópia {:?}",
            p95(&mut selections),
            p95(&mut copies)
        );
        select();
        SetCursorPos(200, 160);
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        SetCursorPos(201, 161);
        let before = GetClipboardSequenceNumber();
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        wait_for_png(before);
        assert_eq!(png_clipboard(saved), (1, 1, vec![0, 0, 0, 255]));
        assert_eq!(GetForegroundWindow(), target);
        let mut popup = RECT::default();
        assert_ne!(GetWindowRect(preview(), &mut popup), 0);
        let unit = (popup.right - popup.left) as f32 / 320.0;
        let button = POINT {
            x: popup.right - (24.0 * unit) as i32,
            y: popup.bottom - (28.0 * unit) as i32,
        };
        assert_eq!(WindowFromPoint(button), preview());
        SetCursorPos(button.x, button.y);
        mouse_event(MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        until(|| preview().is_null());
        assert_eq!(GetForegroundWindow(), target);
    }
}
fn check_square_windows(target: HWND, saved: &Screenshots) {
    unsafe {
        let square = DWMWCP_DONOTROUND;
        assert_eq!(
            DwmSetWindowAttribute(
                target,
                DWMWA_WINDOW_CORNER_PREFERENCE as _,
                (&raw const square).cast(),
                size_of_val(&square) as u32
            ),
            0
        );
        for maximized in [false, true] {
            if maximized {
                ShowWindow(target, SW_MAXIMIZE);
            }
            UpdateWindow(target);
            // Give the thumbnail a known non-grey subject. The actual screenshot
            // and preview must agree on channel order and aspect ratio.
            let subject = 0x815626;
            if maximized {
                let dc = GetDC(target);
                let mut client = RECT::default();
                GetClientRect(target, &mut client);
                let brush = GetStockObject(DC_BRUSH);
                SetDCBrushColor(dc, subject);
                FillRect(dc, &client, brush);
                let circle = CreateSolidBrush(0x5381ff);
                let old = SelectObject(dc, circle);
                let unit = client.bottom.min(client.right) / 10;
                Ellipse(dc, unit, unit, unit * 4, unit * 4);
                SelectObject(dc, old);
                DeleteObject(circle);
                ReleaseDC(target, dc);
            }
            DwmFlush();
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
            let before = GetClipboardSequenceNumber();
            assert_eq!(GetForegroundWindow(), target);
            key(VK_MENU, false);
            key(VK_SNAPSHOT, false);
            key(VK_SNAPSHOT, true);
            key(VK_MENU, true);
            wait_for_png(before);
            let (width, height, rgba) = png_clipboard(saved);
            assert_eq!(
                (width, height),
                (
                    (bounds.right - bounds.left) as u32,
                    (bounds.bottom - bounds.top) as u32
                )
            );
            assert_ne!(rgba[3], 0, "canto quadrado cortado");
            assert_eq!(GetForegroundWindow(), target);
            if maximized {
                let mut popup = RECT::default();
                assert_ne!(GetWindowRect(preview(), &mut popup), 0);
                let now = Instant::now();
                eprintln!(
                    "Prévia visível: {},{} {}×{}",
                    popup.left,
                    popup.top,
                    popup.right - popup.left,
                    popup.bottom - popup.top
                );
                DwmFlush();
                let dc = GetDC(null_mut());
                let center = GetPixel(
                    dc,
                    (popup.left + popup.right) / 2,
                    (popup.top + popup.bottom) / 2,
                );
                ReleaseDC(null_mut(), dc);
                assert_eq!(
                    center, subject,
                    "cor do centro da prévia diferente da janela"
                );
                let mid = (height / 2 * width + width / 2) as usize * 4;
                assert_eq!(&rgba[mid..mid + 4], &[0x26, 0x56, 0x81, 255]);
                until(|| preview().is_null());
                assert!(now.elapsed() >= Duration::from_secs(3));
                assert_eq!(GetForegroundWindow(), target);
            }
        }
        ShowWindow(target, SW_RESTORE);
    }
}

fn measure_idle(app: &App, stage: &str) {
    let idle = Instant::now();
    until(|| idle.elapsed() >= Duration::from_secs(2));
    let before = resources(app);
    let now = Instant::now();
    until(|| now.elapsed() >= Duration::from_secs(1));
    let after = resources(app);
    eprintln!(
        "Repouso {stage}: {after}; CPU em um núcleo {:.3}%",
        (after.cpu_ticks - before.cpu_ticks) as f64 / 100000.0 / now.elapsed().as_secs_f64()
    );
}
