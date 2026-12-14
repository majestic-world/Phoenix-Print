use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub const EVENT: u32 = WM_APP + 1;
pub const RESTORE: usize = 1;
pub const WINDOW: i32 = 1;
pub const SAVE: i32 = 2;
pub const EXIT: i32 = 3;
pub const REGION: i32 = 4;

fn text<const N: usize>(field: &mut [u16; N], s: &str) {
    field.fill(0);
    for (c, u) in field[..N - 1].iter_mut().zip(s.encode_utf16()) {
        *c = u;
    }
}

fn icon() -> HICON {
    let mut pixels = [0u32; 32 * 32];
    let mut mask = [0xffu8; 128];
    for y in 2usize..30 {
        for x in 2usize..30 {
            let dx = x.min(31 - x);
            let dy = y.min(31 - y);
            let frame = (dx < 5 && dy <= 11) || (dy < 5 && dx <= 11);
            let spark = dx + dy >= 24;
            if frame || spark {
                pixels[(31 - y) * 32 + x] = if frame { 0xffff713d } else { 0xffffbc58 };
                mask[(31 - y) * 4 + x / 8] &= !(0x80 >> (x % 8));
            }
        }
    }
    unsafe {
        CreateIcon(
            null_mut(),
            32,
            32,
            1,
            32,
            mask.as_ptr(),
            pixels.as_ptr().cast(),
        )
    }
}

pub struct Tray(NOTIFYICONDATAW);
impl Tray {
    pub fn new(hwnd: HWND) -> Option<Self> {
        let mut tray = Self(NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uCallbackMessage: EVENT,
            hIcon: icon(),
            ..Default::default()
        });
        text(&mut tray.0.szTip, "Phoenix Print");
        tray.add().then_some(tray)
    }
    pub fn add(&mut self) -> bool {
        self.0.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        unsafe { Shell_NotifyIconW(NIM_ADD, &self.0) != 0 }
    }
    pub fn restore(&mut self) {
        if self.add() || unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.0) != 0 } {
            unsafe {
                KillTimer(self.0.hWnd, RESTORE);
            }
        }
    }
    pub fn error(&mut self, error: &str) {
        self.0.uFlags = NIF_INFO;
        self.0.dwInfoFlags = NIIF_WARNING;
        text(&mut self.0.szInfoTitle, "Phoenix Print");
        text(&mut self.0.szInfo, error);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &self.0);
        }
    }
    pub fn icon(&self) -> HICON {
        self.0.hIcon
    }
    pub fn menu(&self, has_image: bool) -> i32 {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return 0;
            }
            AppendMenuW(
                menu,
                MF_STRING,
                REGION as usize,
                w!("Capturar &região\tPrtSc"),
            );
            AppendMenuW(
                menu,
                MF_STRING,
                WINDOW as usize,
                w!("Capturar &janela\tAlt + PrtSc"),
            );
            AppendMenuW(
                menu,
                if has_image { MF_STRING } else { MF_GRAYED },
                SAVE as usize,
                w!("&Salvar última captura…"),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, EXIT as usize, w!("Sai&r"));
            let mut cursor = POINT::default();
            GetCursorPos(&mut cursor);
            SetForegroundWindow(self.0.hWnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                cursor.x,
                cursor.y,
                0,
                self.0.hWnd,
                null(),
            );
            PostMessageW(self.0.hWnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
            cmd
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.0);
            DestroyIcon(self.0.hIcon);
        }
    }
}
