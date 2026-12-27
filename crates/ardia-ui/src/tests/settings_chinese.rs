use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use ardia_state::Action;
use ardia_state::live::{GithubSessionStatus, LiveState};
use ardia_state::settings::SettingsPatch;
use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, NoopTextSystem,
    Pixels, PlatformTextSystem, RenderGlyphParams, Result, Size, TestAppContext, TestDispatcher,
    TextRenderingMode,
};

use super::a11y_scenes::pane;
use crate::UiHost;
use crate::mock::MockUiHost;
use crate::settings::rows::Pane;

struct ShapedLines {
    noop: NoopTextSystem,
    lines: Mutex<Vec<String>>,
}

impl PlatformTextSystem for ShapedLines {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.noop.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.noop.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        self.noop.font_id(descriptor)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.noop.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        self.noop.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        self.noop.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.noop.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        self.noop.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.noop.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.lines
            .lock()
            .expect("the shaped lines")
            .push(text.to_owned());
        self.noop.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.noop.recommended_rendering_mode(font_id, font_size)
    }
}

fn shaped_in_simplified_chinese(shown: Pane, prepare: impl FnOnce(&MockUiHost)) -> Vec<String> {
    shaped_after(|cx| {
        pane(cx, shown, |host| {
            choose_simplified_chinese(host);
            prepare(host);
        });
    })
}

fn choose_simplified_chinese(host: &MockUiHost) {
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new().set("language", "zh-Hans"),
        from_sync: false,
    });
}

fn shaped_after(show: impl FnOnce(&mut TestAppContext)) -> Vec<String> {
    let shaped = Arc::new(ShapedLines {
        noop: NoopTextSystem::new(),
        lines: Mutex::default(),
    });
    let mut cx =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, shaped.clone());
    show(&mut cx);
    cx.quit();
    crate::i18n::set(crate::i18n::Locale::English);
    std::mem::take(&mut *shaped.lines.lock().expect("the shaped lines"))
}

fn assert_reads(lines: &[String], chinese: &[&str], english: &[&str]) {
    let all = lines.join("\n");
    for wanted in chinese {
        assert!(
            lines.iter().any(|line| line == wanted),
            "{wanted:?} is missing from:\n{all}"
        );
    }
    for unwanted in english {
        assert!(
            !lines.iter().any(|line| line.starts_with(unwanted)),
            "{unwanted:?} is still in English in:\n{all}"
        );
    }
}

#[test]
fn the_import_headings_read_in_simplified_chinese() {
    use super::import_steps::{click, open, two_profiles};
    use crate::import::{PROFILES_NOTE, PROFILES_TITLE};
    let lines = shaped_after(|cx| {
        let (host, handle) = open(cx, two_profiles());
        choose_simplified_chinese(&host);
        click(cx, handle, "import-start");
    });
    assert_reads(
        &lines,
        &[
            "选择要导入的个人资料",
            "第一个会并入你选中的 Ardia 个人资料，其余会分别创建为新的个人资料。",
        ],
        &[PROFILES_TITLE, PROFILES_NOTE],
    );
}

#[test]
fn an_incomplete_import_reads_in_simplified_chinese() {
    use super::import_steps::{click, open, two_profiles};
    use crate::import::{INCOMPLETE_SUBTITLE, INCOMPLETE_TITLE};
    let lines = shaped_after(|cx| {
        let (host, handle) = open(cx, two_profiles());
        choose_simplified_chinese(&host);
        click(cx, handle, "import-start");
        click(cx, handle, "import-start");
        let mut progress = host.import_progress().expect("a run");
        for stage in &mut progress.stages {
            stage.state = crate::host_data::StageState::Failed("damaged".into());
        }
        progress.finished = true;
        host.set_import_progress(Some(progress));
        cx.executor().advance_clock(crate::import::DONE_DELAY * 2);
        cx.run_until_parked();
    });
    assert_reads(
        &lines,
        &["导入不完整", "部分数据未能导入。"],
        &[INCOMPLETE_TITLE, INCOMPLETE_SUBTITLE],
    );
}

#[test]
fn the_shortcuts_command_list_reads_in_simplified_chinese() {
    let lines = shaped_in_simplified_chinese(Pane::Shortcuts, |_| {});
    assert_reads(
        &lines,
        &[
            "新建标签页",
            "新建窗口",
            "重新打开关闭的标签页",
            "打开命令栏",
            "—",
            "切换到最近使用的标签页，并显示页面预览。",
        ],
        &[
            "New Tab",
            "New Window",
            "Reopen Closed Tab",
            "Open Command Bar",
            "None",
            "Also ",
            "Goes to your recent tabs",
        ],
    );
}

#[test]
fn the_automation_pane_reads_in_simplified_chinese() {
    let lines = shaped_in_simplified_chinese(Pane::Automations, |host| {
        let profile = host.store().snapshot().profile_order[0].clone();
        let mut live = LiveState::default();
        live.github_sessions.insert(
            profile.as_str().to_owned(),
            GithubSessionStatus::SignedIn {
                login: "octocat".into(),
            },
        );
        host.set_live(live);
    });
    assert_reads(
        &lines,
        &[
            "日历",
            "实时文件夹",
            "暂无实时文件夹",
            "已连接的账户",
            "链接路由",
            "暂无规则",
            "测试链接",
            "粘贴链接，例如 github.com/ardia",
        ],
        &[
            "Calendar",
            "Live folders",
            "No live folders yet",
            "Connected accounts",
            "Signed in on github.com",
            "Link routing",
            "Rules",
            "No rules yet",
            "Test a link",
            "Links no rule catches",
            "Apps that open links",
            "Paste a link",
        ],
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("octocat") && line.chars().any(crate::i18n::is_cjk)),
        "the GitHub account line is not translated:\n{}",
        lines.join("\n")
    );
}
