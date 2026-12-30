use super::*;
use glow_pixels::texels;
use ui::ntp::power_up::HALO_INSET;

fn request() -> PowerUpRequest {
    PowerUpRequest {
        key: "rays".into(),
        page: [1200.0, 800.0],
        halo: [274.0, 330.0, 652.0, 112.0],
        palette: vec![[0.9, 0.2, 0.1, 1.0], [0.1, 0.4, 0.9, 1.0]],
        dark: true,
        corner_radius: 22.0,
        speed: 1.0,
        origin: 0.5,
    }
}

#[test]
fn the_page_blends_stops_in_oklab_and_follows_the_origin() {
    let mut request = request();
    request.origin = 0.35;
    request.palette = vec![[0.0, 0.0, 0.0, 1.0], [1.0; 4]];
    let render = |r: &PowerUpRequest| {
        let (w, h, pixels) = metal::page_through_core_animation(
            r,
            0.3,
            objc2_metal::MTLPixelFormat::RGBA32Float,
            PAGE_SCALE,
        )
        .expect("the floating point wash renders");
        for p in &pixels {
            assert!(p.iter().all(|v| v.is_finite()));
            assert!(p[..3].iter().all(|&c| c >= 0.0 && c <= p[3] + 1e-5));
        }
        let at = |x: f32, y: f32| pixels[(y * h as f32) as usize * w + (x * w as f32) as usize];
        assert!(at(0.25, 0.5)[3] > at(0.75, 0.5)[3]);
        assert!((0.07..0.09).contains(&at(0.5, 0.45)[3]));
        let lightness = |p: [f32; 4]| oklab(p.map(|v| v / p[3]))[0];
        [at(0.5, 0.35), at(0.5, 0.46), at(0.5, 0.58)].map(lightness)
    };
    let forward = render(&request);
    request.palette.reverse();
    let backward = render(&request);
    assert!(forward[2] - forward[0] > 0.4 && backward[0] - backward[2] > 0.4);
    assert!((forward[1] + backward[1] - 1.0).abs() < 0.04);
}

#[test]
fn the_upper_bloom_is_wider_near_the_left_corner_during_the_sweep() {
    let image = metal::delivered_halo_image(&request(), 0.4).expect("halo renders");
    let (w, _, pixels) = texels(&image);
    let pad = (HALO_INSET * HALO_SCALE) as usize;
    let glow = |start: usize| {
        pixels
            .chunks_exact(w)
            .take(pad - 8)
            .skip(pad - 42)
            .flat_map(|row| &row[start..start + 100])
            .map(|p| p[3])
            .sum::<f32>()
    };
    let left = glow(w / 2 - 600);
    let right = glow(w / 2 + 500);
    assert!(right > 0.0 && left > 1.15 * right, "{left} vs {right}");
}

#[test]
fn the_halo_tapers_before_every_border_in_both_modes() {
    let mut request = request();
    let mut peaks = Vec::new();
    for dark in [false, true] {
        request.dark = dark;
        let image = metal::delivered_halo_image(&request, 0.6).expect("halo renders");
        let (w, h, pixels) = texels(&image);
        let pad = (HALO_INSET * HALO_SCALE) as usize;
        for (index, pixel) in pixels.iter().enumerate() {
            let (x, y) = (index % w, index / w);
            if x.min(w - 1 - x).min(y).min(h - 1 - y) < 4 {
                assert_eq!(*pixel, [0.0; 4], "border at {x},{y}");
            }
        }
        let at = |x: usize, y: usize| pixels[y * w + x];
        let rim = at(w / 2, pad - 1);
        let skirt = at(w / 2, pad - 12);
        assert!(rim[3] > 0.2 && skirt[3] > 0.0 && skirt[3] < rim[3] * 0.3);
        assert_eq!(at(w / 2, h - pad), [0.0; 4]);
        assert_eq!(at(pad, h / 2), [0.0; 4]);
        for (time, x, y) in [(0.225, w / 2, h - pad), (0.32, pad - 1, h / 2)] {
            let image = metal::delivered_halo_image(&request, time).expect("sweep renders");
            let (_, _, sweep) = texels(&image);
            assert!(sweep[y * w + x][3] > 0.35);
            assert_eq!(sweep[(pad - 1) * w + w / 2], [0.0; 4]);
        }
        peaks.push(rim[3]);
    }
    assert!(peaks[0] > peaks[1]);
}

#[test]
fn straight_alpha_preserves_constant_color_with_and_without_blur() {
    let mut request = request();
    request.palette = vec![[0.25, 0.5, 1.0, 0.8]];
    let page = metal::delivered_page_image(&request, 0.3).expect("blurred wash");
    let (_, _, pixels) = texels(&page);
    let peak = pixels.iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap();
    assert!((0.05..0.09).contains(&peak[3]));
    for (actual, expected) in peak[..3].iter().zip(request.palette[0]) {
        assert!((actual - expected).abs() < 0.05, "{peak:?}");
    }

    let halo = metal::delivered_halo_image(&request, 0.5).expect("unblurred halo");
    let (_, _, pixels) = texels(&halo);
    let rim = pixels.iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap();
    assert!((0.35..0.41).contains(&rim[3]));
    assert!((rim[0] - 0.65).abs() < 0.04 && (rim[1] - 0.9).abs() < 0.04);
    assert_eq!(rim[2], 1.0);
}
