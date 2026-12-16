#![windows_subsystem = "windows"]

mod keys;
mod ocr;
mod output;
mod overlay;
mod preferences;
mod startup;
mod tray;
mod update;
mod window;

use overlay::{Mode, preview::Preview};
use phoenix_print::Frame;
use preferences::PREFERENCES;
use startup::STARTUP;
use std::sync::mpsc;
use std::{
    path::PathBuf,
    ptr::{null, null_mut},
    sync::atomic::{AtomicIsize, AtomicU32, Ordering},
    thread,
    time::Duration,
};
use window::Target;
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Dwm::DwmFlush,
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{Accessibility::*, HiDpi::*, WindowsAndMessaging::*},
    },
    core::w,
};

const SHOW_MENU: u32 = WM_APP + 3;
static TASKBAR: AtomicU32 = AtomicU32::new(0);
static PREVIOUS: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn owner_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        // Explorer may send this notification synchronously, bypassing GetMessage.
        // Return before entering TrackPopupMenu's modal loop.
        if msg == tray::EVENT {
            if matches!(
                l as u32 & 0xffff,
                WM_RBUTTONUP | WM_LBUTTONUP | WM_CONTEXTMENU
            ) {
                PostMessageW(hwnd, SHOW_MENU, 0, 0);
            }
            return 0;
        }
        if msg == WM_CLOSE {
            PostQuitMessage(0);
            return 0;
        }
        if msg != 0 && msg == TASKBAR.load(Ordering::Relaxed) {
            // A timer survives the nested menu/save loops until the tray is back.
            SetTimer(hwnd, tray::RESTORE, 250, None);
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
    overlay::foreground_changed(hwnd);
    remember(hwnd);
}

enum Request {
    Window(Option<Target>),
    Region(Frame),
    Text(Frame),
}

fn submit(
    action: keys::Action,
    send: &mpsc::Sender<Request>,
    tray: &mut tray::Tray,
    preview: &mut Option<Preview>,
) {
    // Wait for the compositor to remove the popup before freezing the desktop.
    if preview.take().is_some() && matches!(action, keys::Action::Region) {
        unsafe {
            DwmFlush();
        }
    }
    let request = match action {
        keys::Action::Window(target) => Some(Request::Window(target)),
        keys::Action::Region => match overlay::capture(tray) {
            Ok(selection) => selection.map(|(mode, frame)| match mode {
                Mode::Print => Request::Region(frame),
                Mode::Text => Request::Text(frame),
            }),
            Err(err) => {
                tray.error(err);
                None
            }
        },
    };
    if let Some(request) = request {
        if send.send(request).is_ok() {
            return;
        }
        tray.error("A captura foi interrompida. Reinicie o Phoenix Print.");
    }
    keys::finish();
}

struct Capture {
    frame: Frame,
    png: Vec<u8>,
    saved: Result<PathBuf, output::Failure>,
}

enum Completed {
    Image(Capture),
    Text(Vec<u16>),
}

fn worker(
    owner: isize,
    requests: mpsc::Receiver<Request>,
    results: mpsc::Sender<Result<Completed, String>>,
) {
    let mut graphics = None;
    let mut recognizer = None;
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
                Request::Text(frame) => {
                    let ocr = match &recognizer {
                        Some(ocr) => ocr,
                        None => recognizer.insert(ocr::Recognizer::new()?),
                    };
                    return Ok(Completed::Text(ocr.recognize(&frame)?));
                }
                Request::Window(target) => {
                    let target = target.ok_or("Nenhuma janela disponível.")?;
                    let device = match &mut graphics {
                        Some(device) => device,
                        None => {
                            graphics.insert(window::host::Host::start().map_err(|e| e.to_string())?)
                        }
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
            let saved = output::autosave(&png);
            Ok(Completed::Image(Capture { frame, png, saved }))
        })();
        if results.send(result).is_err() {
            break;
        }
        unsafe {
            PostMessageW(owner as HWND, WM_NULL, 0, 0);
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
    let mut last: Option<Vec<u8>> = None;
    let mut show_previews = PREFERENCES.show_previews().unwrap_or_else(|err| {
        tray.error(&format!(
            "Não foi possível ler a preferência de prévias: {err}"
        ));
        false
    });
    let mut preview: Option<Preview> = None;
    let mut update = None;
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        // WM_NULL only wakes an idle queue. If posting failed because the
        // queue was full, any pending message also drains the channels.
        if let Ok(result) = receive.try_recv() {
            match result {
                Ok(Completed::Image(Capture { frame, png, saved })) => {
                    let copied = output::copy(hwnd, &frame, &png);
                    last = Some(png);
                    // A visible preview must never block the next shortcut.
                    keys::finish();
                    match (saved, copied) {
                        (Err(_), Err(_)) => tray.error(
                            "Falha ao copiar e salvar o PNG. Use Salvar última captura pelo menu da bandeja.",
                        ),
                        (Err(err), _) | (_, Err(err)) => tray.error(err),
                        (Ok(path), Ok(())) if show_previews => {
                            preview = Preview::show(&frame, path);
                        }
                        (Ok(_), Ok(())) => {}
                    }
                }
                Ok(Completed::Text(text)) => {
                    match output::copy_text(hwnd, &text) {
                        Ok(()) => tray.info("Texto copiado para a área de transferência."),
                        Err(err) => tray.error(err),
                    }
                    keys::finish();
                }
                Err(err) => {
                    eprintln!("{err}");
                    tray.error(&err);
                    keys::finish();
                }
            }
        }
        if let Some(keys) = &keys
            && let Ok(action) = keys.actions.try_recv()
        {
            submit(action, &send, &mut tray, &mut preview);
        }
        if preview.as_ref().is_some_and(|p| p.hwnd == msg.hwnd)
            && matches!(
                msg.message,
                WM_TIMER | WM_LBUTTONUP | WM_RBUTTONUP | WM_CLOSE
            )
        {
            let popup = preview.take().unwrap();
            if msg.message == WM_LBUTTONUP
                && let Err(err) = popup.click(msg.pt)
            {
                tray.error(err);
            }
            continue;
        }
        match msg.message {
            WM_TIMER if msg.hwnd == hwnd && msg.wParam == tray::RESTORE => tray.restore(),
            SHOW_MENU if keys::begin() => {
                preview = None;
                remember(unsafe { GetForegroundWindow() });
                let target = Target::from(PREVIOUS.load(Ordering::Relaxed) as HWND);
                let startup = STARTUP.enabled().ok();
                let action =
                    match tray.menu(last.is_some(), startup, show_previews, update.is_some()) {
                        tray::WINDOW => Some(keys::Action::Window(target)),
                        tray::REGION => Some(keys::Action::Region),
                        tray::SAVE if let Some(bytes) = &last => {
                            if let Err(err) = output::save(hwnd, bytes) {
                                tray.error(err);
                            }
                            None
                        }
                        tray::STARTUP if let Some(enabled) = startup => {
                            if let Err(err) = STARTUP.set_enabled(!enabled) {
                                tray.error(&format!(
                                    "Não foi possível alterar a inicialização com o Windows: {err}"
                                ));
                            }
                            None
                        }
                        tray::PREVIEWS => {
                            match PREFERENCES.set_show_previews(!show_previews) {
                                Ok(()) => show_previews = !show_previews,
                                Err(err) => tray.error(&format!(
                                    "Não foi possível salvar a preferência de prévias: {err}"
                                )),
                            }
                            None
                        }
                        tray::UPDATE => {
                            update = Some(update::start(hwnd));
                            None
                        }
                        tray::EXIT => break,
                        _ => None,
                    };
                if let Some(action) = action {
                    submit(action, &send, &mut tray, &mut preview);
                } else {
                    keys::finish();
                }
            }
            _ => unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
        // A menu or selection loop may have consumed the worker's wake-up.
        // Wait for captures to finish before offering to close the app.
        if let Some(receiver) = &update
            && keys::begin()
        {
            if let Ok(result) = receiver.try_recv() {
                update = None;
                if update::present(hwnd, result) {
                    break;
                }
            }
            keys::finish();
        }
    }
    unsafe {
        UnhookWinEvent(watcher);
    }
    if let Some(keys) = keys {
        keys.stop();
    }
    Ok(())
}

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if window::host::is_worker() {
            if let Err(err) = window::host::serve() {
                eprintln!("{err}");
            }
            return;
        }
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
