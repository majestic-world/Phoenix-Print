pub mod host;
use phoenix_print::{Frame, Rect, Shape, Surface};
use std::{mem::size_of, slice, sync::mpsc, time::Duration};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{E_FAIL, HWND as NativeWindow},
        Graphics::{Direct3D::D3D_DRIVER_TYPE_HARDWARE, Direct3D11::*, Dxgi::IDXGIDevice},
        System::WinRT::{
            Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop, RO_INIT_MULTITHREADED,
            RoInitialize, RoUninitialize,
        },
    },
    core::{Error, Interface, Result, factory},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};

#[derive(Clone, Copy)]
pub struct Target {
    id: isize,
    thread: u32,
    process: u32,
}

impl Target {
    pub fn from(hwnd: HWND) -> Option<Self> {
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut process) };
        (thread != 0 && process != std::process::id()).then_some(Self {
            id: hwnd as isize,
            thread,
            process,
        })
    }

    fn bounds(self) -> Result<Rect> {
        let hwnd = self.id as HWND;
        let mut affinity = 0;
        let mut rect = RECT::default();
        unsafe {
            if !matches!(Self::from(hwnd),Some(t) if t.process==self.process && t.thread==self.thread)
                || IsWindowVisible(hwnd) == 0
                || IsIconic(hwnd) != 0
                || hwnd == GetDesktopWindow()
                || (GetWindowDisplayAffinity(hwnd, &mut affinity) != 0 && affinity != 0)
                || DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS as _,
                    (&raw mut rect).cast(),
                    size_of::<RECT>() as u32,
                ) < 0
            {
                return Err(Error::new(E_FAIL, "Janela indisponível ou protegida."));
            }
        }
        Ok(Rect::new(rect.left, rect.top, rect.right, rect.bottom))
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

struct Capture {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    d3d: IDirect3DDevice,
    _apartment: Apartment,
}

impl Drop for Capture {
    fn drop(&mut self) {
        // Force deferred texture destruction before entering the long idle wait.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
        let _ = self.d3d.Close();
    }
}

impl Capture {
    pub fn new() -> Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        let _apartment = Apartment;
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let device = device.unwrap();
        let context = context.unwrap();
        let dxgi: IDXGIDevice = device.cast()?;
        let d3d = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        Ok(Self {
            device,
            context,
            d3d,
            _apartment,
        })
    }

    pub fn capture(&self, target: Target) -> Result<Frame> {
        let bounds = target.bounds()?;
        let factory = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let hwnd = target.id as HWND;
        let item: GraphicsCaptureItem = unsafe { factory.CreateForWindow(NativeWindow(hwnd))? };
        let Self {
            device,
            context,
            d3d,
            ..
        } = self;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            d3d,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            1,
            item.Size()?,
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        session.SetIsCursorCaptureEnabled(false)?;
        let (send, recv) = mpsc::sync_channel(1);
        let token = pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = send.try_send(());
            Ok(())
        }))?;
        session.StartCapture()?;
        let result = (|| {
            recv.recv_timeout(Duration::from_secs(1))
                .map_err(|_| Error::new(E_FAIL, "A janela não respondeu."))?;
            let frame = pool.TryGetNextFrame()?;
            let size = frame.ContentSize()?;
            let surface: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            let texture: ID3D11Texture2D = unsafe { surface.GetInterface()? };
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe {
                texture.GetDesc(&mut desc);
            }
            let source = Rect::new(0, 0, size.Width, size.Height);
            if bounds != target.bounds()?
                || desc.Width < size.Width as u32
                || desc.Height < size.Height as u32
            {
                return Err(Error::new(E_FAIL, "A janela mudou durante a captura."));
            }
            let mut outer = RECT::default();
            unsafe {
                GetWindowRect(hwnd, &mut outer);
            }
            let area = if source.width() == bounds.width() && source.height() == bounds.height() {
                source
            } else if outer.right - outer.left == size.Width
                && outer.bottom - outer.top == size.Height
            {
                Rect::new(
                    bounds.left - outer.left,
                    bounds.top - outer.top,
                    bounds.right - outer.left,
                    bounds.bottom - outer.top,
                )
            } else {
                return Err(Error::new(E_FAIL, "Dimensões da janela inconsistentes."));
            };
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            unsafe {
                device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            }
            let staging = staging.unwrap();
            let pixels = unsafe {
                context.CopyResource(&staging, &texture);
                context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                slice::from_raw_parts(
                    mapped.pData.cast::<u8>(),
                    mapped.RowPitch as usize * size.Height as usize,
                )
            };
            let image = read_window(
                hwnd,
                outer,
                bounds,
                Surface::new(pixels, mapped.RowPitch as usize, source),
                area,
            );
            unsafe {
                context.Unmap(&staging, 0);
            }
            frame.Close()?;
            image.ok_or_else(|| Error::new(E_FAIL, "Não foi possível isolar a janela."))
        })();
        let _ = pool.RemoveFrameArrived(token);
        let _ = session.Close();
        let _ = pool.Close();
        result
    }
}

fn read_window(
    hwnd: HWND,
    outer: RECT,
    bounds: Rect,
    surface: Surface<'_>,
    area: Rect,
) -> Option<Frame> {
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        if region.is_null() {
            return None;
        }
        let custom = GetWindowRgn(hwnd, region) > 0;
        let shape = if custom {
            Shape::Window
        } else {
            window_shape(hwnd)
        };
        let mut image = surface.crop(area, shape);
        if custom && let Some(frame) = &mut image {
            // Exclude only pixels outside the explicit region, in window-relative coordinates.
            let x0 = bounds.left - outer.left;
            let y0 = bounds.top - outer.top;
            let mut rect = RECT::default();
            if GetRgnBox(region, &mut rect) != SIMPLEREGION
                || rect.left > x0
                || rect.top > y0
                || rect.right < x0 + bounds.width()
                || rect.bottom < y0 + bounds.height()
            {
                for (i, pixel) in frame.pixels_mut().iter_mut().enumerate() {
                    if PtInRegion(
                        region,
                        x0 + i as i32 % bounds.width(),
                        y0 + i as i32 / bounds.width(),
                    ) == 0
                    {
                        *pixel = [0; 4];
                    }
                }
            }
        }
        DeleteObject(region);
        image.filter(Frame::is_visible)
    }
}

fn window_shape(hwnd: HWND) -> Shape {
    unsafe {
        let mut pref = DWMWCP_DEFAULT;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as _,
            (&raw mut pref).cast(),
            size_of_val(&pref) as u32,
        );
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED != 0
            || IsZoomed(hwnd) != 0
            || IsWindowArranged(hwnd) != 0
            || pref == DWMWCP_DONOTROUND
            || (pref == DWMWCP_DEFAULT
                && (style & WS_CAPTION != WS_CAPTION || style & WS_THICKFRAME == 0))
        {
            return Shape::Window;
        }
        Shape::Rounded {
            dip: if pref == DWMWCP_ROUNDSMALL { 4 } else { 8 },
            dpi: GetDpiForWindow(hwnd),
        }
    }
}
