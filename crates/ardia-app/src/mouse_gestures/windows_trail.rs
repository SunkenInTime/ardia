use std::cell::RefCell;
use std::ptr::{null, null_mut};

use serde_json::{Value, json};
use windows::Win32::Foundation::RECT as Bounds;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LINE_JOIN_ROUND, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
    ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC as DrawingHdc;
use windows::core::{Error, Result, w};
use windows_numerics::Vector2;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::DwmGetColorizationColor;
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, SelectObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GA_ROOT, GetAncestor, GetWindowRect, SW_SHOWNOACTIVATE,
    ShowWindow, ULW_ALPHA, UPDATELAYEREDWINDOWINFO, UpdateLayeredWindowIndirect, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::mouse_gestures::Point;

const LINE_WIDTH: f32 = 4.0;
const BADGE_RADIUS: f32 = 8.0;
const BADGE_PAD: [f32; 2] = [14.0, 7.0];
const LABEL_SIZE: f32 = 15.0;
const SYSTEM_BLUE: u32 = 0x0000_78D4;

struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
}

impl Canvas {
    fn new(size: SIZE) -> Result<Canvas> {
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let bitmap =
                CreateDIBSection(dc, &header, DIB_RGB_COLORS, &mut null_mut(), null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return Err(Error::from_thread());
            }
            SelectObject(dc, bitmap);
            Ok(Canvas { dc, bitmap })
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }
}

struct Overlay(HWND);

impl Overlay {
    fn over(page: HWND, place: &RECT) -> Result<Overlay> {
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows_sys::w!("STATIC"),
                null(),
                WS_POPUP,
                place.left,
                place.top,
                place.right - place.left,
                place.bottom - place.top,
                GetAncestor(page, GA_ROOT),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if window.is_null() {
            return Err(Error::from_thread());
        }
        Ok(Overlay(window))
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

struct Badge {
    shape: D2D_RECT_F,
    text: IDWriteTextLayout,
}

struct Trail {
    window: Overlay,
    canvas: Canvas,
    factory: ID2D1Factory,
    target: ID2D1DCRenderTarget,
    round: ID2D1StrokeStyle,
    place: RECT,
    scale: f32,
    title: Option<&'static str>,
    badge: Option<Badge>,
    drawn: usize,
}

thread_local! {
    static TRAIL: RefCell<Option<Trail>> = const { RefCell::new(None) };
}

fn accent() -> D2D1_COLOR_F {
    let (mut color, mut opaque) = (0, 0);
    if unsafe { DwmGetColorizationColor(&mut color, &mut opaque) } < 0 {
        color = SYSTEM_BLUE;
    }
    let channel = |shift: u32| (color >> shift & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a: 0.9,
    }
}

fn gray(level: f32, a: f32) -> D2D1_COLOR_F {
    let [r, g, b] = [level; 3];
    D2D1_COLOR_F { r, g, b, a }
}

fn badge(title: &str, room: [f32; 2]) -> Result<Badge> {
    let title: Vec<u16> = ardia_ui::i18n::tr(title).encode_utf16().collect();
    let mut size = DWRITE_TEXT_METRICS::default();
    let text = unsafe {
        let fonts: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let format = fonts.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            LABEL_SIZE,
            w!(""),
        )?;
        let text = fonts.CreateTextLayout(&title, &format, room[0], room[1])?;
        text.GetMetrics(&mut size)?;
        text
    };
    let half = [
        size.width / 2.0 + BADGE_PAD[0],
        size.height / 2.0 + BADGE_PAD[1],
    ];
    let shape = D2D_RECT_F {
        left: room[0] / 2.0 - half[0],
        top: room[1] / 2.0 - half[1],
        right: room[0] / 2.0 + half[0],
        bottom: room[1] / 2.0 + half[1],
    };
    Ok(Badge { shape, text })
}

impl Trail {
    fn over(page: HWND, scale: f64) -> Result<Trail> {
        let mut place = RECT::default();
        unsafe { GetWindowRect(page, &mut place) };
        let canvas = Canvas::new(SIZE {
            cx: place.right - place.left,
            cy: place.bottom - place.top,
        })?;
        let dpi = 96.0 * scale as f32;
        let looks = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            ..Default::default()
        };
        let round = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&looks)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Trail {
                window: Overlay::over(page, &place)?,
                canvas,
                round: factory.CreateStrokeStyle(&round, None)?,
                factory,
                target,
                place,
                scale: scale as f32,
                title: None,
                badge: None,
                drawn: 0,
            })
        }
    }

    fn size(&self) -> SIZE {
        SIZE {
            cx: self.place.right - self.place.left,
            cy: self.place.bottom - self.place.top,
        }
    }

    fn changed(&self, line: &[Vector2]) -> RECT {
        let size = self.size();
        let mut area = RECT {
            left: size.cx,
            top: size.cy,
            right: 0,
            bottom: 0,
        };
        for point in line {
            let near = |at: f32| ((at - LINE_WIDTH) * self.scale).floor() as i32;
            let far = |at: f32| ((at + LINE_WIDTH) * self.scale).ceil() as i32;
            area.left = area.left.min(near(point.X)).max(0);
            area.top = area.top.min(near(point.Y)).max(0);
            area.right = area.right.max(far(point.X)).min(size.cx);
            area.bottom = area.bottom.max(far(point.Y)).min(size.cy);
        }
        area
    }

    fn draw(&mut self, points: &[Point], title: Option<&'static str>) -> Result<()> {
        let line: Vec<Vector2> = points
            .iter()
            .map(|point| Vector2 {
                X: point.x as f32,
                Y: -point.y as f32,
            })
            .collect();
        let size = self.size();
        let mut area = self.changed(&line[self.drawn.saturating_sub(1).min(line.len())..]);
        if self.drawn == 0 || self.title != title {
            let room = [size.cx as f32 / self.scale, size.cy as f32 / self.scale];
            self.badge = title.map(|title| badge(title, room)).transpose()?;
            self.title = title;
            area = RECT {
                left: 0,
                top: 0,
                right: size.cx,
                bottom: size.cy,
            };
        }
        self.drawn = line.len();
        if area.left >= area.right || area.top >= area.bottom {
            return Ok(());
        }
        self.paint(&line, &area)?;
        self.show(&area)
    }

    fn paint(&self, line: &[Vector2], area: &RECT) -> Result<()> {
        let size = self.size();
        let whole = Bounds {
            left: 0,
            top: 0,
            right: size.cx,
            bottom: size.cy,
        };
        let clip = D2D_RECT_F {
            left: area.left as f32 / self.scale,
            top: area.top as f32 / self.scale,
            right: area.right as f32 / self.scale,
            bottom: area.bottom as f32 / self.scale,
        };
        let target = &self.target;
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(line[0], D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLines(&line[1..]);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            target.BindDC(DrawingHdc(self.canvas.dc), &whole)?;
            let stroke = target.CreateSolidColorBrush(&accent(), None)?;
            let shade = target.CreateSolidColorBrush(&gray(0.0, 0.72), None)?;
            let white = target.CreateSolidColorBrush(&gray(1.0, 1.0), None)?;
            target.BeginDraw();
            target.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            target.Clear(Some(&gray(0.0, 0.0)));
            target.DrawGeometry(&path, &stroke, LINE_WIDTH, &self.round);
            if let Some(Badge { shape, text }) = &self.badge {
                let rounded = D2D1_ROUNDED_RECT {
                    rect: *shape,
                    radiusX: BADGE_RADIUS,
                    radiusY: BADGE_RADIUS,
                };
                let at = Vector2 {
                    X: shape.left + BADGE_PAD[0],
                    Y: shape.top + BADGE_PAD[1],
                };
                target.FillRoundedRectangle(&rounded, &shade);
                target.DrawTextLayout(at, text, &white, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            target.PopAxisAlignedClip();
            target.EndDraw(None, None)
        }
    }

    fn show(&self, area: &RECT) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let corner = POINT {
            x: self.place.left,
            y: self.place.top,
        };
        let update = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: null_mut(),
            pptDst: &corner,
            psize: &self.size(),
            hdcSrc: self.canvas.dc,
            pptSrc: &POINT::default(),
            crKey: 0,
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: area,
        };
        unsafe {
            if UpdateLayeredWindowIndirect(self.window.0, &update) == 0 {
                return Err(Error::from_thread());
            }
            ShowWindow(self.window.0, SW_SHOWNOACTIVATE);
        }
        Ok(())
    }
}

pub(super) fn draw(page: HWND, scale: f64, points: &[Point], title: Option<&'static str>) {
    let drawn = TRAIL.take().map_or_else(|| Trail::over(page, scale), Ok);
    match drawn.and_then(|mut trail| trail.draw(points, title).map(|()| trail)) {
        Ok(trail) => TRAIL.set(Some(trail)),
        Err(problem) => log::debug!("a mouse gesture's line couldn't be drawn: {problem}"),
    }
}

pub(super) fn close() {
    drop(TRAIL.take());
}

pub(crate) fn trail_report() -> Value {
    TRAIL.with_borrow(|trail| {
        trail.as_ref().map_or(
            Value::Null,
            |trail| json!({ "title": trail.title, "points": trail.drawn }),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{BITMAP, GdiFlush, GetObjectW};

    const PLACE: RECT = RECT {
        left: -9000,
        top: -9000,
        right: -8400,
        bottom: -8550,
    };

    fn pixels(trail: &Trail) -> Vec<u32> {
        let mut bitmap = BITMAP::default();
        unsafe {
            GdiFlush();
            let size = size_of::<BITMAP>() as i32;
            GetObjectW(trail.canvas.bitmap, size, (&raw mut bitmap).cast());
            let count = (bitmap.bmWidth * bitmap.bmHeight) as usize;
            std::slice::from_raw_parts(bitmap.bmBits.cast(), count).to_vec()
        }
    }

    #[test]
    fn a_gesture_shows_its_line_and_its_command_until_the_command_changes() {
        for scale in [1.0, 1.5] {
            let page = Overlay::over(null_mut(), &PLACE).unwrap();
            let mut trail = Trail::over(page.0, scale).unwrap();
            let alpha = |trail: &Trail, x: f64, y: f64| {
                let at = (y * scale) as usize * 600 + (x * scale) as usize;
                pixels(trail)[at] >> 24
            };
            let mut points = vec![Point::new(300.0, -40.0), Point::new(200.0, -40.0)];
            trail.draw(&points, None).unwrap();
            assert!(alpha(&trail, 250.0, 40.0) > 200, "the line");
            assert_eq!(alpha(&trail, 250.0, 50.0), 0, "beside the line");

            points.push(Point::new(100.0, -40.0));
            trail.draw(&points, Some("Back")).unwrap();
            let badge = trail.badge.as_ref().unwrap().shape;
            let middle = f64::from(badge.top + badge.bottom) / 2.0;
            assert!(alpha(&trail, f64::from(badge.left) + 4.0, middle) > 150);
            let white = pixels(&trail)
                .iter()
                .filter(|&&one| one == u32::MAX)
                .count();
            assert!(white > 20, "the name is written in white");

            points.push(Point::new(100.0, -80.0));
            trail.draw(&points, Some("Back")).unwrap();
            assert!(alpha(&trail, 100.0, 60.0) > 200, "the line goes on");
            assert!(alpha(&trail, 250.0, 40.0) > 200, "the start is still there");

            trail.draw(&points, None).unwrap();
            assert_eq!(alpha(&trail, f64::from(badge.left) + 4.0, middle), 0);
            for pixel in pixels(&trail) {
                for shift in [16, 8, 0] {
                    assert!(pixel >> shift & 0xFF <= pixel >> 24, "premultiplied");
                }
            }
        }
    }
}
