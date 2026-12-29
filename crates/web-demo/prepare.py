import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

import web_platform

REVISION = "47650300bb7c05c86711faec46a220af837db2c3"
DEMO = Path(__file__).resolve().parent


def change(file, old, new):
    path = Path(file)
    data = path.read_text()
    if data.count(old) != 1:
        raise ValueError(f"Unexpected source in {file}: {old}")
    path.write_text(data.replace(old, new))


def show_drop_preview():
    change(
        "crates/ardia-ui/src/content/web_slot.rs",
        "pub static DEMO_SLOTS",
        """thread_local! {
    pub static DEMO_DROP: std::cell::Cell<Option<(Bounds<Pixels>, f32)>> = const { std::cell::Cell::new(None) };
}

pub static DEMO_SLOTS""",
    )
    split = "crates/ardia-ui/src/content/split_view.rs"
    change(
        split,
        "        let dragging = cx.has_active_drag();\n        div()\n            .id(\"pane-drop-targets\")",
        """        if shown.is_none() {
            crate::content::web_slot::DEMO_DROP.set(None);
        }
        let dragging = cx.has_active_drag();
        div()
            .id("pane-drop-targets")""",
    )
    change(
        split,
        "        .child(drop_label(rect, side, stacked));\n    gpui::deferred(preview",
        """        .child(crate::content::web_slot::page_hole_cover(
            drop_label(rect, side, stacked).into_any_element(),
        ))
        .child(
            gpui::canvas(
                move |bounds, _, _| crate::content::web_slot::DEMO_DROP.set(Some((bounds, appear))),
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        );
    gpui::deferred(preview""",
    )
    change(
        "crates/ardia-ui/src/sidebar/drag.rs",
        "                    crate::content::drag_card::drag_card(&ghost.card, frame)\n",
        """                    div().child(crate::content::web_slot::page_hole_cover(
                        crate::content::drag_card::drag_card(&ghost.card, frame).into_any_element(),
                    ))
""",
    )


def keep_page_sizes():
    change(
        "crates/ardia-ui/src/content/web_slot.rs",
        "pub static DEMO_SLOTS",
        """thread_local! {
    pub static DEMO_VIEWPORTS: RefCell<HashMap<TabId, [f32; 4]>> = RefCell::new(HashMap::new());
}

pub static DEMO_SLOTS""",
    )
    change(
        "crates/ardia-ui/src/window/browser_window.rs",
        "            let hold = !is_peek && self.full_screen_page().is_none() && held_page.is_some();",
        """            crate::content::web_slot::DEMO_VIEWPORTS.with_borrow_mut(|sizes| {
                sizes.insert(
                    tab.id.clone(),
                    [
                        held_origin.x + pane.vp.x,
                        live_page.y + pane.vp.y,
                        pane.vp.w,
                        pane.vp.h,
                    ],
                )
            });
            let hold = !is_peek && self.full_screen_page().is_none() && held_page.is_some();""",
    )


def lift_drag_card():
    change(
        "crates/ardia-ui/src/content/web_slot.rs",
        "pub static DEMO_SLOTS",
        """thread_local! {
    pub static DEMO_CARD: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
}

pub static DEMO_SLOTS""",
    )
    change(
        "crates/ardia-ui/src/sidebar/drag.rs",
        "crate::content::drag_card::drag_card(&ghost.card, frame).into_any_element(),",
        """crate::content::drag_card::drag_card(&ghost.card, frame)
                            .child(
                                gpui::canvas(
                                    |bounds, _, _| {
                                        crate::content::web_slot::DEMO_CARD.set(Some(bounds))
                                    },
                                    |_, (), _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                            .into_any_element(),""",
    )
    change(
        "crates/ardia-ui/src/content/split_view.rs",
        """        let dragging = cx.has_active_drag();
        div()
            .id("pane-drop-targets")""",
        """        let dragging = cx.has_active_drag();
        if !dragging {
            crate::content::web_slot::DEMO_CARD.set(None);
        }
        div()
            .id("pane-drop-targets")""",
    )


def split_anywhere():
    split = "crates/ardia-ui/src/content/split_view.rs"
    path = Path(split)
    data = path.read_text()
    start = data.index(
        "        } else if on_page && self.tears_off && self.ctx.recent.len() > 1"
    )
    end = data.index("    }\n}\n\nimpl RenderOnce for PaneDropTargets", start)
    path.write_text(
        data[:start]
        + """        } else if on_page && self.panes.len() <= 1 {
            let (x, _) = crate::scale::logical_point(window.mouse_position());
            let nearest = drop_rules(&self.ctx, &self.panes, tab).and_then(|rules| {
                let (anchor, pane) = rules.candidates.into_iter().next()?;
                Some(PaneDrop {
                    tab: anchor,
                    side: if x - self.area.x < pane.x + pane.w / 2.0 {
                        PaneDropSide::Left
                    } else {
                        PaneDropSide::Right
                    },
                })
            });
            if let Some(target) = nearest {
                self.emit
                    .send(Msg::Stores(drop_actions(tab, &target)), window, cx);
            }
        }
"""
        + data[end:]
    )


def show_page_previews():
    mock = "crates/ardia-ui/src/mock.rs"
    change(
        mock,
        "impl UiHost for MockUiHost {",
        """pub static DEMO_PREVIEWS: std::sync::OnceLock<
    fn(&BrowserState, &TabId) -> Option<Arc<Image>>,
> = std::sync::OnceLock::new();

impl UiHost for MockUiHost {
    fn tab_preview(&self, tab_id: &TabId, _priority: bool) -> Option<Arc<Image>> {
        DEMO_PREVIEWS.get()?(&self.store.snapshot(), tab_id)
    }
""",
    )


def keep_tabs_in_window():
    change(
        "crates/ardia-ui/src/sidebar/strip_drag.rs",
        """                let source = c.windows.get(window)?;
                Some(Release::Outside {
                    tab,
                    at: (point.0 - source.x, point.1 - source.y),
                })""",
        "                None",
    )
    change(
        "crates/ardia-ui/src/window/commands.rs",
        "        if source.kind != WindowKind::Main\n            || tabs.is_empty()",
        "        if DEMO_WINDOW_ONLY\n            || source.kind != WindowKind::Main\n            || tabs.is_empty()",
    )
    commands = Path("crates/ardia-ui/src/window/commands.rs")
    commands.write_text(commands.read_text() + "\nconst DEMO_WINDOW_ONLY: bool = true;\n")


def prepare():
    change("Cargo.toml", "members = [", 'members = [\n  "crates/web-demo",')
    change("crates/ardia-ui/src/lib.rs", "pub mod shell_widgets;", "")
    change("crates/ardia-platform/src/native.rs", "OsKind::Linux", "OsKind::Mac")
    shell = Path("crates/ardia-shell")
    (shell / "src/lib.rs").write_text(
        "mod diagnostics;\npub use diagnostics::{ConsoleLevel, ConsoleLine};\n"
    )
    for dep in ("rquickjs", "oxc"):
        manifest = shell / "Cargo.toml"
        manifest.write_text(
            re.sub(rf"^{dep} = .*\n", "", manifest.read_text(), flags=re.MULTILINE)
        )
    engine = Path("crates/ardia-engine")
    (engine / "build.rs").unlink()
    change(engine / "Cargo.toml", 'build = "build.rs"', "build = false")
    services = (engine / "src/services.rs").read_text()
    command = services[
        services.rindex(
            "#[derive", 0, services.index("pub enum DownloadCommand")
        ) : services.index("mod extensions;")
    ]
    (engine / "src/lib.rs").write_text("pub mod types;\npub use types::*;\n" + command)
    slot = "crates/ardia-ui/src/content/web_slot.rs"
    change(
        slot,
        "impl PageSlots {",
        """pub static DEMO_SLOTS: std::sync::OnceLock<fn(&dyn crate::UiHost, &[(TabId, Rect)], &[(TabId, PageHole)], f32)> = std::sync::OnceLock::new();

impl PageSlots {""",
    )
    change(
        slot,
        "            host.page_slots(id, measured.frames, holes);",
        """            if let Some(mount) = DEMO_SLOTS.get() {
                mount(host.as_ref(), &measured.frames, &holes, window.scale_factor());
            }
            host.page_slots(id, measured.frames, holes);""",
    )
    show_drop_preview()
    keep_page_sizes()
    show_page_previews()
    keep_tabs_in_window()
    lift_drag_card()
    split_anywhere()
    for name in (
        "ui",
        "theme",
        "state",
        "profile",
        "flight-recorder",
        "sync-merge",
        "telemetry",
        "shell",
        "platform",
        "browsing-core",
        "omnibox",
    ):
        package = Path("crates/ardia-" + name)
        for source in (package / "src").rglob("*.rs"):
            data = source.read_text()
            if "std::time::" in data:
                source.write_text(data.replace("std::time::", "web_time::"))
        with (package / "Cargo.toml").open("a") as manifest:
            manifest.write('\n[dependencies.web-time]\nversion = "1.1"\n')

    change(
        "crates/ardia-telemetry/src/gate.rs",
        "try_write_until(deadline)",
        "try_write_for(deadline.saturating_duration_since(Instant::now()))",
    )
    change(
        "crates/ardia-telemetry/src/native_crash.rs",
        "web_time::UNIX_EPOCH",
        "std::time::UNIX_EPOCH",
    )
    downloads = Path("crates/ardia-state/src/downloads.rs")
    data = downloads.read_text()
    downloads.write_text(
        data[: data.index("    fn with_id(")]
        + """
    pub fn of(_: &str) -> Option<FileIdentity> { None }
    pub fn of_regular_file_without_following(_: &str) -> Option<FileIdentity> {
        None
    }

"""
        + data[data.index("    pub fn same_file(") :]
    )

    for source in ("store.rs", "store/flush.rs"):
        file = Path("crates/ardia-state/src") / source
        data = file.read_text()
        for deadline in ("deadline", "due"):
            data = data.replace(
                f"wait_until(&mut queue, {deadline})",
                f"wait_for(&mut queue, {deadline}.saturating_duration_since(web_time::Instant::now()))",
            )
        file.write_text(data)

    motion = Path("crates/ardia-ui/src/sidebar/group_list/motion.rs")
    data = motion.read_text().replace("pub at: Instant,", "pub at: Option<Instant>,")
    data = data.replace(
        "at: crate::sidebar::motion_clock::now() - Duration::from_secs(1),", "at: None,"
    )
    data = data.replace(
        "self.at = crate::sidebar::motion_clock::now() - span;", "self.at = None;"
    )
    data = data.replace(
        "at: crate::sidebar::motion_clock::now() - elapsed,",
        "at: crate::sidebar::motion_clock::now().checked_sub(elapsed),",
    )
    data = data.replace(
        "at: crate::sidebar::motion_clock::now(),",
        "at: Some(crate::sidebar::motion_clock::now()),",
    )
    for name in ("self", "fold"):
        data = data.replace(
            f"crate::sidebar::motion_clock::since({name}.at)",
            f"{name}.at.map_or(Duration::MAX, crate::sidebar::motion_clock::since)",
        )
    motion.write_text(data)


if __name__ == "__main__":
    repo = Path(sys.argv[1]).resolve()
    stage = Path(sys.argv[2]).resolve()
    stage.mkdir(parents=True, exist_ok=False)
    os.chdir(stage)
    with subprocess.Popen(
        [
            "git",
            "-C",
            repo,
            "archive",
            REVISION,
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            "crates",
            "third_party/gpui",
            "packages/core-rs",
            "packages/core",
            "spec",
            "version.env",
        ],
        stdout=subprocess.PIPE,
    ) as archive:
        subprocess.run(["tar", "-x"], stdin=archive.stdout, check=True)
        if archive.wait():
            raise SystemExit("Unable to export pinned Ardia sources")
    metadata = json.loads(
        subprocess.check_output(
            [
                "cargo",
                "metadata",
                "--locked",
                "--format-version",
                "1",
                "--filter-platform",
                "wasm32-unknown-unknown",
            ]
        )
    )
    web = next(
        Path(pkg["manifest_path"]).parent
        for pkg in metadata["packages"]
        if pkg["name"] == "gpui_web"
    )
    prepare()
    web_platform.adapt(web)
    shutil.copytree(DEMO, "crates/web-demo")
    for name in ("ui", "engine", "theme", "state"):
        change(
            "crates/web-demo/Cargo.toml",
            f"\n{name}.workspace = true",
            f'\n{name} = {{ package = "ardia-{name}", path = "../ardia-{name}" }}',
        )
