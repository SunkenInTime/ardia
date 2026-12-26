macro_rules! page_script {
    ($left_out:literal) => {
        concat!(
            "(function (post) {",
            include_str!(
                "../../../engine/ardiacore-desktop/src/ardia/desktop/renderer/favicon_links.js"
            ),
            r#"(url => post("faviconLinks", JSON.stringify({url}))); return "#,
            include_str!("page_script.js"),
            "(post, ",
            $left_out,
            "); })"
        )
    };
}

pub const PAGE_SCRIPT: &str = page_script!("{}");
pub const LINUX_PAGE_SCRIPT: &str = page_script!("{ peek: true, theme: true }");
pub const WINDOWS_PAGE_SCRIPT: &str =
    page_script!("{ peek: true, theme: true, passwordReveal: true }");

pub fn offer_page_script(engine: &dyn crate::BrowserEngine, script: &str) {
    if let Err(problem) = engine.set_page_script(Some(script)) {
        log::warn!("the engine didn't take the page script: {problem}");
    }
}

pub fn page_script_block(start: &str, end: &str) -> &'static str {
    let line_start = |at: usize| {
        PAGE_SCRIPT[..at]
            .rfind('\n')
            .map_or(0, |newline| newline + 1)
    };
    let Some(from) = PAGE_SCRIPT.find(start).map(line_start) else {
        return "";
    };
    let to = PAGE_SCRIPT[from..]
        .find(end)
        .map_or(from, |at| line_start(from + at));
    &PAGE_SCRIPT[from..to]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_script_is_the_page_channel_function() {
        assert!(PAGE_SCRIPT.starts_with("(function (post) {"));
        assert!(PAGE_SCRIPT.trim_end().ends_with("})"));
        assert!(PAGE_SCRIPT.contains("return receive;"));
        assert!(
            !PAGE_SCRIPT
                .lines()
                .any(|line| line.trim_start().starts_with("//"))
        );
        assert!(!PAGE_SCRIPT.contains("/*"));
    }

    #[test]
    fn each_desktop_script_leaves_out_only_what_its_engine_does_itself() {
        assert!(PAGE_SCRIPT.ends_with("(post, {}); })"));
        assert!(LINUX_PAGE_SCRIPT.ends_with("(post, { peek: true, theme: true }); })"));
        assert!(
            WINDOWS_PAGE_SCRIPT
                .ends_with("(post, { peek: true, theme: true, passwordReveal: true }); })")
        );
        for name in ["peek", "theme", "passwordReveal"] {
            assert!(PAGE_SCRIPT.contains(&format!("leftOut.{name}")));
        }
        for script in [LINUX_PAGE_SCRIPT, WINDOWS_PAGE_SCRIPT] {
            assert!(script.len() < 1024 * 1024);
        }
    }

    #[test]
    fn page_script_blocks_run_from_the_start_line_up_to_the_end_line() {
        let kit = page_script_block(
            "const fieldProviderKit = (env) => {",
            "const nativeMutationObserver",
        );
        assert!(kit.starts_with("  const fieldProviderKit = (env) => {\n"));
        assert!(kit.ends_with("    };\n  };\n"));
        assert_eq!(page_script_block("no such start", "return receive;"), "");
        assert_eq!(page_script_block("(function (post) {", "no such end"), "");
    }

    #[test]
    fn command_wheel_lets_sideways_scrolls_and_pinches_through_without_disarming() {
        let script_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/page_script.js");
        let harness = r#"
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
const script = readFileSync(process.argv[1], "utf8");
const start = script.indexOf("    const getterOf = (proto, name) =>");
const end = script.indexOf("  handlers.config = (config) =>");
assert.ok(start > 0 && end > start);
const block = script.slice(script.lastIndexOf("  try {", start), end);
const sent = [];
const listeners = new Set();
class Event {
  constructor({ cancelable = true } = {}) {
    this._cancelable = cancelable;
    this._prevented = false;
  }
  get cancelable() { return this._cancelable; }
  get defaultPrevented() { return this._prevented; }
  preventDefault() { if (this._cancelable) this._prevented = true; }
}
class MouseEvent extends Event {
  constructor(init = {}) { super(init); this._meta = !!init.metaKey; this._ctrl = !!init.ctrlKey; }
  get metaKey() { return this._meta; }
  get ctrlKey() { return this._ctrl; }
}
class WheelEvent extends MouseEvent {
  constructor(init = {}) { super(init); this._deltaY = init.deltaY ?? 0; }
  get deltaY() { return this._deltaY; }
}
class EventTarget {
  addEventListener(type, fn) { if (type === "wheel") listeners.add(fn); }
  removeEventListener(type, fn) { if (type === "wheel") listeners.delete(fn); }
}
const window = new EventTarget();
const handlers = Object.create(null);
const apply = Reflect.apply;
const guard = (fn) => function () { try { return apply(fn, this, arguments); } catch (e) {} };
const send = (kind, data) => sent.push({ kind, data });
runInNewContext(block, { window, handlers, apply, guard, send, Event, MouseEvent, WheelEvent, EventTarget, Object, Reflect });
const wheel = ({ deltaY, cancelable = true, metaKey = true, ctrlKey = false }) => {
  const e = new WheelEvent({ deltaY, cancelable, metaKey, ctrlKey });
  for (const fn of [...listeners]) fn.call(window, e);
  return e;
};
handlers.commandWheel({ armed: true });
const horizontal = wheel({ deltaY: 0 });
assert.equal(horizontal.defaultPrevented, false);
assert.equal(listeners.size, 1);
assert.deepEqual(sent, []);
const vertical = wheel({ deltaY: -24 });
assert.equal(vertical.defaultPrevented, true);
assert.deepEqual(JSON.parse(JSON.stringify(sent)), [{ kind: "commandWheel", data: { handled: false, dy: -24 } }]);
sent.length = 0;
for (let i = 0; i < 20; i++) assert.equal(wheel({ deltaY: -3, ctrlKey: true }).defaultPrevented, false);
assert.deepEqual(sent, []);
assert.equal(listeners.size, 1);
handlers.commandWheel({ armed: true, control: true });
assert.equal(listeners.size, 1);
assert.equal(wheel({ deltaY: -24, ctrlKey: true }).defaultPrevented, true);
assert.equal(sent.length, 1);
handlers.commandWheel({ armed: true, control: false });
assert.equal(wheel({ deltaY: -3, ctrlKey: true }).defaultPrevented, false);
assert.equal(sent.length, 1);
const plain = wheel({ deltaY: 12, metaKey: false });
assert.equal(plain.defaultPrevented, false);
assert.equal(listeners.size, 0);
"#;
        let output = std::process::Command::new("node")
            .args(["--input-type=module", "-e", harness])
            .arg(&script_path)
            .output()
            .expect("node runs page_script commandWheel check");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn page_script_resists_url_href_and_regexp_exec_overrides() {
        let test_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/page_script.test.mjs");
        let output = std::process::Command::new("node")
            .args(["--test"])
            .arg(&test_path)
            .output()
            .expect("node runs page_script override regression tests");
        assert!(
            output.status.success(),
            "stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
