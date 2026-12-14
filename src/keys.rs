use std::{
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc,
    },
    thread,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub const WINDOW: i32 = 1;
pub const REGION: i32 = 2;
static OWNER: AtomicIsize = AtomicIsize::new(0);
static HELD: AtomicBool = AtomicBool::new(false);

// Runs on the hook's private message thread. Never encode, capture or wait here.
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
                let modified = [VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
                    .iter()
                    .any(|&key| GetAsyncKeyState(key as i32) < 0);
                if !release && !modified {
                    let action = if event.flags & LLKHF_ALTDOWN != 0 {
                        WINDOW
                    } else {
                        REGION
                    };
                    let owner = OWNER.load(Ordering::Relaxed) as HWND;
                    if PostMessageW(
                        owner,
                        WM_HOTKEY,
                        action as usize,
                        GetForegroundWindow() as isize,
                    ) != 0
                    {
                        HELD.store(true, Ordering::Relaxed);
                        return 1;
                    }
                }
            }
        }
        CallNextHookEx(null_mut(), code, kind, data)
    }
}

pub struct Keys {
    owner: HWND,
    hook: Option<(u32, thread::JoinHandle<()>)>,
}
impl Keys {
    pub fn install(owner: HWND) -> Option<Self> {
        // Print Screen is a shell shortcut: even successful registrations can
        // lose subsequent presses while a different process owns the foreground.
        OWNER.store(owner as isize, Ordering::Relaxed);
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
        if let Ok(id) = rx.recv() {
            return Some(Self {
                owner,
                hook: Some((id, worker)),
            });
        }
        let _ = worker.join();
        unsafe {
            if RegisterHotKey(owner, WINDOW, MOD_NOREPEAT | MOD_ALT, VK_SNAPSHOT as u32) == 0 {
                return None;
            }
            if RegisterHotKey(owner, REGION, MOD_NOREPEAT, VK_SNAPSHOT as u32) == 0 {
                UnregisterHotKey(owner, WINDOW);
                return None;
            }
        }
        Some(Self { owner, hook: None })
    }

    pub fn target(&self, param: LPARAM) -> HWND {
        if self.hook.is_some() {
            param as HWND
        } else {
            unsafe { GetForegroundWindow() }
        }
    }
}
impl Drop for Keys {
    fn drop(&mut self) {
        unsafe {
            if let Some((id, worker)) = self.hook.take() {
                PostThreadMessageW(id, WM_QUIT, 0, 0);
                let _ = worker.join();
            } else {
                UnregisterHotKey(self.owner, WINDOW);
                UnregisterHotKey(self.owner, REGION);
            }
        }
    }
}
