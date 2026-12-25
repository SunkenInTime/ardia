use std::cell::RefCell;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::DwmGetColorizationColor;
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC, DeleteObject, FW_SEMIBOLD, GdiFlush,
    GetTextExtentPoint32W, HBITMAP, HDC, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT, TextOutW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GA_ROOT, GetAncestor, GetWindowRect, SW_SHOWNOACTIVATE,
    ShowWindow, ULW_ALPHA, UPDATELAYEREDWINDOWINFO, UpdateLayeredWindowIndirect, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::mouse_gestures::Point;

const LINE_WIDTH: f64 = 4.0;
const LINE_OPACITY: f64 = 0.9;
const BADGE_RADIUS: f64 = 8.0;
const BADGE_OPACITY: f64 = 0.72;
const BADGE_PAD: [f64; 2] = [14.0, 7.0];
const LABEL_SIZE: f64 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Area {
    fn within(self, size: [i32; 2]) -> Area {
        Area {
            left: self.left.clamp(0, size[0]),
            top: self.top.clamp(0, size[1]),
            right: self.right.clamp(0, size[0]),
            bottom: self.bottom.clamp(0, size[1]),
        }
    }

    fn and(self, other: Area) -> Area {
        Area {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
}

fn along_line(at: [f64; 2], from: [f64; 2], to: [f64; 2], radius: f64) -> f64 {
    let step = [to[0] - from[0], to[1] - from[1]];
    let length = step[0] * step[0] + step[1] * step[1];
    let along = if length > 0.0 {
        (((at[0] - from[0]) * step[0] + (at[1] - from[1]) * step[1]) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let away = (at[0] - from[0] - step[0] * along).hypot(at[1] - from[1] - step[1] * along);
    (radius + 0.5 - away).clamp(0.0, 1.0)
}

fn in_badge(at: [f64; 2], badge: Area, radius: f64) -> f64 {
    let half = [
        f64::from(badge.right - badge.left) / 2.0,
        f64::from(badge.bottom - badge.top) / 2.0,
    ];
    let middle = [
        f64::from(badge.left) + half[0],
        f64::from(badge.top) + half[1],
    ];
    let past = [0, 1].map(|axis| (at[axis] - middle[axis]).abs() - half[axis] + radius);
    let outside = past[0].max(0.0).hypot(past[1].max(0.0)) + past[0].max(past[1]).min(0.0);
    (radius + 0.5 - outside).clamp(0.0, 1.0)
}

fn blend(line: f64, badge: f64, label: f64, color: [u8; 3]) -> u32 {
    let line = line * LINE_OPACITY;
    let shade = badge * BADGE_OPACITY;
    let alpha = line + shade * (1.0 - line);
    let mixed = |channel: u8| {
        let below = f64::from(channel) / 255.0 * line * (1.0 - shade);
        below * (1.0 - label) + label
    };
    let alpha = alpha * (1.0 - label) + label;
    let byte = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    byte(alpha) << 24
        | byte(mixed(color[0])) << 16
        | byte(mixed(color[1])) << 8
        | byte(mixed(color[2]))
}

struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    pixels: *mut u32,
    size: [i32; 2],
}

impl Canvas {
    fn new(size: [i32; 2]) -> Option<Canvas> {
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size[0],
                biHeight: -size[1],
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = null_mut();
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateDIBSection(dc, &header, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bitmap.is_null() || pixels.is_null() {
                DeleteDC(dc);
                return None;
            }
            Some(Canvas {
                dc,
                bitmap,
                before: SelectObject(dc, bitmap),
                pixels: pixels.cast(),
                size,
            })
        }
    }

    fn row(&mut self, y: i32) -> &mut [u32] {
        assert!((0..self.size[1]).contains(&y));
        let width = self.size[0] as usize;
        unsafe { std::slice::from_raw_parts_mut(self.pixels.add(y as usize * width), width) }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.before);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

struct Label {
    text: &'static str,
    badge: Area,
    ink: Canvas,
    at: [i32; 2],
}

impl Label {
    fn new(text: &'static str, scale: f64, room: [i32; 2]) -> Option<Label> {
        let wide: Vec<u16> = ardia_ui::i18n::tr(text).encode_utf16().collect();
        let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        unsafe {
            let font = CreateFontW(
                -(LABEL_SIZE * scale).round() as i32,
                0,
                0,
                0,
                FW_SEMIBOLD as i32,
                0,
                0,
                0,
                u32::from(DEFAULT_CHARSET),
                u32::from(OUT_DEFAULT_PRECIS),
                u32::from(CLIP_DEFAULT_PRECIS),
                u32::from(ANTIALIASED_QUALITY),
                0,
                face.as_ptr(),
            );
            let measure = CreateCompatibleDC(null_mut());
            let before = SelectObject(measure, font);
            let mut extent = SIZE::default();
            GetTextExtentPoint32W(measure, wide.as_ptr(), wide.len() as i32, &mut extent);
            SelectObject(measure, before);
            DeleteDC(measure);
            let ink = Canvas::new([extent.cx.max(1), extent.cy.max(1)]);
            if let Some(ink) = &ink {
                let before = SelectObject(ink.dc, font);
                SetBkMode(ink.dc, TRANSPARENT as i32);
                SetTextColor(ink.dc, 0x00FF_FFFF);
                TextOutW(ink.dc, 0, 0, wide.as_ptr(), wide.len() as i32);
                GdiFlush();
                SelectObject(ink.dc, before);
            }
            DeleteObject(font);
            let ink = ink?;
            let pad = BADGE_PAD.map(|pad| (pad * scale).round() as i32);
            let size = [0, 1].map(|axis| ink.size[axis] + 2 * pad[axis]);
            let corner = [0, 1].map(|axis| (room[axis] - size[axis]) / 2);
            Some(Label {
                text,
                badge: Area {
                    left: corner[0],
                    top: corner[1],
                    right: corner[0] + size[0],
                    bottom: corner[1] + size[1],
                },
                ink,
                at: [corner[0] + pad[0], corner[1] + pad[1]],
            })
        }
    }

    fn ink_at(&mut self, x: i32, y: i32) -> f64 {
        let [x, y] = [x - self.at[0], y - self.at[1]];
        if (0..self.ink.size[0]).contains(&x) && (0..self.ink.size[1]).contains(&y) {
            f64::from(self.ink.row(y)[x as usize] >> 8 & 0xFF) / 255.0
        } else {
            0.0
        }
    }
}

struct Trail {
    window: HWND,
    canvas: Canvas,
    line: Vec<u8>,
    label: Option<Label>,
    drawn: usize,
    scale: f64,
    corner: POINT,
    color: [u8; 3],
}

thread_local! {
    static TRAIL: RefCell<Option<Trail>> = const { RefCell::new(None) };
}

fn accent() -> [u8; 3] {
    let (mut color, mut opaque) = (0_u32, 0);
    if unsafe { DwmGetColorizationColor(&mut color, &mut opaque) } < 0 {
        color = 0x0000_78D4;
    }
    [color >> 16, color >> 8, color].map(|channel| channel as u8)
}

impl Trail {
    fn over(page: HWND, scale: f64) -> Option<Trail> {
        let mut place = RECT::default();
        unsafe { GetWindowRect(page, &mut place) };
        let size = [place.right - place.left, place.bottom - place.top];
        if size[0] <= 0 || size[1] <= 0 {
            return None;
        }
        let canvas = Canvas::new(size)?;
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                null(),
                WS_POPUP,
                place.left,
                place.top,
                size[0],
                size[1],
                GetAncestor(page, GA_ROOT),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if window.is_null() {
            return None;
        }
        Some(Trail {
            window,
            canvas,
            line: vec![0; size[0] as usize * size[1] as usize],
            label: None,
            drawn: 0,
            scale,
            corner: POINT {
                x: place.left,
                y: place.top,
            },
            color: accent(),
        })
    }

    fn stroke(&mut self, from: [f64; 2], to: [f64; 2]) -> Area {
        let radius = LINE_WIDTH * self.scale / 2.0;
        let low = [0, 1].map(|axis| (from[axis].min(to[axis]) - radius - 1.0).floor() as i32);
        let high = [0, 1].map(|axis| (from[axis].max(to[axis]) + radius + 1.0).ceil() as i32);
        let area = Area {
            left: low[0],
            top: low[1],
            right: high[0],
            bottom: high[1],
        }
        .within(self.canvas.size);
        for y in area.top..area.bottom {
            let row = y as usize * self.canvas.size[0] as usize;
            for x in area.left..area.right {
                let at = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                let inked = (along_line(at, from, to, radius) * 255.0).round() as u8;
                let pixel = &mut self.line[row + x as usize];
                *pixel = (*pixel).max(inked);
            }
        }
        area
    }

    fn paint(&mut self, area: Area) {
        let area = area.within(self.canvas.size);
        let radius = BADGE_RADIUS * self.scale;
        for y in area.top..area.bottom {
            let row = y as usize * self.canvas.size[0] as usize;
            for x in area.left..area.right {
                let line = f64::from(self.line[row + x as usize]) / 255.0;
                let (badge, ink) = self.label.as_mut().map_or((0.0, 0.0), |label| {
                    let at = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                    (in_badge(at, label.badge, radius), label.ink_at(x, y))
                });
                self.canvas.row(y)[x as usize] = blend(line, badge, ink, self.color);
            }
        }
    }

    fn show(&self, changed: Area) {
        let size = SIZE {
            cx: self.canvas.size[0],
            cy: self.canvas.size[1],
        };
        let start = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let dirty = RECT {
            left: changed.left,
            top: changed.top,
            right: changed.right,
            bottom: changed.bottom,
        };
        let update = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: null_mut(),
            pptDst: &self.corner,
            psize: &size,
            hdcSrc: self.canvas.dc,
            pptSrc: &start,
            crKey: 0,
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: &dirty,
        };
        unsafe {
            UpdateLayeredWindowIndirect(self.window, &update);
            ShowWindow(self.window, SW_SHOWNOACTIVATE);
        }
    }

    fn draw(&mut self, points: &[Point], title: Option<&'static str>) {
        let place = |point: &Point| [point.x * self.scale, -point.y * self.scale];
        let placed: Vec<[f64; 2]> = points.iter().map(place).collect();
        let mut changed: Option<Area> = None;
        let mut note = |area: Area| {
            if !area.is_empty() {
                changed = Some(changed.map_or(area, |so_far| so_far.and(area)));
            }
        };
        for pair in placed[self.drawn.min(placed.len())..].windows(2) {
            note(self.stroke(pair[0], pair[1]));
        }
        self.drawn = placed.len().saturating_sub(1);
        if self.label.as_ref().map(|label| label.text) != title {
            if let Some(old) = self.label.take() {
                note(old.badge.within(self.canvas.size));
            }
            self.label = title.and_then(|title| Label::new(title, self.scale, self.canvas.size));
            if let Some(new) = &self.label {
                note(new.badge.within(self.canvas.size));
            }
        }
        if let Some(changed) = changed {
            self.paint(changed);
            self.show(changed);
        }
    }
}

impl Drop for Trail {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.window) };
    }
}

pub(super) fn draw(page: HWND, scale: f64, points: &[Point], title: Option<&'static str>) {
    let mut trail = TRAIL.take().or_else(|| Trail::over(page, scale));
    if let Some(trail) = &mut trail {
        trail.draw(points, title);
    }
    TRAIL.set(trail);
}

pub(super) fn close() {
    drop(TRAIL.take());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_full_in_its_middle_and_gone_beside_it() {
        let ([from, to], radius) = ([[10.0, 10.0], [50.0, 10.0]], 2.0);
        assert_eq!(along_line([30.0, 10.0], from, to, radius), 1.0);
        assert_eq!(along_line([30.0, 14.0], from, to, radius), 0.0);
        assert_eq!(along_line([5.0, 10.0], from, to, radius), 0.0);
        assert_eq!(along_line([10.0, 10.0], from, from, radius), 1.0);
        let edge = along_line([30.0, 12.0], from, to, radius);
        assert!(edge > 0.0 && edge < 1.0);
    }

    #[test]
    fn the_badge_is_solid_inside_and_rounded_at_its_corners() {
        let badge = Area {
            left: 0,
            top: 0,
            right: 100,
            bottom: 40,
        };
        assert_eq!(in_badge([50.0, 20.0], badge, 8.0), 1.0);
        assert_eq!(in_badge([50.0, 0.5], badge, 8.0), 1.0);
        assert_eq!(in_badge([0.5, 0.5], badge, 8.0), 0.0);
        assert_eq!(in_badge([120.0, 20.0], badge, 8.0), 0.0);
    }

    #[test]
    fn every_pixel_stays_premultiplied() {
        let steps = [0.0, 0.3, 0.7, 1.0];
        for line in steps {
            for badge in steps {
                for label in steps {
                    let pixel = blend(line, badge, label, [255, 120, 0]);
                    let alpha = pixel >> 24;
                    for shift in [16, 8, 0] {
                        assert!(pixel >> shift & 0xFF <= alpha + 1, "{line} {badge} {label}");
                    }
                }
            }
        }
        assert_eq!(blend(0.0, 0.0, 0.0, [9, 9, 9]), 0);
    }

    #[test]
    fn a_drawn_gesture_shows_its_line_and_what_it_does_until_the_name_changes() {
        let mut trail = Trail {
            window: null_mut(),
            canvas: Canvas::new([400, 300]).unwrap(),
            line: vec![0; 400 * 300],
            label: None,
            drawn: 0,
            scale: 1.0,
            corner: POINT::default(),
            color: [200, 0, 0],
        };
        let mut points = vec![Point::new(300.0, -40.0), Point::new(200.0, -40.0)];
        trail.draw(&points, None);
        assert!(trail.canvas.row(40)[250] >> 24 > 200);
        assert_eq!(trail.canvas.row(150)[200], 0);
        points.push(Point::new(100.0, -40.0));
        trail.draw(&points, Some("Back"));
        assert!(trail.canvas.row(40)[150] >> 24 > 200);
        let badge = trail.label.as_ref().unwrap().badge;
        let inked = (badge.top..badge.bottom)
            .flat_map(|y| trail.canvas.row(y).to_vec())
            .filter(|pixel| *pixel == u32::MAX)
            .count();
        assert!(inked > 20, "the name is written in white");
        trail.draw(&points, None);
        assert_eq!(trail.canvas.row(150)[200], 0, "the old name is gone");
    }
}
