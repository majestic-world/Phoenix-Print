use phoenix_print::{Frame, Rect, Shape, Surface};
use std::io::Cursor;

fn decoded(image: &Frame) -> Vec<u8> {
    let bytes = image.png().unwrap();
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (image.width, image.height));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    pixels
}

#[test]
fn physical_crop_crosses_origin_in_all_directions() {
    let desktop = Rect::new(-2, -1, 2, 1);
    let pixels = [0; 20]
        .into_iter()
        .chain([
            1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0, 10, 11, 12, 0, 0, 0, 0, 0,
        ])
        .collect::<Vec<u8>>();
    for (a, b) in [
        ((-1, 0), (1, 1)),
        ((1, 0), (-1, 1)),
        ((-1, 1), (1, 0)),
        ((1, 1), (-1, 0)),
    ] {
        let area = Rect::selection(desktop, a, b).unwrap();
        let image = Surface::new(&pixels, 20, desktop)
            .crop(area, Shape::Desktop)
            .unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(decoded(&image), [6, 5, 4, 255, 9, 8, 7, 255]);
    }
    assert!(Rect::selection(desktop, (1, 1), (1, 0)).is_none());
    assert!(Rect::selection(desktop, (0, 0), (1, 0)).is_none());
    let last = Rect::selection(desktop, (1, 0), (8, 8)).unwrap();
    assert_eq!(
        decoded(
            &Surface::new(&pixels, 20, desktop)
                .crop(last, Shape::Desktop)
                .unwrap()
        ),
        [12, 11, 10, 255]
    );
}

#[test]
fn preserve_native_alpha_and_black_without_dark_fringes() {
    let rect = Rect::new(0, 0, 4, 1);
    let pixels = [0, 0, 0, 255, 1, 2, 3, 0, 0, 32, 128, 128, 255, 0, 0, 255];
    let frame = Surface::new(&pixels, 16, rect)
        .crop(rect, Shape::Window)
        .unwrap();
    assert_eq!(
        decoded(&frame),
        [0, 0, 0, 255, 0, 0, 0, 0, 255, 64, 0, 128, 0, 0, 255, 255]
    );
}

#[test]
fn dwm_hints_do_not_trim_a_solid_square_window() {
    let bounds = Rect::new(0, 0, 32, 32);
    let data = [3, 2, 1, 255].repeat(1024);
    let image = Surface::new(&data, 128, bounds)
        .crop(bounds, Shape::Rounded { dip: 8, dpi: 96 })
        .unwrap();
    assert_eq!(decoded(&image), [1, 2, 3, 255].repeat(1024));
}

#[test]
fn translucent_corner_pixels_are_not_evidence_of_a_dwm_shadow() {
    let bounds = Rect::new(0, 0, 24, 24);
    for offsets in [&[0][..], &[0, 1, 24, 25][..]] {
        let mut source = [0, 0, 0, 255].repeat(24 * 24);
        for &i in offsets {
            source[i * 4..i * 4 + 4].copy_from_slice(&[32, 0, 128, 128]);
        }
        let frame = Surface::new(&source, 96, bounds)
            .crop(bounds, Shape::Rounded { dip: 8, dpi: 96 })
            .unwrap();
        let pixels = decoded(&frame);
        for &i in offsets {
            assert_eq!(&pixels[i * 4..i * 4 + 4], [255, 0, 64, 128]);
        }
    }
}

#[test]
fn drag_at_desktop_boundary_keeps_one_pixel_and_is_reversible() {
    let bounds = Rect::new(-100, 0, 500, 400);
    for (a, b, expected) in [
        ((498, 398), (499, 399), Rect::new(499, 399, 500, 400)),
        ((498, 5), (499, 6), Rect::new(499, 5, 500, 6)),
        ((-2, 398), (-1, 399), Rect::new(-2, 399, -1, 400)),
        ((-100, 0), (499, 399), bounds),
    ] {
        assert_eq!(bounds.drag(a, b), Some(expected));
        assert_eq!(bounds.drag(b, a), Some(expected));
    }
    assert!(bounds.drag((499, 399), (499, 399)).is_none());
}

#[test]
fn dense_bottom_shadow_follows_the_curve_without_clipping_the_border() {
    let bounds = Rect::new(0, 0, 32, 32);
    let mut data = [0, 0, 0, 255].repeat(32 * 32);
    // Alpha samples from the bottom of a restored Windows 11 window.
    let rows = [
        [92, 96, 100, 103, 116, 138, 153, 166, 173],
        [94, 98, 101, 132, 169, 212, 229, 246, 255],
        [95, 99, 146, 192, 242, 255, 255, 255, 255],
        [97, 129, 191, 255, 255, 255, 255, 255, 255],
        [108, 166, 242, 255, 255, 255, 255, 255, 255],
        [130, 209, 255, 255, 255, 255, 255, 255, 255],
        [143, 227, 255, 255, 255, 255, 255, 255, 255],
        [157, 245, 255, 255, 255, 255, 255, 255, 255],
        [163, 255, 255, 255, 255, 255, 255, 255, 255],
    ];
    let index = |x: usize, y: usize| ((31 - y) * 32 + x) * 4 + 3;
    for (y, row) in rows.iter().enumerate() {
        for (x, &alpha) in row.iter().enumerate() {
            data[index(x, y)] = alpha;
            data[index(31 - x, y)] = alpha;
        }
    }
    let frame = Surface::new(&data, 128, bounds)
        .crop(bounds, Shape::Rounded { dip: 8, dpi: 96 })
        .unwrap();
    let png = decoded(&frame);
    for x in [0usize, 31] {
        let alpha = |dx: usize, y| png[index(x.abs_diff(dx), y)];
        for (dx, dy) in [(0, 0), (3, 0), (0, 3), (1, 1), (2, 1), (1, 2)] {
            assert_eq!(alpha(dx, dy), 0);
        }
        assert!((1..116).contains(&alpha(4, 0)));
        assert!((1..108).contains(&alpha(0, 4)));
        assert_eq!((alpha(8, 0), alpha(0, 8), alpha(3, 3)), (173, 163, 255));
    }
}

#[test]
fn residual_corner_shadows_receive_a_dpi_scaled_curve() {
    let bounds = Rect::new(0, 0, 40, 40);
    let mut data = [20, 45, 200, 255].repeat(1600);
    for corner in [0, 1, 40, 39, 38, 79, 1560, 1561, 1520, 1599, 1598, 1559] {
        data[corner * 4..corner * 4 + 4].copy_from_slice(&[0, 0, 0, 15]);
    }
    for dpi in [96, 120, 144, 192] {
        let image = Surface::new(&data, 160, bounds)
            .crop(bounds, Shape::Rounded { dip: 8, dpi })
            .unwrap();
        let rgba = decoded(&image);
        assert_eq!((image.width, image.height), (40, 40));
        for i in [0, 39, 1560, 1599] {
            assert_eq!(rgba[i * 4 + 3], 0);
        }
        let row = &rgba[..160];
        assert!(
            row.as_chunks::<4>()
                .0
                .iter()
                .any(|p| (1..255).contains(&p[3]) && p[..3] == [200, 45, 20])
        );
        assert_eq!(&row[80..84], [200, 45, 20, 255]);
        if dpi == 96 {
            assert_eq!(row[8 * 4 + 3], 255);
        }
        if dpi == 192 {
            assert_eq!(row[8 * 4 + 3], 0);
        }
    }
    data[3] = 0;
    data[4..8].copy_from_slice(&[0, 0, 64, 64]);
    let image = Surface::new(&data, 160, bounds)
        .crop(bounds, Shape::Rounded { dip: 4, dpi: 96 })
        .unwrap();
    assert_eq!(&decoded(&image)[4..8], [255, 0, 0, 64]);
}
