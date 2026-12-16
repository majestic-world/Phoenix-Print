use std::ptr::{null, without_provenance};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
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
pub const STARTUP: i32 = 5;
pub const PREVIEWS: i32 = 6;
pub const UPDATE: i32 = 7;

fn text<const N: usize>(field: &mut [u16; N], s: &str) {
    field.fill(0);
    for (c, u) in field[..N - 1].iter_mut().zip(s.encode_utf16()) {
        *c = u;
    }
}

// Load the closest native resolution from the executable's icon group.
// The caller owns this handle, so the tray and preview can use different sizes.
pub fn icon(size: i32) -> HICON {
    unsafe {
        LoadImageW(
            GetModuleHandleW(null()),
            without_provenance(1),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    }
}

pub struct Tray(NOTIFYICONDATAW);
impl Tray {
    pub fn new(hwnd: HWND) -> Option<Self> {
        let icon = icon(unsafe { GetSystemMetrics(SM_CXSMICON) });
        if icon.is_null() {
            return None;
        }
        let mut tray = Self(NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uCallbackMessage: EVENT,
            hIcon: icon,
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
    pub fn error(&mut self, message: &str) {
        self.notify(message, NIIF_WARNING);
    }
    pub fn info(&mut self, message: &str) {
        self.notify(message, NIIF_INFO);
    }
    fn notify(&mut self, message: &str, style: NOTIFY_ICON_INFOTIP_FLAGS) {
        self.0.uFlags = NIF_INFO;
        self.0.dwInfoFlags = style;
        text(&mut self.0.szInfoTitle, "Phoenix Print");
        text(&mut self.0.szInfo, message);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &self.0);
        }
    }
    pub fn menu(
        &self,
        has_image: bool,
        startup: Option<bool>,
        show_previews: bool,
        checking: bool,
    ) -> i32 {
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
            let flags = match startup {
                Some(true) => MF_CHECKED,
                Some(false) => MF_UNCHECKED,
                None => MF_GRAYED,
            };
            AppendMenuW(
                menu,
                MF_STRING | flags,
                STARTUP as usize,
                w!("&Iniciar com o Windows"),
            );
            AppendMenuW(
                menu,
                MF_STRING
                    | if show_previews {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                PREVIEWS as usize,
                w!("Mostrar &prévia após a captura"),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            if checking {
                AppendMenuW(
                    menu,
                    MF_GRAYED,
                    UPDATE as usize,
                    w!("Verificando atualizações…"),
                );
            } else {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    UPDATE as usize,
                    w!("Verificar &atualizações"),
                );
            }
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
