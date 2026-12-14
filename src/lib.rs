//! Physical pixels throughout. Rectangles use exclusive right/bottom coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(self) -> i32 {
        self.right - self.left
    }
    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub fn selection(self, (x, y): (i32, i32), (u, v): (i32, i32)) -> Option<Self> {
        let rect = Self::new(
            x.min(u).max(self.left),
            y.min(v).max(self.top),
            x.max(u).min(self.right),
            y.max(v).min(self.bottom),
        );
        (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
    }
}

#[derive(Clone, Copy)]
pub enum Shape {
    Desktop,
    Window,
    Rounded { dip: u32, dpi: u32 },
}

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Frame {
    /// Read a top-down BGRX desktop or premultiplied BGRA window, skipping row padding.
    pub fn read(data: &[u8], pitch: usize, source: Rect, area: Rect, shape: Shape) -> Option<Self> {
        if source.selection((area.left, area.top), (area.right, area.bottom)) != Some(area)
            || pitch < source.width() as usize * 4
        {
            return None;
        }
        let width = area.width() as usize;
        let height = area.height() as usize;
        let offset = (area.left - source.left) as usize * 4;
        let first = (area.top - source.top) as usize;
        let mut rgba = Vec::with_capacity(width * height * 4);
        for y in first..first + height {
            let start = y * pitch + offset;
            for &[b, g, r, a] in data.get(start..start + width * 4)?.as_chunks::<4>().0 {
                let color = match a {
                    _ if matches!(shape, Shape::Desktop) => [r, g, b, 255],
                    255 => [r, g, b, 255],
                    0 => [0; 4],
                    _ => {
                        let straight =
                            |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                        [straight(r), straight(g), straight(b), a]
                    }
                };
                rgba.extend_from_slice(&color);
            }
        }
        let mut frame = Self {
            width: width as u32,
            height: height as u32,
            rgba,
        };
        if let Shape::Rounded { dip, dpi } = shape {
            frame.round_corners(dip as f32 * dpi as f32 / 96.0);
        }
        Some(frame)
    }

    fn round_corners(&mut self, radius: f32) {
        let w = self.width as usize;
        let h = self.height as usize;
        let radius = radius.min((w.min(h) / 2) as f32);
        let size = radius.ceil() as usize;
        for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
            let index = |x: usize, y: usize| {
                let col = if right { w - 1 - x } else { x };
                let row = if bottom { h - 1 - y } else { y };
                (row * w + col) * 4
            };
            // Preserve native cutouts. DWM can also leave a faint shadow outside
            // the curve: intersect its coverage instead of multiplying alpha twice.
            if self.rgba[index(0, 0) + 3] == 0 {
                continue;
            }
            for y in 0..size {
                for x in 0..size {
                    let dx = radius - x as f32 - 0.5;
                    let dy = radius - y as f32 - 0.5;
                    let coverage = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
                    let i = index(x, y);
                    if coverage == 0.0 {
                        self.rgba[i..i + 4].fill(0);
                    } else {
                        self.rgba[i + 3] = self.rgba[i + 3].min((coverage * 255.0).round() as u8);
                    }
                }
            }
        }
    }

    pub fn png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_compression(png::Compression::Fastest);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.rgba)?;
        writer.finish()?;
        Ok(bytes)
    }
}
