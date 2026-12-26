use image::{ImageFormat, RgbaImage};

#[cfg_attr(target_os = "macos", path = "web_image/macos.rs")]
mod platform;

pub const MAX_SOURCE_SIDE: u32 = 4096;
pub const OVER_BUDGET: &str = "image_decode_over_budget";

pub fn thumbnail(bytes: &[u8], max_side: u32) -> Option<RgbaImage> {
    if bytes.is_empty() || max_side == 0 {
        return None;
    }
    let max_side = max_side.min(MAX_SOURCE_SIDE);
    if image::guess_format(bytes).ok() == Some(ImageFormat::Bmp) {
        return through_crate(bytes, max_side, ImageFormat::Bmp);
    }
    platform::thumbnail(bytes, max_side)
}

fn through_crate(bytes: &[u8], max_side: u32, format: ImageFormat) -> Option<RgbaImage> {
    let (width, height) = image::ImageReader::with_format(std::io::Cursor::new(bytes), format)
        .into_dimensions()
        .ok()?;
    if !fits_source(width, height) {
        return over_budget();
    }
    platform::check_frames(bytes, format, width, height)?;
    decode_bounded(bytes, max_side, format, width, height)
}

fn decode_bounded(
    bytes: &[u8],
    max_side: u32,
    format: ImageFormat,
    width: u32,
    height: u32,
) -> Option<RgbaImage> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(u64::from(width) * u64::from(height) * 8 + (1 << 20));
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let shown = if decoded.width() > max_side || decoded.height() > max_side {
        decoded.thumbnail(max_side, max_side)
    } else {
        decoded
    };
    Some(shown.to_rgba8())
}

fn over_budget() -> Option<RgbaImage> {
    ardia_telemetry::counts::count(OVER_BUDGET);
    None
}

fn fits_source(width: u32, height: u32) -> bool {
    width > 0 && height > 0 && width <= MAX_SOURCE_SIDE && height <= MAX_SOURCE_SIDE
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    pub(super) fn encoded(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            width,
            height,
            image::Rgba([200, 40, 10, 255]),
        ))
        .to_rgb8()
        .write_to(&mut out, format)
        .unwrap();
        out.into_inner()
    }

    #[test]
    fn a_web_image_becomes_a_thumbnail_no_larger_than_asked() {
        let small = thumbnail(&encoded(16, 8, image::ImageFormat::Png), 64).expect("decoded");
        assert_eq!(small.dimensions(), (16, 8));
        assert_eq!(small.get_pixel(3, 3).0[3], 255);
        let wide = thumbnail(&encoded(1000, 250, image::ImageFormat::Png), 64).expect("decoded");
        assert_eq!(wide.width().max(wide.height()), 64);
        let jpeg = thumbnail(&encoded(300, 300, image::ImageFormat::Jpeg), 32).expect("decoded");
        assert_eq!(jpeg.dimensions(), (32, 32));
        let bmp = thumbnail(&encoded(100, 50, image::ImageFormat::Bmp), 20).expect("decoded");
        assert_eq!(bmp.dimensions(), (20, 10));
    }

    #[test]
    fn a_web_image_past_the_source_budget_is_never_decoded() {
        let header_only = &encoded(8, 8, image::ImageFormat::Png)[..33];
        assert!(
            thumbnail(header_only, 64).is_none(),
            "an image whose header reads but whose pixels don't is refused, not a crash"
        );
        let mut garbled = encoded(64, 64, image::ImageFormat::Png);
        let end = garbled.len();
        for byte in &mut garbled[41..end - 12] {
            *byte = 0x5a;
        }
        assert!(thumbnail(&garbled, 64).is_none_or(|shown| shown.width() <= 64));
        assert!(thumbnail(b"GIF89a", 64).is_none());
        assert!(thumbnail(&[0, 0, 1, 0, 1, 0], 64).is_none());
        for format in [image::ImageFormat::Png, image::ImageFormat::WebP] {
            let huge = encoded(MAX_SOURCE_SIDE + 1, 1, format);
            assert!(thumbnail(&huge, 64).is_none());
        }
        assert!(thumbnail(b"not an image", 64).is_none());
        assert!(thumbnail(&[], 64).is_none());
    }
}
