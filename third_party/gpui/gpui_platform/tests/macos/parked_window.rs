use super::*;
use gpui::frame_stall::{Decision, FrameStall, threshold};
use std::time::{Duration, Instant};

const STARTS: [(&[Step], u32); 2] = [(&[], 2), (&[Step::Hide, Step::Tell], 3)];
const MISSED: [&[Step]; 4] = [
    &[Step::Hide, Step::Tell, Step::Click, Step::Show],
    &[Step::Hide, Step::Tell, Step::Click, Step::Tell, Step::Show],
    &[
        Step::Hide,
        Step::Tell,
        Step::Click,
        Step::Show,
        Step::Click,
        Step::Tell,
    ],
    &[
        Step::Hide,
        Step::Tell,
        Step::Click,
        Step::ChangeScreen,
        Step::Show,
    ],
];
const BETWEEN_CLICKS: Duration = Duration::from_millis(300);
const CLICKS_TO_RECOVER: usize = 12;
const TIME_TO_DRAW: Duration = Duration::from_millis(150);
const APART: f64 = 0.03;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Hide,
    Show,
    Tell,
    ChangeScreen,
    Click,
}

const ALL: [Step; 5] = [
    Step::Hide,
    Step::Show,
    Step::Tell,
    Step::ChangeScreen,
    Step::Click,
];

#[derive(Default)]
struct Drawing {
    dirty: Cell<bool>,
    owes_present: Cell<bool>,
    awaits_present: Cell<bool>,
    requested: Cell<usize>,
    presented: Cell<u64>,
}

impl Drawing {
    fn owed(&self) -> bool {
        self.dirty.get() || self.owes_present.get()
    }
}

struct World {
    host: Retained<AnyObject>,
    window: Rc<dyn PlatformWindow>,
    drawing: Rc<Drawing>,
    waker: Rc<dyn Fn()>,
    stall: FrameStall,
    now: Instant,
    apart: f64,
}

fn notify(host: &AnyObject, name: &CStr) {
    unsafe {
        let name = ns_string(name);
        let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
        let _: () = msg_send![center, postNotificationName: &*name, object: host];
    }
}

impl World {
    fn open(platform: &Rc<dyn Platform>, id: u64, apart: f64) -> Self {
        let host = display_link_host();
        let (window, _) = open_hosted(platform, id, &host, None);
        let window: Rc<dyn PlatformWindow> = window.into();
        let drawing = Rc::new(Drawing::default());
        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(scaled(0., 0., 200., 200.), gpui::red()));
        scene.finish();
        window.on_request_frame(Box::new({
            let window = Rc::downgrade(&window);
            let drawing = drawing.clone();
            move |options| {
                drawing.requested.set(drawing.requested.get() + 1);
                let due = drawing.dirty.replace(false)
                    || drawing.awaits_present.get()
                    || options.require_presentation;
                let Some(window) = window.upgrade().filter(|_| due) else {
                    return;
                };
                if HOST_VISIBLE.get() {
                    let _ = gpui_macos::wait_for_drawable(&*window);
                }
                let presented = window.draw(&scene);
                drawing.owes_present.set(!presented);
                drawing
                    .awaits_present
                    .set(!presented && window.awaits_presentation());
                if presented {
                    gpui_macos::wait_for_last_frame(&*window).expect("the frame renders");
                    drawing.presented.set(drawing.presented.get() + 1);
                }
                if drawing.awaits_present.get()
                    && let Some(wake) = window.frame_waker()
                {
                    wake();
                }
            }
        }));
        let waker = window.frame_waker().expect("the window wakes its frames");
        Self {
            host,
            window,
            drawing,
            waker,
            stall: FrameStall::default(),
            now: Instant::now(),
            apart,
        }
    }

    fn change(&self) {
        run_main_queue(self.apart);
        if !self.drawing.dirty.replace(true) {
            (self.waker)();
        }
    }

    fn settle(&self) {
        run_main_queue(0.005);
        let give_up = Instant::now() + TIME_TO_DRAW;
        while HOST_VISIBLE.get() && self.drawing.owed() && Instant::now() < give_up {
            run_main_queue(0.002);
        }
    }

    fn click(&mut self) {
        self.now += BETWEEN_CLICKS;
        self.change();
        self.settle();
        let owed = self.drawing.owed().then_some(self.drawing.presented.get());
        if self.stall.decide(owed, self.now, threshold(None)) != Decision::Restart {
            return;
        }
        let restarted = self.window.recover_frame_source();
        assert!(
            !restarted || HOST_VISIBLE.get(),
            "a window macOS calls hidden never restarts"
        );
        self.stall.restarted(restarted, self.now);
        if restarted {
            self.drawing.dirty.set(true);
            (self.waker)();
        }
    }

    fn parked(&self) -> bool {
        self.window.debug_state()["renderer"]["layer"]["drawable_size"]
            .as_array()
            .is_some_and(|size| size.iter().all(|side| side.as_f64() == Some(1.)))
    }

    fn take(&mut self, step: Step) {
        match step {
            Step::Hide => HOST_VISIBLE.set(false),
            Step::Show => HOST_VISIBLE.set(true),
            Step::Tell => notify(&self.host, c"NSWindowDidChangeOcclusionStateNotification"),
            Step::ChangeScreen => notify(&self.host, c"NSWindowDidChangeScreenNotification"),
            Step::Click => self.click(),
        }
        self.settle();
    }

    fn start_over(&mut self) {
        set_host_visible(&self.host, false);
        set_host_visible(&self.host, true);
        self.change();
        assert!(
            run_main_queue_until(|| !self.drawing.owed()),
            "a window that was told it can be seen draws: {}",
            self.window.debug_state()
        );
        assert!(!self.parked(), "{}", self.window.debug_state());
        self.stall = FrameStall::default();
    }

    fn problem_while_hidden(&mut self) -> Option<&'static str> {
        self.take(Step::Tell);
        run_main_queue(0.02);
        let before = (self.drawing.requested.get(), self.drawing.presented.get());
        for _ in 0..3 {
            self.take(Step::Click);
        }
        if (self.drawing.requested.get(), self.drawing.presented.get()) != before {
            return Some("clicks ask a hidden window for a frame");
        }
        (!self.parked()).then_some("a hidden window isn't parked")
    }

    fn problem_when_clicked(&mut self) -> Option<&'static str> {
        let before = self.drawing.presented.get();
        for _ in 0..CLICKS_TO_RECOVER {
            self.take(Step::Click);
            if self.drawing.presented.get() > before && !self.drawing.owed() {
                break;
            }
        }
        if self.drawing.presented.get() == before {
            return Some("clicks never make it draw");
        }
        if self.parked() {
            return Some("it draws but stays parked");
        }
        let recoveries = self.recoveries();
        for _ in 0..3 {
            self.take(Step::Click);
        }
        if self.parked() {
            return Some("it goes back to being parked");
        }
        (self.recoveries() != recoveries).then_some("a window that draws is restarted again")
    }

    fn recoveries(&self) -> u64 {
        self.window.debug_state()["renderer"]["health"]["stall_recoveries"]
            .as_u64()
            .expect("the window counts its restarts")
    }
}

fn paths((start, steps): (&[Step], u32)) -> Vec<Vec<Step>> {
    let mut paths = vec![start.to_vec()];
    let mut from = 0;
    for _ in 0..steps {
        let until = paths.len();
        for index in from..until {
            for step in ALL {
                let mut path = paths[index].clone();
                let last = path
                    .iter()
                    .rfind(|step| matches!(step, Step::Hide | Step::Show));
                let visible = last != Some(&Step::Hide);
                if (step == Step::Hide && !visible) || (step == Step::Show && visible) {
                    continue;
                }
                path.push(step);
                paths.push(path);
            }
        }
        from = until;
    }
    paths
}

fn walk(id: u64, apart: f64, paths: &[Vec<Step>]) -> usize {
    let platform = MacPlatform::new_attached();
    let mut world = World::open(&platform, id, apart);
    let mut problems = std::collections::BTreeMap::<&str, Vec<&Vec<Step>>>::new();
    let mut hidden = 0;
    for path in paths {
        world.start_over();
        for step in path {
            world.take(*step);
        }
        let problem = if HOST_VISIBLE.get() {
            world.problem_when_clicked()
        } else {
            hidden += 1;
            world.problem_while_hidden()
        };
        if let Some(problem) = problem {
            problems.entry(problem).or_default().push(path);
        }
    }
    let summary: Vec<String> = problems
        .iter()
        .map(|(problem, orders)| {
            format!(
                "{problem}, in {} of {} orders, such as {:?}",
                orders.len(),
                paths.len(),
                &orders[..orders.len().min(4)]
            )
        })
        .collect();
    assert!(
        summary.is_empty(),
        "{summary:#?}\n{}",
        world.window.debug_state()
    );
    set_host_visible(&world.host, false);
    drop(world);
    drain_window_teardown(platform.as_ref());
    hidden
}

const EVERY_ORDER_SHARDS: usize = 3;
const SHARD_RESULT_PREFIX: &str = "parked-window-shard ";

fn all_orders() -> Vec<Vec<Step>> {
    STARTS.into_iter().flat_map(paths).collect()
}

pub(super) fn every_order() {
    let paths = all_orders();
    let hidden = walk(151, 0., &paths);
    assert!(hidden > 0 && hidden < paths.len());
    println!(
        "attached_macos: a parked window recovers, {} orders, {hidden} of them end hidden",
        paths.len()
    );
}

pub(super) fn every_order_shard(shard: usize, total: usize) {
    assert!(total > 0 && shard < total, "invalid shard {shard}/{total}");
    let paths: Vec<_> = all_orders()
        .into_iter()
        .enumerate()
        .filter_map(|(index, path)| (index % total == shard).then_some(path))
        .collect();
    let hidden = walk(151, 0., &paths);
    println!("{SHARD_RESULT_PREFIX}{} {hidden}", paths.len());
}

pub(super) fn run_missed() {
    let hidden = walk(152, APART, &MISSED.map(<[Step]>::to_vec));
    assert_eq!(hidden, 0);
    println!("attached_macos: a parked window recovers without its display link");
}

pub(super) fn run_every_order_shards() {
    let exe = std::env::current_exe().expect("the harness executable");
    let expected = all_orders().len();
    let children: Vec<_> = (0..EVERY_ORDER_SHARDS)
        .map(|shard| {
            let child = std::process::Command::new(&exe)
                .arg(format!("--parked-window={shard}/{EVERY_ORDER_SHARDS}"))
                .env("ARDIA_GPUI_METAL_DISPLAY_LINK", "0")
                .env_remove("ARDIA_FRAME_TAP")
                .stdout(std::process::Stdio::piped())
                .spawn()
                .expect("the parked-window shard starts");
            (shard, child)
        })
        .collect();
    let mut checked = 0usize;
    let mut hidden = 0usize;
    let mut failures = Vec::new();
    for (shard, child) in children {
        match child.wait_with_output() {
            Ok(output) if output.status.success() => {
                let text = String::from_utf8_lossy(&output.stdout);
                let parsed = text.lines().find_map(|line| {
                    let rest = line.strip_prefix(SHARD_RESULT_PREFIX)?;
                    let (count, hidden_count) = rest.split_once(' ')?;
                    Some((
                        count.parse::<usize>().ok()?,
                        hidden_count.parse::<usize>().ok()?,
                    ))
                });
                match parsed {
                    Some((count, hidden_count)) => {
                        checked += count;
                        hidden += hidden_count;
                    }
                    None => failures.push(format!("shard {shard} missing summary: {text}")),
                }
            }
            Ok(output) => failures.push(format!(
                "shard {shard} exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stdout)
            )),
            Err(error) => failures.push(format!("shard {shard} failed to wait: {error}")),
        }
    }
    assert!(
        failures.is_empty(),
        "parked-window shards failed:\n{}",
        failures.join("\n")
    );
    assert_eq!(checked, expected, "every parked-window order must run");
    assert!(hidden > 0 && hidden < checked);
    println!(
        "attached_macos: a parked window recovers, {checked} orders, {hidden} of them end hidden"
    );
}

pub(super) fn run() {
    run_missed();
    run_every_order_shards();
}
