import shutil
from pathlib import Path


def adapt(source):
    web = Path("third_party/gpui/gpui_web")
    shutil.copytree(source, web)
    file = Path("Cargo.toml")
    root = file.read_text().replace(
        "[workspace.dependencies]",
        """[workspace.dependencies]
unicode-script = "0.5"
unicode-segmentation = "1"
scheduler = { git = "https://github.com/longbridge/gpui-fast", rev = "5ac1f03aa1d9a570159c06db4996f35de1e1a1ba" }
http_client = { git = "https://github.com/longbridge/gpui-fast", rev = "5ac1f03aa1d9a570159c06db4996f35de1e1a1ba" }
gpui_wgpu = { path = "third_party/gpui/gpui_wgpu" }
async-channel = { version = "2.5", default-features = false }
wasm-bindgen = "0.2"
wasm-bindgen-futures = "0.4"
web-time = "1.1"
console_error_panic_hook = "0.1"
js-sys = "0.3"
raw-window-handle = "0.6"
web-sys = "0.3"
wasm_thread = { git = "https://github.com/zed-industries/wasm_thread", rev = "0cf96c7708dfb97ccf3da50347e25edcf75d6937", version = "0.3", features = ["es_modules"] }""",
    )
    file.write_text(
        root.replace(
            '[patch."https://github.com/longbridge/gpui-fast"]',
            '[patch."https://github.com/longbridge/gpui-fast"]\ngpui_web = { path = "third_party/gpui/gpui_web" }',
        )
    )
    window = web / "src/window.rs"
    data = window.read_text().replace(
        "signal_at: None,", "signal_at: None, target_presented_at: None,"
    )
    data = data.replace(
        "fn draw(&self, scene: &Scene) {", "fn draw(&self, scene: &Scene) -> bool {"
    )
    window.write_text(data.replace("renderer.draw(scene);", "renderer.draw(scene)"))
    events = web / "src/events.rs"
    data = events.read_text().replace(
        "let keystroke = Keystroke {",
        "let keystroke = Keystroke { shift_consumed: false,",
    )
    start = data.index("    fn register_wheel(")
    end = data.index("    fn register_context_menu(", start)
    wheel = data[start:end].replace("event.prevent_default();", "")
    wheel = wheel.replace("this.dispatch_input(", "let result = this.dispatch_input(")
    wheel = wheel.replace(
        "source: ScrollSource::Pointer,\n            }));",
        """source: ScrollSource::Pointer,
                gesture_phase: gpui::ScrollPhase::None,
                momentum_phase: gpui::ScrollPhase::None,
                direction_inverted_from_device: false,
                timestamp: Some(std::time::Duration::from_secs_f64(event.time_stamp() / 1000.0)),
            }));
            if event.delta_x().abs() > event.delta_y().abs() || result.is_some_and(|r| !r.propagate || r.default_prevented || r.invalidated) {
                event.prevent_default();
            }""",
    )
    events.write_text(data[:start] + wheel + data[end:])
    follow_fingers(events)


def follow_fingers(events):
    data = events.read_text()
    old = """                gesture_phase: gpui::ScrollPhase::None,
                momentum_phase: gpui::ScrollPhase::None,"""
    if data.count(old) != 1:
        raise ValueError("Unexpected wheel handler")
    data = data.replace(
        old,
        """                gesture_phase: match demo_phase {
                    1 => gpui::ScrollPhase::Began,
                    2 => gpui::ScrollPhase::Changed,
                    3 => gpui::ScrollPhase::Ended,
                    _ => gpui::ScrollPhase::None,
                },
                momentum_phase: match demo_phase {
                    4 => gpui::ScrollPhase::Changed,
                    5 => gpui::ScrollPhase::Ended,
                    _ => gpui::ScrollPhase::None,
                },""",
    )
    events.write_text(
        data.replace(
            "            let delta_mode = event.delta_mode();",
            """            let demo_phase = js_sys::Reflect::get(event.as_ref(), &"ardiaPhase".into())
                .ok()
                .and_then(|phase| phase.as_f64())
                .unwrap_or_default() as u8;
            let delta_mode = event.delta_mode();""",
        )
    )
