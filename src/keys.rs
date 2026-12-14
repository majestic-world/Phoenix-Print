use crate::window::Target;
use std::{
    ptr::null_mut,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub const EVENT: u32 = WM_APP + 4;
pub enum Action {
    Region,
    Window(Option<Target>),
}

// A single resident instance owns one hook for the life of the process.
static INPUT: OnceLock<(isize, mpsc::SyncSender<Action>)> = OnceLock::new();
static BUSY: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);

pub fn begin() -> bool {
    !BUSY.swap(true, Ordering::AcqRel)
}
pub fn finish() {
    BUSY.store(false, Ordering::Release);
}

// Runs on a dedicated message thread. Suppress repeats and concurrent requests
// here, before they can sit in the queue behind Esc or a slow desktop snapshot.
unsafe extern "system" fn handler(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let event = &*(data as *const KBDLLHOOKSTRUCT);
            if event.vkCode == VK_SNAPSHOT as u32 {
                let release = event.flags & LLKHF_UP != 0;
                if HELD.load(Ordering::Relaxed) {
                    if release {
                        HELD.store(false, Ordering::Relaxed);
                    }
                    return 1;
                }
                if !release
                    && ![VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
                        .iter()
                        .any(|&key| GetAsyncKeyState(key as i32) < 0)
                    && let Some((owner, send)) = INPUT.get()
                {
                    if begin() {
                        let action = if event.flags & LLKHF_ALTDOWN != 0 {
                            Action::Window(Target::from(GetForegroundWindow()))
                        } else {
                            Action::Region
                        };
                        if send.try_send(action).is_err()
                            || PostMessageW(*owner as HWND, EVENT, 0, 0) == 0
                        {
                            finish();
                        }
                    }
                    HELD.store(true, Ordering::Relaxed);
                    return 1;
                }
            }
        }
        CallNextHookEx(null_mut(), code, kind, data)
    }
}

pub struct Keys {
    id: u32,
    worker: thread::JoinHandle<()>,
    pub actions: mpsc::Receiver<Action>,
}
impl Keys {
    pub fn install(owner: HWND) -> Option<Self> {
        // RegisterHotKey alone lost successive presses with another app in front.
        // A delayed WM_HOTKEY also cannot identify the original foreground HWND.
        let (send, actions) = mpsc::sync_channel(1);
        INPUT.set((owner as isize, send)).ok()?;
        let (tx, rx) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || unsafe {
            let mut msg = MSG::default();
            PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
            let hook = SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(handler),
                GetModuleHandleW(null_mut()),
                0,
            );
            if hook.is_null() {
                return;
            }
            if tx.send(GetCurrentThreadId()).is_ok() {
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&msg);
                }
            }
            UnhookWindowsHookEx(hook);
        });
        Some(Self {
            id: rx.recv().ok()?,
            worker,
            actions,
        })
    }
    pub fn stop(self) {
        unsafe {
            PostThreadMessageW(self.id, WM_QUIT, 0, 0);
        }
        let _ = self.worker.join();
    }
}
