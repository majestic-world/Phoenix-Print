#![windows_subsystem = "windows"]

mod keys;
mod output;
mod overlay;
mod tray;
mod window;

use phoenix_print::Frame;
use std::sync::mpsc;
use std::{
    ptr::{null, null_mut},
    sync::atomic::{AtomicIsize, AtomicU32, Ordering},
    thread,
    time::Duration,
};
use window::Target;
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{Accessibility::*, HiDpi::*, WindowsAndMessaging::*},
    },
    core::w,
};

const FINISHED: u32 = WM_APP + 2;
const RESTORE: u32 = WM_APP + 3;
static TASKBAR: AtomicU32 = AtomicU32::new(0);
static PREVIOUS: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn owner_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_CLOSE {
            PostQuitMessage(0);
            return 0;
        }
        if msg != 0 && msg == TASKBAR.load(Ordering::Relaxed) {
            PostMessageW(hwnd, RESTORE, 0, 0);
            return 0;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

fn remember(hwnd: HWND) {
    unsafe {
        let mut name = [0; 128];
        let len = GetClassNameW(hwnd, name.as_mut_ptr(), 128);
        if len == 0 || Target::from(hwnd).is_none() {
            return;
        }
        let class = &name[..len as usize];
        if ![
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "NotifyIconOverflowWindow",
            "TopLevelWindowForOverflowXamlIsland",
            "Progman",
            "WorkerW",
        ]
        .iter()
        .any(|s| class.iter().copied().eq(s.encode_utf16()))
        {
            PREVIOUS.store(hwnd as isize, Ordering::Relaxed);
        }
    }
}
unsafe extern "system" fn focus(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    remember(hwnd);
}

enum Request {
    Window(Option<Target>),
    Region(Frame),
}

fn select(send: &mpsc::Sender<Request>, tray: &mut tray::Tray) -> bool {
    match overlay::capture() {
        Ok(Some(frame)) => send.send(Request::Region(frame)).is_ok(),
        Ok(None) => false,
        Err(err) => {
            eprintln!("{err}");
            tray.error(err);
            false
        }
    }
}

fn worker(
    owner: isize,
    requests: mpsc::Receiver<Request>,
    results: mpsc::Sender<Result<(Frame, Vec<u8>), String>>,
) {
    let mut graphics = None;
    loop {
        // Keep the device warm only for a burst of captures. Once released,
        // wait indefinitely for user input rather than waking on a timer.
        let request = if graphics.is_some() {
            match requests.recv_timeout(Duration::from_millis(750)) {
                Ok(request) => request,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    graphics = None;
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            let Ok(request) = requests.recv() else {
                break;
            };
            request
        };
        let result = (|| {
            let frame = match request {
                Request::Region(frame) => frame,
                Request::Window(target) => {
                    let target = target.ok_or("Nenhuma janela disponível.")?;
                    let device = match &graphics {
                        Some(device) => device,
                        None => graphics.insert(window::Capture::new().map_err(|e| e.to_string())?),
                    };
                    match device.capture(target) {
                        Ok(frame) => frame,
                        Err(err) => {
                            graphics = None;
                            return Err(format!("Não foi possível capturar a janela: {err}"));
                        }
                    }
                }
            };
            let png = frame.png().map_err(|_| "Falha ao gerar PNG.")?;
            Ok((frame, png))
        })();
        if results.send(result).is_err() {
            break;
        }
        unsafe {
            PostMessageW(owner as HWND, FINISHED, 0, 0);
        }
    }
}

fn run(hwnd: HWND) -> Result<(), &'static str> {
    let mut tray = tray::Tray::new(hwnd).ok_or("Não foi possível criar o ícone na bandeja.")?;
    let keys = keys::Keys::install(hwnd);
    if keys.is_none() {
        tray.error(
            "Print Screen e Alt + Print Screen indisponíveis. Libere os atalhos em outros apps ou em Configurações > Acessibilidade > Teclado. Use o menu da bandeja.",
        );
    }
    remember(unsafe { GetForegroundWindow() });
    let watcher = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            null_mut(),
            Some(focus),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    let (send, requests) = mpsc::channel();
    let (results, receive) = mpsc::channel();
    let id = hwnd as isize;
    thread::spawn(move || worker(id, requests, results));
    let mut busy = false;
    let mut last: Option<Vec<u8>> = None;
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        match msg.message {
            RESTORE => {
                if !tray.add() {
                    unsafe {
                        SetTimer(hwnd, 1, 1000, None);
                    }
                }
            }
            WM_TIMER if msg.wParam == 1 => {
                if tray.add() {
                    unsafe {
                        KillTimer(hwnd, 1);
                    }
                }
            }
            WM_HOTKEY if msg.hwnd == hwnd => {
                if !busy && let Some(keys) = &keys {
                    busy = match msg.wParam as i32 {
                        keys::WINDOW => send
                            .send(Request::Window(Target::from(keys.target(msg.lParam))))
                            .is_ok(),
                        keys::REGION => select(&send, &mut tray),
                        _ => false,
                    };
                }
            }
            // A nested menu loop could otherwise consume the worker's completion message.
            tray::EVENT if !busy && matches!(msg.lParam as u32, WM_RBUTTONUP | WM_LBUTTONUP) => {
                remember(unsafe { GetForegroundWindow() });
                let target = Target::from(PREVIOUS.load(Ordering::Relaxed) as HWND);
                match tray.menu(last.is_some()) {
                    tray::REGION => busy = select(&send, &mut tray),
                    tray::WINDOW => busy = send.send(Request::Window(target)).is_ok(),
                    tray::SAVE if let Some(bytes) = &last => {
                        if let Err(err) = output::save(hwnd, bytes) {
                            tray.error(err);
                        }
                    }
                    tray::EXIT => break,
                    _ => {}
                }
            }
            FINISHED => {
                if let Ok(result) = receive.try_recv() {
                    busy = false;
                    match result.and_then(|data| output::copy(hwnd, data).map_err(String::from)) {
                        Ok(bytes) => last = Some(bytes),
                        Err(err) => {
                            eprintln!("{err}");
                            tray.error(&err);
                        }
                    }
                }
            }
            _ => unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
    }
    unsafe {
        UnhookWinEvent(watcher);
    }
    Ok(())
}

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mutex = CreateMutexW(null(), 0, w!("Local\\PhoenixPrint.Instance"));
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let class = WNDCLASSW {
            hInstance: GetModuleHandleW(null()),
            lpszClassName: w!("PhoenixPrint.Owner"),
            lpfnWndProc: Some(owner_proc),
            ..Default::default()
        };
        RegisterClassW(&class);
        TASKBAR.store(
            RegisterWindowMessageW(w!("TaskbarCreated")),
            Ordering::Relaxed,
        );
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("Phoenix Print"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            class.hInstance,
            null(),
        );
        if hwnd.is_null() || run(hwnd).is_err() {
            MessageBoxW(
                null_mut(),
                w!("Não foi possível iniciar o Phoenix Print na bandeja."),
                w!("Phoenix Print"),
                MB_ICONERROR,
            );
        }
        DestroyWindow(hwnd);
        CloseHandle(mutex);
    }
}
