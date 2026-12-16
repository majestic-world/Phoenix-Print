use phoenix_print::Frame;
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{ErrorKind, Write},
    mem::{forget, size_of},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr, thread,
    time::Duration,
};
use windows::core::PWSTR;
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            Com::CoTaskMemFree,
            DataExchange::*,
            Memory::*,
            Ole::{CF_DIBV5, CF_UNICODETEXT},
            SystemInformation::GetLocalTime,
        },
        UI::{
            Controls::Dialogs::*,
            Shell::{FOLDERID_Screenshots, KF_FLAG_CREATE, SHGetKnownFolderPath},
        },
    },
    core::w,
};

pub type Failure = &'static str;
struct ClipboardBlock(HGLOBAL);
impl ClipboardBlock {
    fn new(len: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self, Failure> {
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, len);
            if handle.is_null() {
                return Err("Memória insuficiente para copiar o conteúdo.");
            }
            let block = Self(handle);
            let ptr = GlobalLock(handle);
            if ptr.is_null() {
                return Err("Não foi possível preparar o conteúdo para copiar.");
            }
            fill(std::slice::from_raw_parts_mut(ptr.cast(), len));
            GlobalUnlock(handle);
            Ok(block)
        }
    }
    fn publish(self, format: u32) -> Result<(), Failure> {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return Err("Não foi possível copiar o conteúdo. Tente novamente.");
        }
        forget(self); // Clipboard owns the movable block after a successful transfer.
        Ok(())
    }
}
impl Drop for ClipboardBlock {
    fn drop(&mut self) {
        unsafe {
            GlobalFree(self.0);
        }
    }
}

fn dib(image: &Frame) -> Result<ClipboardBlock, Failure> {
    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: image.width as i32,
        bV5Height: -(image.height as i32),
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: size_of_val(image.pixels()) as u32,
        bV5RedMask: 0xff0000,
        bV5GreenMask: 0xff00,
        bV5BlueMask: 0xff,
        bV5AlphaMask: 0xff000000,
        bV5CSType: 0x73524742, // LCS_sRGB
        ..Default::default()
    };
    ClipboardBlock::new(
        header.bV5Size as usize + size_of_val(image.pixels()),
        |buf| {
            let (head, data) = buf.split_at_mut(size_of::<BITMAPV5HEADER>());
            unsafe {
                ptr::write_unaligned(head.as_mut_ptr().cast(), header);
            }
            for (out, &[r, g, b, a]) in data.as_chunks_mut::<4>().0.iter_mut().zip(image.pixels()) {
                *out = [b, g, r, a];
            }
        },
    )
}

pub fn copy(owner: HWND, image: &Frame, png: &[u8]) -> Result<(), Failure> {
    let encoded = ClipboardBlock::new(png.len(), |buf| buf.copy_from_slice(png))?;
    let bitmap = dib(image)?;
    let format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if format == 0 {
        return Err("Formato PNG indisponível.");
    }
    with_clipboard(owner, || {
        encoded
            .publish(format)
            .and_then(|_| bitmap.publish(CF_DIBV5 as u32))
    })
}

pub fn copy_text(owner: HWND, text: &[u16]) -> Result<(), Failure> {
    let block = ClipboardBlock::new(size_of_val(text) + size_of::<u16>(), |buf| {
        let (units, _) = buf.as_chunks_mut::<2>();
        let (end, content) = units.split_last_mut().unwrap();
        for (dst, &unit) in content.iter_mut().zip(text) {
            *dst = unit.to_le_bytes();
        }
        *end = [0; 2];
    })?;
    with_clipboard(owner, || block.publish(CF_UNICODETEXT as u32))
}

fn with_clipboard(owner: HWND, write: impl FnOnce() -> Result<(), Failure>) -> Result<(), Failure> {
    unsafe {
        for attempt in 0..6 {
            if OpenClipboard(owner) != 0 {
                let result = if EmptyClipboard() != 0 {
                    write()
                } else {
                    Err("Falha ao preparar a área de transferência.")
                };
                CloseClipboard();
                return result;
            }
            if attempt < 5 {
                thread::sleep(Duration::from_millis(8));
            }
        }
    }
    Err("Área de transferência ocupada. Tente novamente.")
}

fn screenshots_folder() -> Result<PathBuf, Failure> {
    unsafe {
        let mut path = ptr::null_mut();
        let hr = SHGetKnownFolderPath(
            &FOLDERID_Screenshots,
            KF_FLAG_CREATE as u32,
            ptr::null_mut(),
            &mut path,
        );
        let result = if hr < 0 {
            Err("Não foi possível abrir a pasta Capturas de Tela do Windows.")
        } else {
            Ok(PathBuf::from(OsString::from_wide(PWSTR(path).as_wide())))
        };
        CoTaskMemFree(path.cast());
        result
    }
}

pub fn autosave(png: &[u8]) -> Result<PathBuf, Failure> {
    const ERROR: &str = "Não foi possível salvar em Capturas de Tela. Use Salvar última captura pelo menu da bandeja.";
    let folder = screenshots_folder()?;
    let mut time = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut time) };
    let stamp = format!(
        "Captura de tela {:04}-{:02}-{:02} {:02}{:02}{:02}-{:03}",
        time.wYear,
        time.wMonth,
        time.wDay,
        time.wHour,
        time.wMinute,
        time.wSecond,
        time.wMilliseconds
    );
    let mut path = folder.join(format!("{stamp}.png"));
    let mut suffix = 1;
    let mut file = loop {
        match File::create_new(&path) {
            Ok(file) => break file,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                suffix += 1;
                path.set_file_name(format!("{stamp} ({suffix}).png"));
            }
            Err(_) => return Err(ERROR),
        }
    };
    if file.write_all(png).is_err() {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(ERROR);
    }
    Ok(path)
}

pub fn save(owner: HWND, bytes: &[u8]) -> Result<(), Failure> {
    let mut path = [0u16; 32768];
    for (out, c) in path.iter_mut().zip("Phoenix Print.png".encode_utf16()) {
        *out = c;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: w!("Imagem PNG\0*.png\0"),
        lpstrDefExt: w!("png"),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    unsafe {
        if GetSaveFileNameW(&mut dialog) == 0 {
            return if CommDlgExtendedError() == 0 {
                Ok(())
            } else {
                Err("Não foi possível abrir o diálogo de salvamento.")
            };
        }
    }
    let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    fs::write(OsString::from_wide(&path[..end]), bytes)
        .map_err(|_| "Não foi possível gravar o PNG. Confira a pasta e as permissões.")
}
