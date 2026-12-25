use std::{rc::Rc, time::Duration};

use anyhow::Context as _;
use uuid::Uuid;
use x11rb::{
    connection::Connection as _,
    protocol::{
        randr::{ConnectionExt as _, MonitorInfo},
        xproto,
    },
    xcb_ffi::XCBConnection,
};

use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay, Size, point, px, size};

use crate::linux::x11::client::mode_refresh_rate;

#[derive(Debug)]
pub(crate) struct X11Display {
    x_screen_index: usize,
    bounds: Bounds<Pixels>,
    scale_factor: f32,
    uuid: Uuid,
    xcb: Rc<XCBConnection>,
    root: xproto::Window,
}

impl X11Display {
    pub(crate) fn new(
        xcb: &Rc<XCBConnection>,
        scale_factor: f32,
        x_screen_index: usize,
    ) -> anyhow::Result<Self> {
        let screen = xcb
            .setup()
            .roots
            .get(x_screen_index)
            .with_context(|| format!("No screen found with index {x_screen_index}"))?;
        Ok(Self {
            x_screen_index,
            scale_factor,
            bounds: Bounds {
                origin: Default::default(),
                size: Size {
                    width: px(screen.width_in_pixels as f32 / scale_factor),
                    height: px(screen.height_in_pixels as f32 / scale_factor),
                },
            },
            uuid: Uuid::from_bytes([0; 16]),
            xcb: Rc::clone(xcb),
            root: screen.root,
        })
    }
}

impl PlatformDisplay for X11Display {
    fn refresh_interval(&self) -> Option<Duration> {
        let resources = self
            .xcb
            .randr_get_screen_resources_current(self.root)
            .ok()?
            .reply()
            .ok()?;
        resources
            .crtcs
            .iter()
            .filter_map(|crtc| {
                let crtc_info = self
                    .xcb
                    .randr_get_crtc_info(*crtc, x11rb::CURRENT_TIME)
                    .ok()?
                    .reply()
                    .ok()?;
                if crtc_info.mode == 0 || crtc_info.width == 0 || crtc_info.height == 0 {
                    return None;
                }
                let mode = resources.modes.iter().find(|m| m.id == crtc_info.mode)?;
                Some(mode_refresh_rate(mode))
            })
            .min()
    }

    fn id(&self) -> DisplayId {
        DisplayId::new(self.x_screen_index as u64)
    }

    fn uuid(&self) -> anyhow::Result<Uuid> {
        Ok(self.uuid)
    }

    fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    fn monitor_bounds(&self) -> Vec<(Bounds<Pixels>, Bounds<Pixels>)> {
        let monitors = self
            .xcb
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|reply| reply.monitors)
            .unwrap_or_default();
        active_monitors(monitors, self.scale_factor, self.bounds)
            .into_iter()
            .map(|bounds| (bounds, bounds))
            .collect()
    }
}

fn active_monitors(
    mut monitors: Vec<MonitorInfo>,
    scale: f32,
    fallback: Bounds<Pixels>,
) -> Vec<Bounds<Pixels>> {
    monitors.retain(|monitor| monitor.width > 0 && monitor.height > 0);
    if monitors.is_empty() {
        return vec![fallback];
    }
    monitors.sort_by_key(|monitor| !monitor.primary);
    monitors
        .into_iter()
        .map(|monitor| {
            Bounds::new(
                point(
                    px(f32::from(monitor.x) / scale),
                    px(f32::from(monitor.y) / scale),
                ),
                size(
                    px(f32::from(monitor.width) / scale),
                    px(f32::from(monitor.height) / scale),
                ),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_connected_monitors_are_placement_targets_with_the_primary_first() {
        let screen = Bounds::new(point(px(0.), px(0.)), size(px(960.), px(540.)));
        let monitor = |x, primary| MonitorInfo {
            x,
            primary,
            width: 1920,
            height: 1080,
            ..Default::default()
        };
        let outputs = active_monitors(vec![monitor(0, false), monitor(3840, true)], 2., screen);
        assert_eq!(outputs.len(), 2);
        assert_eq!(outputs[0].origin.x, px(1920.));
        assert!(!screen.contains(&outputs[0].origin));
        assert_eq!(outputs[1].size.width, px(960.));
        assert!(
            outputs
                .iter()
                .all(|area| !area.contains(&point(px(1100.), px(100.))))
        );
        assert_eq!(active_monitors(Vec::new(), 2., screen), [screen]);
    }
}
