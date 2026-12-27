#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod pages;

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::{self, JoinHandle};

use ardia_engine_ipc::{
    BackpressureError, Command, CommandSeq, EngineClient, EngineEvent as ProcessEvent, EngineHost,
    EngineLaunch, HostConfig, LossReason, SurfaceFrame, TabPage, TeardownError,
};

use crate::{EngineError, EngineEvent, EngineResult, EngineTabId, TabCommand};
use pages::Pages;

pub const OUT_OF_PROCESS_ENV: &str = "ARDIA_ENGINE_OUT_OF_PROCESS";
pub const ENGINE_BIN_ENV: &str = "ARDIA_ENGINE_BIN";
const EVENTS_PER_POLL: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineLink {
    Starting,
    Connected,
    Lost(LossReason),
    Stopped,
}

pub struct OutOfProcessEngine {
    client: EngineClient,
    keeper: SyncSender<EngineHost>,
    teardown: JoinHandle<Result<(), TeardownError>>,
    link: EngineLink,
    pages: Pages,
    last_tab: u64,
}

fn engine_program(chosen: Option<OsString>, shell: &Path) -> PathBuf {
    chosen.filter(|program| !program.is_empty()).map_or_else(
        || shell.with_file_name(format!("ardia-engine{}", env::consts::EXE_SUFFIX)),
        PathBuf::from,
    )
}

fn asks_for_a_process(flag: Option<&OsStr>) -> bool {
    flag.is_some_and(|flag| flag == "1")
}

impl OutOfProcessEngine {
    pub fn start_if_requested() -> EngineResult<Option<Self>> {
        if !asks_for_a_process(env::var_os(OUT_OF_PROCESS_ENV).as_deref()) {
            return Ok(None);
        }
        let shell = env::current_exe().map_err(|error| EngineError::failed(error.to_string()))?;
        let program = engine_program(env::var_os(ENGINE_BIN_ENV), &shell);
        Self::start(EngineLaunch::new(program), HostConfig::default()).map(Some)
    }

    pub fn start(launch: EngineLaunch, config: HostConfig) -> EngineResult<Self> {
        let not_loaded = |error: std::io::Error| EngineError::NotLoaded(error.to_string());
        let (keeper, kept) = sync_channel::<EngineHost>(1);
        let teardown = thread::Builder::new()
            .name("ardia-engine-teardown".into())
            .spawn(move || EngineHost::shutdown_when_released(kept).outcome())
            .map_err(not_loaded)?;
        let (host, client) = EngineHost::start(launch, config).map_err(not_loaded)?;
        keeper
            .try_send(host)
            .map_err(|error| EngineError::NotLoaded(error.to_string()))?;
        Ok(Self {
            client,
            keeper,
            teardown,
            link: EngineLink::Starting,
            pages: Pages::default(),
            last_tab: 0,
        })
    }

    pub fn open_tab(&mut self, url: &str) -> EngineResult<EngineTabId> {
        let raw = self.last_tab.saturating_add(1);
        let tab = EngineTabId::from_raw(raw)
            .ok_or_else(|| EngineError::failed("the engine process has no tab ids left"))?;
        self.load(tab, url.to_owned())?;
        self.last_tab = raw;
        Ok(tab)
    }

    pub fn tab_command(&mut self, tab: EngineTabId, command: TabCommand) -> EngineResult<()> {
        self.known(tab)?;
        match command {
            TabCommand::LoadUrl { url, .. } => self.load(tab, url),
            TabCommand::Close | TabCommand::CloseNow => {
                self.pages.close(tab);
                self.flush();
                Ok(())
            }
            other => Err(EngineError::Unsupported(other.name())),
        }
    }

    pub fn resize(
        &mut self,
        tab: EngineTabId,
        width: u32,
        height: u32,
        scale: f32,
    ) -> EngineResult<()> {
        self.known(tab)?;
        self.running()?;
        if !(scale.is_finite() && scale > 0.0) {
            return Err(EngineError::bad_argument(
                "the page scale must be a positive number",
            ));
        }
        self.pages.resize(
            tab,
            Command::Resize {
                tab: tab.get(),
                width,
                height,
                scale_bits: scale.to_bits(),
            },
        );
        self.flush();
        self.running()
    }

    pub fn poll(&mut self, out: &mut Vec<EngineEvent>) -> EngineLink {
        let mut inbox = Vec::new();
        let summary = self.client.poll_events(&mut inbox, EVENTS_PER_POLL);
        for event in inbox {
            self.accept(event.value, out);
        }
        if summary.host_gone {
            self.link = EngineLink::Stopped;
        }
        self.flush();
        self.link
    }

    pub fn latest_surface_frame(&self, tab: EngineTabId) -> Option<SurfaceFrame> {
        self.client
            .latest_surface_frame(tab.get())
            .filter(|_| self.link != EngineLink::Stopped && self.pages.contains(tab))
    }

    pub fn stop(self) -> JoinHandle<Result<(), TeardownError>> {
        let Self {
            keeper, teardown, ..
        } = self;
        drop(keeper);
        teardown
    }

    fn load(&mut self, tab: EngineTabId, url: String) -> EngineResult<()> {
        self.running()?;
        self.pages.load(tab, url)?;
        self.flush();
        self.running()
    }

    fn known(&self, tab: EngineTabId) -> EngineResult<()> {
        let open = self.pages.contains(tab);
        open.then_some(()).ok_or(EngineError::UnknownTab(tab))
    }

    fn running(&self) -> EngineResult<()> {
        let running = self.link != EngineLink::Stopped;
        running
            .then_some(())
            .ok_or_else(|| EngineError::NotLoaded("the engine process stopped".into()))
    }

    fn accept(&mut self, event: ProcessEvent, out: &mut Vec<EngineEvent>) {
        match event {
            ProcessEvent::Started { pages, .. } => {
                self.link = EngineLink::Connected;
                for page in &pages {
                    self.recover(page);
                }
                self.pages.replay();
            }
            ProcessEvent::Lost { reason } => self.link = EngineLink::Lost(reason),
            ProcessEvent::Overflowed { dropped } => {
                self.pages.resurface();
                out.push(EngineEvent::EventsDropped {
                    count: dropped,
                    resync: true,
                });
            }
            ProcessEvent::Resynced { acked, pages } => {
                self.pages.acknowledged(CommandSeq(acked));
                out.extend(pages.iter().filter_map(|page| self.recover(page)));
            }
            ProcessEvent::CommandAck { seq } => self.pages.acknowledged(CommandSeq(seq)),
            ProcessEvent::NavigationCommitted { tab, url } => {
                if let Some(tab) = EngineTabId::from_raw(tab)
                    && self.pages.committed(tab, &url)
                {
                    out.push(EngineEvent::UrlChanged { tab, url });
                }
            }
            ProcessEvent::Ready | ProcessEvent::Surface(_) => {}
        }
    }

    fn recover(&mut self, page: &TabPage) -> Option<EngineEvent> {
        let tab = EngineTabId::from_raw(page.tab)?;
        let acked = Some(CommandSeq(page.acked));
        self.pages
            .committed_after(acked, tab, &page.url)
            .then(|| EngineEvent::UrlChanged {
                tab,
                url: page.url.to_string(),
            })
    }

    fn flush(&mut self) {
        if self.link != EngineLink::Connected {
            return;
        }
        let client = &mut self.client;
        match self.pages.flush(|command| client.submit_command(command)) {
            Ok(())
            | Err(
                BackpressureError::Full(_)
                | BackpressureError::TooLarge(_)
                | BackpressureError::EngineReplaced(_),
            ) => {}
            Err(BackpressureError::Disconnected(_)) => self.link = EngineLink::Stopped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_flag_leaves_the_engine_in_process_by_default() {
        for (value, expected) in [
            (None, false),
            (Some(""), false),
            (Some("0"), false),
            (Some("true"), false),
            (Some("1"), true),
        ] {
            assert_eq!(
                asks_for_a_process(value.map(OsStr::new)),
                expected,
                "{value:?}"
            );
        }
    }

    #[test]
    fn the_call_that_finds_the_host_gone_is_refused() {
        let calls: [fn(&mut OutOfProcessEngine, EngineTabId) -> EngineResult<()>; 3] = [
            |engine, _| engine.open_tab("https://ardia.dev/").map(|_| ()),
            |engine, tab| engine.load(tab, "https://ardia.dev/".into()),
            |engine, tab| engine.resize(tab, 640, 480, 2.0),
        ];
        for call in calls {
            let started = EngineHost::start(EngineLaunch::new(""), HostConfig::default());
            let (Ok((host, client)), Some(tab)) = (started, EngineTabId::from_raw(9)) else {
                unreachable!("the host starts without its engine");
            };
            host.shutdown();
            let mut engine = OutOfProcessEngine {
                client,
                keeper: sync_channel(1).0,
                teardown: thread::spawn(|| Ok(())),
                link: EngineLink::Connected,
                pages: Pages::default(),
                last_tab: 0,
            };
            assert_eq!(engine.pages.load(tab, "https://ardia.dev/".into()), Ok(()));
            assert!(matches!(
                call(&mut engine, tab),
                Err(EngineError::NotLoaded(_))
            ));
        }
    }

    #[test]
    fn the_engine_sits_next_to_the_app_unless_another_one_is_named() {
        let shell = Path::new("app").join("ardia");
        let beside = Path::new("app").join(format!("ardia-engine{}", env::consts::EXE_SUFFIX));
        assert_eq!(engine_program(None, &shell), beside);
        assert_eq!(engine_program(Some("".into()), &shell), beside);
        assert_eq!(
            engine_program(Some("custom-engine".into()), &shell),
            PathBuf::from("custom-engine")
        );
    }
}
