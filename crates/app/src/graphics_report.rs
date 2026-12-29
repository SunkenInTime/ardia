use gpui::{App, GpuFrameFailures};

pub(crate) fn lines(cx: &mut App) -> String {
    let windows = cx.active_window().into_iter().chain(cx.windows());
    windows
        .collect::<Vec<_>>()
        .into_iter()
        .find_map(|handle| {
            handle
                .update(cx, |_, window, _| {
                    let graphics = window.gpu_specs()?;
                    Some(describe(
                        &graphics.device_name,
                        window.gpu_frame_failures().as_ref(),
                    ))
                })
                .ok()
                .flatten()
        })
        .unwrap_or_else(|| describe("", None))
}

fn describe(name: &str, failures: Option<&GpuFrameFailures>) -> String {
    let name = match name.trim() {
        "" => "unknown",
        name => name,
    };
    let failed = failures.map_or_else(String::new, |failures| match &failures.last {
        Some(last) => format!(
            "\nfailed frames: {}, last error: {}",
            failures.count,
            last.split_whitespace().collect::<Vec<_>>().join(" ")
        ),
        None => "\nfailed frames: none".to_owned(),
    });
    format!("graphics: {name}{failed}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_the_graphics_card_and_the_frames_it_failed() {
        let failed = |count, last: Option<&str>| GpuFrameFailures {
            count,
            last: last.map(str::to_owned),
        };
        for (name, failures, expected) in [
            ("", None, "graphics: unknown"),
            ("  ", None, "graphics: unknown"),
            ("AMD Radeon", None, "graphics: AMD Radeon"),
            (
                "Intel Iris Plus Graphics",
                Some(failed(0, None)),
                "graphics: Intel Iris Plus Graphics\nfailed frames: none",
            ),
            (
                "Intel Iris Plus Graphics",
                Some(failed(
                    812,
                    Some("MTLCommandBufferErrorDomain 2:\nCaused GPU Hang Error"),
                )),
                "graphics: Intel Iris Plus Graphics\nfailed frames: 812, last error: MTLCommandBufferErrorDomain 2: Caused GPU Hang Error",
            ),
        ] {
            assert_eq!(describe(name, failures.as_ref()), expected);
        }
    }
}
