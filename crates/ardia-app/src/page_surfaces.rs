use std::collections::HashMap;

use anyhow::Result;
use ardia_engine::out_of_process::OutOfProcessEngine;
use ardia_engine::{EngineResult, EngineTabId};
use ardia_engine_ipc::{SurfaceFrame, SurfaceHandle};
use gpui::{App, ExternalSurfaceFrame, ExternalSurfaceView, NativeView, Pixels, Size, Window};

use crate::external_surface::external_frame;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PageSlot {
    Hidden,
    Shown(Size<Pixels>),
}

pub type WindowPages = HashMap<EngineTabId, PageSlot>;

#[derive(Default)]
pub struct PageSurfaces(Surfaces<ExternalSurfaceView>);

impl PageSurfaces {
    pub fn sync(
        &mut self,
        engine: &mut OutOfProcessEngine,
        pages: &WindowPages,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scale = window.scale_factor();
        self.0.sync(engine, pages, scale, || {
            ExternalSurfaceView::new(window, cx)
        });
    }

    pub fn native_view(&self, tab: EngineTabId) -> Option<&NativeView> {
        self.0.showing(tab).map(ExternalSurfaceView::native_view)
    }
}

trait PageEngine {
    fn fit(&mut self, tab: EngineTabId, width: u32, height: u32, scale: f32) -> EngineResult<()>;

    fn newest(&self, tab: EngineTabId) -> Option<SurfaceFrame>;
}

impl PageEngine for OutOfProcessEngine {
    fn fit(&mut self, tab: EngineTabId, width: u32, height: u32, scale: f32) -> EngineResult<()> {
        self.resize(tab, width, height, scale)
    }

    fn newest(&self, tab: EngineTabId) -> Option<SurfaceFrame> {
        self.latest_surface_frame(tab)
    }
}

trait SurfaceView {
    unsafe fn put_up(&self, frame: &ExternalSurfaceFrame) -> Result<bool>;

    fn drop_before(&self, generation: u64);
}

impl SurfaceView for ExternalSurfaceView {
    unsafe fn put_up(&self, frame: &ExternalSurfaceFrame) -> Result<bool> {
        unsafe { self.present(frame) }
    }

    fn drop_before(&self, generation: u64) {
        self.advance(generation);
    }
}

struct Page<V> {
    view: Option<V>,
    generation: u64,
    showing: bool,
}

impl<V> Default for Page<V> {
    fn default() -> Self {
        Self {
            view: None,
            generation: 0,
            showing: false,
        }
    }
}

impl<V: SurfaceView> Page<V> {
    fn drop_replaced(&mut self, newest: Option<SurfaceFrame>) {
        let live = newest.map_or(self.generation.saturating_add(1), |frame| frame.epoch.get());
        if live > self.generation {
            self.showing = false;
            if let Some(view) = &self.view {
                view.drop_before(live);
            }
        }
    }

    fn show(
        &mut self,
        frame: &ExternalSurfaceFrame,
        make: impl FnOnce() -> Result<V>,
    ) -> Result<()> {
        let new_engine = frame.generation > self.generation;
        self.generation = self.generation.max(frame.generation);
        if self.view.is_none() && new_engine {
            self.view = Some(make()?);
        }
        if let Some(view) = &self.view
            && unsafe { view.put_up(frame) }?
        {
            self.showing = true;
        }
        Ok(())
    }
}

struct Surfaces<V>(HashMap<EngineTabId, Page<V>>);

impl<V> Default for Surfaces<V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<V: SurfaceView> Surfaces<V> {
    fn sync(
        &mut self,
        engine: &mut impl PageEngine,
        pages: &WindowPages,
        scale: f32,
        mut make: impl FnMut() -> Result<V>,
    ) {
        self.0.retain(|tab, _| pages.contains_key(tab));
        for (&tab, slot) in pages {
            if let PageSlot::Shown(size) = slot {
                fit(engine, tab, *size, scale);
            }
            let newest = engine.newest(tab);
            if let Some(page) = self.0.get_mut(&tab) {
                page.drop_replaced(newest);
            }
            if let PageSlot::Shown(_) = slot
                && let Some(frame) = newest.as_ref().and_then(showable)
                && let Err(problem) = self.0.entry(tab).or_default().show(&frame, &mut make)
            {
                log::warn!("{tab} can't show its engine's surface: {problem:#}");
            }
        }
    }

    fn showing(&self, tab: EngineTabId) -> Option<&V> {
        let page = self.0.get(&tab).filter(|page| page.showing)?;
        page.view.as_ref()
    }
}

fn fit(engine: &mut impl PageEngine, tab: EngineTabId, size: Size<Pixels>, scale: f32) {
    let size = size.to_device_pixels(scale);
    if let (Ok(width @ 1..), Ok(height @ 1..)) =
        (u32::try_from(size.width.0), u32::try_from(size.height.0))
        && let Err(problem) = engine.fit(tab, width, height, scale)
    {
        log::debug!("{tab} keeps the size it has: {problem}");
    }
}

fn showable(frame: &SurfaceFrame) -> Option<ExternalSurfaceFrame> {
    match frame.handle {
        SurfaceHandle::MacOsCaContext { .. } => external_frame(frame, None),
        SurfaceHandle::WindowsDxgiHandle { .. } | SurfaceHandle::LinuxDmaBuf { .. } => None,
    }
}

#[cfg(test)]
#[path = "page_surfaces_tests.rs"]
mod tests;
