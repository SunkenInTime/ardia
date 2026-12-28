use std::{
    cell::{Cell, OnceCell},
    collections::HashMap,
    rc::Rc,
};

use anyhow::Result;
use ardia_engine::out_of_process::OutOfProcessEngine;
use ardia_engine::{EngineResult, EngineTabId};
use ardia_engine_ipc::{SurfaceFrame, SurfaceHandle};
use gpui::{
    App, ExternalSurfaceBackoff, ExternalSurfaceFrame, ExternalSurfaceView, NativeView, Pixels,
    Size, Task, UnsupportedExternalSurface, Window,
};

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
        let retries = self.0.sync(engine, pages, scale, || {
            ExternalSurfaceView::new(window, cx)
        });
        for page in retries {
            page.schedule(window, cx, ExternalSurfaceView::new);
        }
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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Availability {
    #[default]
    Ready,
    Unsupported,
    Retired,
}

struct Page<V> {
    view: OnceCell<V>,
    generation: Cell<u64>,
    showing: Cell<bool>,
    availability: Cell<Availability>,
    pending: Cell<Option<ExternalSurfaceFrame>>,
    retry: Cell<Option<Task<()>>>,
}

impl<V> Default for Page<V> {
    fn default() -> Self {
        Self {
            view: OnceCell::new(),
            generation: Cell::default(),
            showing: Cell::default(),
            availability: Cell::default(),
            pending: Cell::default(),
            retry: Cell::default(),
        }
    }
}

impl<V: SurfaceView> Page<V> {
    fn cancel(&self) {
        self.pending.set(None);
        self.retry.set(None);
    }

    fn drop_replaced(&self, newest: Option<SurfaceFrame>) {
        let generation = self.generation.get();
        let live = newest.map_or(generation.saturating_add(1), |frame| frame.epoch.get());
        if live > generation {
            self.cancel();
            self.showing.set(false);
            if newest.is_some() {
                self.generation.set(live);
                self.availability.set(Availability::Ready);
            } else {
                self.availability.set(Availability::Retired);
            }
            if let Some(view) = self.view.get() {
                view.drop_before(live);
            }
        }
    }

    fn show(&self, frame: &ExternalSurfaceFrame, make: impl FnOnce() -> Result<V>) -> Result<()> {
        if self.view.get().is_none() {
            let _ = self.view.set(make()?);
        }
        if let Some(view) = self.view.get()
            && unsafe { view.put_up(frame) }?
        {
            self.showing.set(true);
        }
        Ok(())
    }

    fn attempt(&self, frame: ExternalSurfaceFrame, make: impl FnOnce() -> Result<V>) -> bool {
        if let Err(problem) = self.show(&frame, make) {
            log::debug!("External surface presentation failed: {problem:#}");
            if problem.is::<UnsupportedExternalSurface>() {
                self.availability.set(Availability::Unsupported);
            } else {
                self.pending.set(Some(frame));
                return true;
            }
        }
        false
    }

    fn tick(&self, make: impl FnOnce() -> Result<V>) -> bool {
        self.pending
            .take()
            .is_some_and(|frame| self.attempt(frame, make))
    }

    fn schedule(
        self: &Rc<Self>,
        window: &Window,
        cx: &App,
        mut make: impl FnMut(&mut Window, &mut App) -> Result<V> + 'static,
    ) where
        V: 'static,
    {
        let page = Rc::downgrade(self);
        let clock = cx.background_executor().clone();
        self.retry.set(Some(window.spawn(cx, async move |cx| {
            let mut backoff = ExternalSurfaceBackoff::default();
            loop {
                clock.timer(backoff.next_delay()).await;
                let Some(page) = page.upgrade() else { break };
                if !matches!(
                    cx.update(|window, cx| {
                        let retry = page.tick(|| make(window, cx));
                        if !retry {
                            window.refresh();
                        }
                        retry
                    }),
                    Ok(true)
                ) {
                    break;
                }
            }
        })));
    }
}

struct Surfaces<V>(HashMap<EngineTabId, Rc<Page<V>>>);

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
    ) -> Vec<Rc<Page<V>>> {
        let mut retries = Vec::new();
        self.0.retain(|tab, _| pages.contains_key(tab));
        for (&tab, slot) in pages {
            if let PageSlot::Shown(size) = slot {
                fit(engine, tab, *size, scale);
            }
            let newest = engine.newest(tab);
            let (PageSlot::Shown(_), Some(frame)) = (slot, newest.as_ref().and_then(showable))
            else {
                if let Some(page) = self.0.get(&tab) {
                    page.drop_replaced(newest);
                    page.cancel();
                }
                continue;
            };
            let page = self.0.entry(tab).or_default();
            page.drop_replaced(newest);
            if frame.generation != 0
                && frame.generation == page.generation.get()
                && page.availability.get() == Availability::Ready
            {
                if let Some(previous) = page.pending.get() {
                    if frame.sequence > previous.sequence {
                        page.pending.set(Some(frame));
                    }
                } else if page.attempt(frame, &mut make) {
                    retries.push(page.clone());
                }
            }
        }
        retries
    }

    fn showing(&self, tab: EngineTabId) -> Option<&V> {
        let page = self.0.get(&tab).filter(|page| page.showing.get())?;
        page.view.get()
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
        SurfaceHandle::MacOsCaContext { context_id: 0, .. } => None,
        SurfaceHandle::MacOsCaContext { .. } => external_frame(frame, None),
        SurfaceHandle::WindowsDxgiHandle { .. } | SurfaceHandle::LinuxDmaBuf { .. } => None,
    }
}

#[cfg(test)]
#[path = "page_surfaces_tests.rs"]
mod tests;
