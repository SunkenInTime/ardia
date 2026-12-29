use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

use anyhow::bail;
use ardia_engine_ipc::EngineEpoch;
use gpui::{
    ExternalSurface, ExternalSurfaceHandle, ExternalSurfaceSlot, PlatformExternalSurface, px, size,
};

use super::*;

type Picture = (u64, u64);

#[derive(Default)]
struct Host(Cell<Option<ExternalSurface>>);

unsafe impl PlatformExternalSurface for Host {
    fn native_view(&self) -> NonNull<c_void> {
        NonNull::dangling()
    }

    unsafe fn show(&self, surface: &ExternalSurface) -> Result<()> {
        self.0.set(Some(*surface));
        Ok(())
    }

    fn clear(&self) {
        self.0.set(None);
    }
}

struct SlotView(RefCell<ExternalSurfaceSlot>);

impl SurfaceView for SlotView {
    unsafe fn put_up(&self, frame: &ExternalSurfaceFrame) -> Result<bool> {
        unsafe { self.0.borrow_mut().present(frame) }
    }

    fn drop_before(&self, generation: u64) {
        self.0.borrow_mut().advance(generation);
    }
}

#[derive(Default)]
struct Hosts(Vec<Rc<Host>>);

impl Hosts {
    fn make(&mut self) -> Result<SlotView> {
        let host = Rc::new(Host::default());
        self.0.push(host.clone());
        Ok(SlotView(RefCell::new(ExternalSurfaceSlot::new(host))))
    }

    fn on_screen(&self) -> Vec<ExternalSurfaceHandle> {
        self.0
            .iter()
            .filter_map(|host| host.0.get().map(|surface| surface.handle))
            .collect()
    }
}

#[derive(Default)]
struct Engine {
    frames: HashMap<EngineTabId, SurfaceFrame>,
    fits: Vec<(u32, u32, f32)>,
}

impl PageEngine for Engine {
    fn fit(&mut self, _: EngineTabId, width: u32, height: u32, scale: f32) -> EngineResult<()> {
        self.fits.push((width, height, scale));
        Ok(())
    }

    fn newest(&self, tab: EngineTabId) -> Option<SurfaceFrame> {
        self.frames.get(&tab).copied()
    }
}

fn tab(raw: u64) -> EngineTabId {
    EngineTabId::from_raw(raw).unwrap()
}

fn shown() -> PageSlot {
    PageSlot::Shown(size(px(800.), px(600.)))
}

fn context((epoch, frame_seq): Picture) -> u32 {
    u32::try_from(epoch * 100 + frame_seq).unwrap()
}

fn frame(tab: EngineTabId, picture: Picture) -> SurfaceFrame {
    SurfaceFrame {
        epoch: EngineEpoch(picture.0),
        tab: tab.get(),
        frame_seq: picture.1,
        handle: SurfaceHandle::MacOsCaContext {
            context_id: context(picture),
            width: 1600,
            height: 1200,
            scale_bits: 2f32.to_bits(),
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Paint,
    ReplaceEngine,
    Show,
    Hide,
    Leave,
}

const STEPS: [Step; 5] = [
    Step::Paint,
    Step::ReplaceEngine,
    Step::Show,
    Step::Hide,
    Step::Leave,
];
const DEPTH: u32 = 6;

fn expected(
    before: Option<Picture>,
    painted: Option<Picture>,
    slot: Option<PageSlot>,
) -> Option<Picture> {
    let painted = painted?;
    match slot? {
        PageSlot::Shown(_) => Some(painted),
        PageSlot::Hidden => before.filter(|before| before.0 == painted.0),
    }
}

#[test]
fn every_six_step_sequence_shows_only_the_live_engines_newest_surface() {
    let page = tab(1);
    for run in 0..STEPS.len().pow(DEPTH) {
        let mut engine = Engine::default();
        let mut hosts = Hosts::default();
        let mut surfaces = Surfaces::default();
        let mut pages = WindowPages::from([(page, shown())]);
        let mut epoch = 1;
        let mut painted: Option<Picture> = None;
        let mut on_screen: Option<Picture> = None;
        let mut history = Vec::new();
        for place in 0..DEPTH {
            let step = STEPS[run / STEPS.len().pow(place) % STEPS.len()];
            history.push(step);
            match step {
                Step::Paint => {
                    let next = (epoch, painted.map_or(1, |(_, seq)| seq + 1));
                    painted = Some(next);
                    engine.frames.insert(page, frame(page, next));
                }
                Step::ReplaceEngine => {
                    epoch += 1;
                    painted = None;
                    engine.frames.clear();
                }
                Step::Show => {
                    pages.insert(page, shown());
                }
                Step::Hide => {
                    pages.insert(page, PageSlot::Hidden);
                }
                Step::Leave => {
                    pages.remove(&page);
                }
            }
            for _ in 0..2 {
                surfaces.sync(&mut engine, &pages, 2., || hosts.make());
                on_screen = expected(on_screen, painted, pages.get(&page).copied());
                let handles: Vec<_> = on_screen
                    .map(|picture| ExternalSurfaceHandle::CaContext(context(picture)))
                    .into_iter()
                    .collect();
                assert_eq!(hosts.on_screen(), handles, "{history:?}");
                assert_eq!(
                    surfaces.showing(page).is_some(),
                    on_screen.is_some(),
                    "{history:?}"
                );
            }
        }
        drop(surfaces);
        assert!(hosts.on_screen().is_empty(), "{history:?}");
    }
}

#[test]
fn a_hidden_page_drops_the_surface_of_an_engine_that_was_replaced() {
    let page = tab(1);
    let mut engine = Engine::default();
    let mut hosts = Hosts::default();
    let mut surfaces = Surfaces::default();
    engine.frames.insert(page, frame(page, (1, 7)));
    let mut pages = WindowPages::from([(page, shown())]);
    surfaces.sync(&mut engine, &pages, 2., || hosts.make());
    assert!(surfaces.showing(page).is_some());

    pages.insert(page, PageSlot::Hidden);
    engine.frames.insert(page, frame(page, (2, 1)));
    surfaces.sync(&mut engine, &pages, 2., || hosts.make());
    assert!(hosts.on_screen().is_empty());
    assert!(surfaces.showing(page).is_none());

    pages.insert(page, shown());
    surfaces.sync(&mut engine, &pages, 2., || hosts.make());
    assert_eq!(
        hosts.on_screen(),
        [ExternalSurfaceHandle::CaContext(context((2, 1)))]
    );
    assert_eq!(hosts.0.len(), 1, "a page keeps its view across engines");
}

#[test]
fn one_page_leaving_keeps_the_others_on_screen() {
    let mut engine = Engine::default();
    let mut hosts = Hosts::default();
    let mut surfaces = Surfaces::default();
    let mut pages = WindowPages::new();
    for raw in 1..=2 {
        engine.frames.insert(tab(raw), frame(tab(raw), (1, raw)));
        pages.insert(tab(raw), shown());
    }
    surfaces.sync(&mut engine, &pages, 2., || hosts.make());
    assert_eq!(hosts.on_screen().len(), 2);

    pages.remove(&tab(1));
    surfaces.sync(&mut engine, &pages, 2., || hosts.make());
    assert_eq!(
        hosts.on_screen(),
        [ExternalSurfaceHandle::CaContext(context((1, 2)))]
    );
}

#[test]
fn a_shown_page_is_sized_in_device_pixels_at_the_windows_scale() {
    let mut engine = Engine::default();
    let mut surfaces = Surfaces::<SlotView>::default();
    let mut sync = |slot, scale| {
        let pages = WindowPages::from([(tab(1), slot)]);
        surfaces.sync(&mut engine, &pages, scale, || bail!("no frame, no view"));
        std::mem::take(&mut engine.fits)
    };
    let uneven = PageSlot::Shown(size(px(800.), px(600.5)));
    assert_eq!(sync(uneven, 1.5), [(1200, 901, 1.5)]);
    assert_eq!(sync(uneven, 2.), [(1600, 1201, 2.)]);
    assert!(sync(PageSlot::Hidden, 2.).is_empty());
    for (width, height) in [(0., 600.), (800., 0.), (-800., 600.), (f32::NAN, 600.)] {
        let empty = PageSlot::Shown(size(px(width), px(height)));
        assert!(sync(empty, 2.).is_empty(), "{width}x{height}");
    }
}

#[test]
fn a_window_that_refuses_surfaces_is_asked_once_per_engine() {
    let page = tab(1);
    let mut engine = Engine::default();
    let mut surfaces = Surfaces::<SlotView>::default();
    let pages = WindowPages::from([(page, shown())]);
    let mut asked = 0;
    for (picture, expected) in [((1, 1), 1), ((1, 2), 1), ((2, 1), 2), ((2, 2), 2)] {
        engine.frames.insert(page, frame(page, picture));
        surfaces.sync(&mut engine, &pages, 2., || {
            asked += 1;
            bail!(UnsupportedExternalSurface(
                "this window can't show external surfaces"
            ))
        });
        assert_eq!(asked, expected, "{picture:?}");
        assert!(surfaces.showing(page).is_none());
    }
}

#[test]
fn a_handle_this_process_was_never_given_is_not_shown() {
    let page = tab(1);
    let mut engine = Engine::default();
    let mut hosts = Hosts::default();
    let mut surfaces = Surfaces::default();
    let pages = WindowPages::from([(page, shown())]);
    let scale_bits = 1f32.to_bits();
    for handle in [
        SurfaceHandle::WindowsDxgiHandle {
            shared_handle: 5,
            adapter_luid: 6,
            width: 8,
            height: 8,
            scale_bits,
        },
        SurfaceHandle::LinuxDmaBuf {
            fourcc: 1,
            modifier: 2,
            width: 8,
            height: 8,
            stride: 32,
            offset: 0,
            scale_bits,
        },
    ] {
        let named = SurfaceFrame {
            handle,
            ..frame(page, (1, 1))
        };
        engine.frames.insert(page, named);
        surfaces.sync(&mut engine, &pages, 1., || hosts.make());
        assert!(hosts.0.is_empty(), "{handle:?}");
        assert!(surfaces.showing(page).is_none());
    }
}

#[test]
fn an_idle_frame_survives_transient_view_creation_failure() {
    let page = Page::<SlotView>::default();
    let frame = showable(&frame(tab(1), (1, 7))).unwrap();
    let mut hosts = Hosts::default();
    assert!(page.show(&frame, || bail!("allocation failed")).is_err());
    page.show(&frame, || hosts.make()).unwrap();
    assert_eq!(hosts.on_screen(), [frame.surface.handle]);
}

#[gpui::test]
fn an_idle_page_retries_on_the_clock_and_coalesces_new_frames(cx: &mut gpui::TestAppContext) {
    let window = cx.add_window(|_, _| gpui::Empty);
    let id = tab(1);
    let mut engine = Engine::default();
    let pages = WindowPages::from([(id, shown())]);
    let mut surfaces = Surfaces::<SlotView>::default();
    engine.frames.insert(id, frame(id, (1, 1)));
    let retries = surfaces.sync(&mut engine, &pages, 1., || bail!("busy"));
    assert_eq!(retries.len(), 1);
    let attempts = Rc::new(Cell::new(0));
    let hosts = Rc::new(RefCell::new(Hosts::default()));
    window
        .update(cx, |_, window, cx| {
            let attempts = attempts.clone();
            let hosts = hosts.clone();
            retries[0].schedule(window, cx, move |_, _| {
                attempts.set(attempts.get() + 1);
                if attempts.get() < 9 {
                    bail!("busy");
                }
                hosts.borrow_mut().make()
            });
        })
        .unwrap();
    engine.frames.insert(id, frame(id, (1, 2)));
    assert!(
        surfaces
            .sync(&mut engine, &pages, 1., || panic!())
            .is_empty()
    );
    let advance = |ms| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        cx.run_until_parked();
    };
    cx.run_until_parked();
    for (count, delay) in [16, 32, 64, 128, 256, 512, 1024, 1024, 1024]
        .into_iter()
        .enumerate()
    {
        advance(delay - 1);
        assert_eq!(attempts.get(), count);
        advance(1);
        assert_eq!(attempts.get(), count + 1);
    }
    assert_eq!(
        hosts.borrow().on_screen(),
        [ExternalSurfaceHandle::CaContext(102)]
    );
    assert!(surfaces.showing(id).is_some());
    advance(2048);
    assert_eq!(attempts.get(), 9);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Event {
    Unsupported,
    TransientFailure,
    BackoffRetry,
    RetryFailure,
    Presented,
    EngineReplaced,
}

struct LifecycleView {
    event: Rc<Cell<Event>>,
    shown: Rc<Cell<Option<Picture>>>,
}

impl SurfaceView for LifecycleView {
    unsafe fn put_up(&self, frame: &ExternalSurfaceFrame) -> Result<bool> {
        match self.event.get() {
            Event::Unsupported => bail!(UnsupportedExternalSurface("unsupported")),
            Event::TransientFailure | Event::RetryFailure => bail!("busy"),
            _ => {
                self.shown.set(Some((frame.generation, frame.sequence)));
                Ok(true)
            }
        }
    }

    fn drop_before(&self, _: u64) {
        self.shown.set(None);
    }
}

#[test]
fn every_six_step_surface_recovery_history_respects_the_engine_and_backoff() {
    use Event::*;
    let events = [
        Unsupported,
        TransientFailure,
        BackoffRetry,
        RetryFailure,
        Presented,
        EngineReplaced,
    ];
    let id = tab(1);
    let pages = WindowPages::from([(id, shown())]);
    for run in 0..events.len().pow(DEPTH) {
        let mut surfaces = Surfaces::<LifecycleView>::default();
        let mut engine = Engine::default();
        let mut epoch = 1;
        let mut expected = None;
        let mut waiting = None;
        let mut blocked = false;
        let shown = Rc::new(Cell::new(None));
        let event = Rc::new(Cell::new(Presented));
        let make = || {
            Ok(LifecycleView {
                event: event.clone(),
                shown: shown.clone(),
            })
        };
        let mut history = Vec::new();
        for place in 0..DEPTH {
            let step = events[run / events.len().pow(place) % events.len()];
            history.push(step);
            event.set(step);
            match step {
                EngineReplaced => {
                    epoch += 1;
                    engine.frames.clear();
                    expected = None;
                    waiting = None;
                    blocked = false;
                    assert!(surfaces.sync(&mut engine, &pages, 1., make).is_empty());
                }
                BackoffRetry | RetryFailure => {
                    if step == BackoffRetry && waiting.is_some() {
                        expected = waiting.take();
                    }
                    let again = surfaces.0.get(&id).is_some_and(|page| page.tick(make));
                    assert_eq!(again, waiting.is_some(), "{history:?}");
                }
                _ => {
                    let picture = (epoch, u64::from(place) + 1);
                    engine.frames.insert(id, frame(id, picture));
                    let start = !blocked && waiting.is_none() && step == TransientFailure;
                    if !blocked {
                        if waiting.is_some() || step == TransientFailure {
                            waiting = Some(picture);
                        } else if step == Unsupported {
                            blocked = true;
                        } else {
                            expected = Some(picture);
                        }
                    }
                    assert_eq!(
                        surfaces.sync(&mut engine, &pages, 1., make).len(),
                        usize::from(start),
                        "{history:?}"
                    );
                }
            }
            assert_eq!(shown.get(), expected, "{history:?}");
            assert_eq!(
                surfaces.showing(id).is_some(),
                expected.is_some(),
                "{history:?}"
            );
            if let Some(page) = surfaces.0.get(&id) {
                assert_eq!(
                    page.availability.get() == Availability::Unsupported,
                    blocked,
                    "{history:?}"
                );
                assert_eq!(
                    page.pending.get().map(|f| (f.generation, f.sequence)),
                    waiting,
                    "{history:?}"
                );
            }
        }
    }
}

#[gpui::test]
fn an_idle_retry_cannot_survive_hide_removal_or_replacement(cx: &mut gpui::TestAppContext) {
    let window = cx.add_window(|_, _| gpui::Empty);
    let id = tab(1);
    for event in [Step::Hide, Step::Leave, Step::ReplaceEngine] {
        let mut engine = Engine::default();
        let mut pages = WindowPages::from([(id, shown())]);
        let mut surfaces = Surfaces::<SlotView>::default();
        engine.frames.insert(id, frame(id, (1, 1)));
        let retries = surfaces.sync(&mut engine, &pages, 1., || bail!("busy"));
        window
            .update(cx, |_, window, cx| {
                retries[0].schedule(window, cx, |_, _| panic!("obsolete retry"));
            })
            .unwrap();
        drop(retries);
        cx.run_until_parked();
        match event {
            Step::Hide => {
                pages.insert(id, PageSlot::Hidden);
            }
            Step::Leave => pages.clear(),
            Step::ReplaceEngine => engine.frames.clear(),
            _ => unreachable!(),
        }
        assert!(
            surfaces
                .sync(&mut engine, &pages, 1., || panic!())
                .is_empty()
        );
        if event == Step::ReplaceEngine {
            engine.frames.insert(id, frame(id, (1, 1)));
            assert!(
                surfaces
                    .sync(&mut engine, &pages, 1., || panic!())
                    .is_empty()
            );
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
        assert!(surfaces.showing(id).is_none());
    }
}
