use phoenix_print::Frame;
use std::{marker::PhantomData, ptr::null_mut, slice};
use windows::{
    Globalization::LanguageLayoutDirection,
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapBufferAccessMode, BitmapPixelFormat, SoftwareBitmap,
    },
    Media::Ocr::{OcrEngine, OcrLine, OcrResult},
    Win32::{
        Foundation::S_OK,
        System::WinRT::{
            IMemoryBufferByteAccess, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
        },
    },
    core::{HSTRING, Interface, Result},
};

const FAILED: &str = "Não foi possível extrair texto com o OCR do Windows. Tente novamente.";
const NO_LANGUAGE: &str =
    "Nenhum idioma de OCR instalado. Confira Configurações > Hora e idioma > Idioma e região.";
const NO_TEXT: &str = "Nenhum texto encontrado na região selecionada.";

// Keep the MTA alive from the first extraction until the worker exits. The
// Windows bindings cache factory pointers that outlive each individual call.
pub struct Recognizer(PhantomData<*mut ()>);
impl Recognizer {
    pub fn new() -> std::result::Result<Self, &'static str> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| FAILED)?;
        Ok(Self(PhantomData))
    }

    pub fn recognize(&self, frame: &Frame) -> std::result::Result<Vec<u16>, &'static str> {
        // WinRT returns a null engine when none of the profile's languages supports OCR.
        let engine = match OcrEngine::TryCreateFromUserProfileLanguages() {
            Ok(engine) => engine,
            Err(err) if err.code() == S_OK => {
                let languages = OcrEngine::AvailableRecognizerLanguages().map_err(|_| FAILED)?;
                if languages.Size().map_err(|_| FAILED)? == 0 {
                    return Err(NO_LANGUAGE);
                }
                OcrEngine::TryCreateFromLanguage(&languages.GetAt(0).map_err(|_| FAILED)?)
                    .map_err(|_| FAILED)?
            }
            Err(_) => return Err(FAILED),
        };
        let max = OcrEngine::MaxImageDimension().map_err(|_| FAILED)?;
        let bitmap = bitmap(frame, max).map_err(|_| FAILED)?;
        let result = engine
            .RecognizeAsync(&bitmap)
            .and_then(|job| job.join())
            .map_err(|_| FAILED)?;
        let text = recognized_text(&engine, &result).map_err(|_| FAILED)?;
        if text.is_empty() {
            Err(NO_TEXT)
        } else {
            Ok(text)
        }
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

fn recognized_text(engine: &OcrEngine, result: &OcrResult) -> Result<Vec<u16>> {
    let lines = result.Lines()?;
    let count = lines.Size()?;
    let direction = if count > 1 {
        engine.RecognizerLanguage()?.LayoutDirection()?
    } else {
        // No reordering is needed for a single fragment.
        return if count == 0 {
            Ok(Vec::new())
        } else {
            Ok(lines.GetAt(0)?.Text()?.to_vec())
        };
    };
    let horizontal = matches!(
        direction,
        LanguageLayoutDirection::Ltr | LanguageLayoutDirection::Rtl
    );
    let mut fragments = if horizontal {
        Vec::with_capacity(count as usize)
    } else {
        Vec::new()
    };
    let mut text = Vec::new();
    for i in 0..count {
        let line = lines.GetAt(i)?;
        let piece = line.Text()?;
        if !piece.is_empty() {
            if horizontal {
                fragments.push(Fragment::new(line, piece)?);
            } else {
                push_text(&mut text, &piece, false);
            }
        }
    }
    if horizontal {
        append_rows(
            &mut fragments,
            direction == LanguageLayoutDirection::Rtl,
            &mut text,
        );
    }
    Ok(text)
}

struct Fragment {
    text: HSTRING,
    left: f32,
    top: f32,
    bottom: f32,
}

impl Fragment {
    fn new(line: OcrLine, text: HSTRING) -> Result<Self> {
        let words = line.Words()?;
        let first = words.GetAt(0)?.BoundingRect()?;
        let mut fragment = Self {
            text,
            left: first.X,
            top: first.Y,
            bottom: first.Y + first.Height,
        };
        for i in 1..words.Size()? {
            let word = words.GetAt(i)?.BoundingRect()?;
            fragment.left = fragment.left.min(word.X);
            fragment.top = fragment.top.min(word.Y);
            fragment.bottom = fragment.bottom.max(word.Y + word.Height);
        }
        Ok(fragment)
    }

    fn center(&self) -> f32 {
        self.top.midpoint(self.bottom)
    }

    fn same_row(&self, other: &Self) -> bool {
        let overlap = self.bottom.min(other.bottom) - self.top.max(other.top);
        let shorter = (self.bottom - self.top).min(other.bottom - other.top);
        overlap > 0.0 && overlap >= shorter * 0.5
    }
}

fn append_rows(mut fragments: &mut [Fragment], rtl: bool, text: &mut Vec<u16>) {
    // OCR can return screen text in column order. Group by vertical overlap
    // with the first fragment of each row, so overlap cannot chain across rows.
    fragments.sort_unstable_by(|a, b| a.center().total_cmp(&b.center()));
    while let Some((first, rest)) = fragments.split_first() {
        let end = 1 + rest
            .iter()
            .take_while(|fragment| first.same_row(fragment))
            .count();
        let (row, rest) = fragments.split_at_mut(end);
        row.sort_unstable_by(|a, b| {
            if rtl {
                b.left.total_cmp(&a.left)
            } else {
                a.left.total_cmp(&b.left)
            }
        });
        for (i, fragment) in row.iter().enumerate() {
            push_text(text, &fragment.text, i != 0);
        }
        fragments = rest;
    }
}

fn push_text(text: &mut Vec<u16>, piece: &[u16], same_row: bool) {
    if !text.is_empty() {
        if same_row {
            text.push(b' ' as u16);
        } else {
            text.extend([b'\r' as u16, b'\n' as u16]);
        }
    }
    text.extend_from_slice(piece);
}

fn bitmap(frame: &Frame, max: u32) -> Result<SoftwareBitmap> {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let longest = w.max(h);
    let max = max as usize;
    let (width, height) = if longest <= max {
        (w, h)
    } else {
        ((w * max / longest).max(1), (h * max / longest).max(1))
    };
    let bitmap = SoftwareBitmap::CreateWithAlpha(
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
        BitmapAlphaMode::Ignore,
    )?;
    {
        let buffer = bitmap.LockBuffer(BitmapBufferAccessMode::Write)?;
        let plane = buffer.GetPlaneDescription(0)?;
        let reference = buffer.CreateReference()?;
        let access = reference.cast::<IMemoryBufferByteAccess>()?;
        let (mut data, mut len) = (null_mut(), 0);
        unsafe { access.GetBuffer(&mut data, &mut len)? };
        // The single BGRA plane stays locked and its backing memory valid until
        // the reference and buffer go out of scope, before recognition begins.
        let bytes = unsafe { slice::from_raw_parts_mut(data, len as usize) };
        let stride = plane.Stride as usize;
        let start = plane.StartIndex as usize;
        let pixels = frame.pixels();
        for y in 0..height {
            let offset = start + y * stride;
            let row = bytes[offset..offset + width * 4].as_chunks_mut::<4>().0;
            let sy = if height == h {
                y
            } else {
                (y * h + h / 2) / height
            };
            let source = &pixels[sy * w..][..w];
            if width == w {
                for (dst, &[r, g, b, a]) in row.iter_mut().zip(source) {
                    *dst = [b, g, r, a];
                }
            } else {
                // Sample pixel centers only when the crop exceeds the OS limit.
                for (x, dst) in row.iter_mut().enumerate() {
                    let [r, g, b, a] = source[(x * w + w / 2) / width];
                    *dst = [b, g, r, a];
                }
            }
        }
        reference.Close()?;
        buffer.Close()?;
    }
    Ok(bitmap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Completed, Request, worker};
    use phoenix_print::{Rect, Shape, Surface};
    use std::{sync::mpsc, thread, time::Duration};
    use windows_sys::{Win32::Graphics::Gdi::*, core::w};

    fn render(width: i32, lines: &[&str]) -> Frame {
        let height = 164;
        let bounds = Rect::new(0, 0, width, height);
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut data = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
            assert!(!bmp.is_null());
            let previous = SelectObject(dc, bmp);
            assert_ne!(PatBlt(dc, 0, 0, width, height, WHITENESS), 0);
            if !lines.is_empty() {
                let font = CreateFontW(
                    -52,
                    0,
                    0,
                    0,
                    FW_BOLD as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    ANTIALIASED_QUALITY as u32,
                    0,
                    w!("Segoe UI"),
                );
                let old_font = SelectObject(dc, font);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, 0);
                for (index, line) in lines.iter().enumerate() {
                    let text: Vec<_> = line.encode_utf16().collect();
                    assert_ne!(
                        TextOutW(
                            dc,
                            20,
                            8 + index as i32 * 77,
                            text.as_ptr(),
                            text.len() as i32
                        ),
                        0
                    );
                }
                SelectObject(dc, old_font);
                DeleteObject(font);
            }
            assert_ne!(GdiFlush(), 0);
            let stride = width as usize * 4;
            let frame = Surface::new(
                slice::from_raw_parts(data.cast(), stride * height as usize),
                stride,
                bounds,
            )
            .crop(bounds, Shape::Desktop)
            .unwrap();
            SelectObject(dc, previous);
            DeleteObject(bmp);
            DeleteDC(dc);
            frame
        }
    }

    #[test]
    fn reads_column_order_ocr_as_visual_rows() {
        let fragment = |text, left, top, bottom| Fragment {
            text: HSTRING::from(text),
            left,
            top,
            bottom,
        };
        let mut fragments = [
            fragment("Checking", 42.0, 50.0, 63.0),
            fragment("Checking", 42.0, 70.0, 83.0),
            fragment("Finished", 42.0, 90.0, 100.0),
            fragment("typenum v1.20.1", 116.0, 50.0, 60.0),
            fragment("itoa v1.0.19", 117.0, 71.0, 83.0),
            fragment("in 1s", 180.0, 88.0, 101.0),
        ];
        let mut text = Vec::new();
        append_rows(&mut fragments, false, &mut text);
        assert_eq!(
            String::from_utf16(&text).unwrap(),
            "Checking typenum v1.20.1\r\nChecking itoa v1.0.19\r\nFinished in 1s"
        );
    }

    #[test]
    fn orders_fragments_right_to_left_when_required() {
        let mut fragments = [
            Fragment {
                text: HSTRING::from("עולם"),
                left: 10.0,
                top: 1.0,
                bottom: 11.0,
            },
            Fragment {
                text: HSTRING::from("שלום"),
                left: 40.0,
                top: 1.0,
                bottom: 11.0,
            },
        ];
        let mut text = Vec::new();
        append_rows(&mut fragments, true, &mut text);
        assert_eq!(String::from_utf16(&text).unwrap(), "שלום עולם");
    }

    #[test]
    #[ignore = "requer um idioma de OCR instalado no Windows"]
    fn windows_ocr_worker_handles_consecutive_extractions() {
        let (send, requests) = mpsc::channel();
        let (results, receive) = mpsc::channel();
        let worker = thread::spawn(move || worker(0, requests, results));
        let extract = |width, lines: &[&str]| {
            send.send(Request::Text(render(width, lines))).unwrap();
            receive.recv_timeout(Duration::from_secs(5)).unwrap()
        };
        let assert_text = |width, lines: &[&str]| {
            let Completed::Text(text) = extract(width, lines).unwrap() else {
                panic!("O OCR retornou imagem em vez de texto");
            };
            assert_eq!(String::from_utf16(&text).unwrap(), lines.join("\r\n"));
        };
        assert_text(500, &["PHOENIX PRINT", "WINDOWS OCR"]);
        assert_text(500, &["SELECT REGION", "EXTRACT TEXT"]);

        let max = {
            let _runtime = Recognizer::new().unwrap();
            OcrEngine::MaxImageDimension().unwrap() as i32
        };
        assert_text(max + max / 4, &["PHOENIX PRINT", "WINDOWS OCR"]);
        assert_eq!(extract(500, &[]).err().as_deref(), Some(NO_TEXT));

        drop(send);
        worker.join().unwrap();
    }
}
