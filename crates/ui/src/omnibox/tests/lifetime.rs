use super::*;

#[gpui::test]
fn reopening_the_hero_restores_text_without_resuming_an_old_composition(
    cx: &mut gpui::TestAppContext,
) {
    let (state, _, id, _) = start_world();
    let tab = &state.active_tab(id.as_str()).unwrap().id;
    cx.add_empty_window().update(|window, cx| {
        let mut panel = CommandPanel::new(cx);
        panel.open_hero(&state, tab, InputStyle::default(), window, cx);
        panel.input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "に", None, window, cx);
        });
        panel.refresh(&state, &id, Edit::default(), 0, cx);
        panel.close_hero(cx);
        window.blur(cx);
        panel.open_hero(&state, tab, InputStyle::default(), window, cx);
        panel.input.update(cx, |input, cx| {
            assert_eq!(input.text(), "に");
            input.replace_text_in_range(None, "x", window, cx);
            assert_eq!(input.text(), "にx");
        });
    });
}

#[gpui::test]
fn a_new_address_session_selects_even_an_identical_marked_address(cx: &mut gpui::TestAppContext) {
    let (state, _, _, _) = start_world();
    cx.add_empty_window().update(|window, cx| {
        let mut panel = CommandPanel::new(cx);
        let address = "example.test";
        let open = |panel: &mut CommandPanel, window: &mut Window, cx: &mut gpui::App| {
            panel.prepare(
                &state,
                PanelRequest {
                    text: address,
                    new_tab: None,
                    placement: CommandBarPlacementState::Field,
                    style: InputStyle::default(),
                },
                window,
                cx,
            );
        };
        open(&mut panel, window, cx);
        panel.input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(Some(8..12), "test", None, window, cx);
            assert_eq!(input.marked_text_range(window, cx), Some(8..12));
        });
        panel.close();
        open(&mut panel, window, cx);
        panel.input.update(cx, |input, cx| {
            assert_eq!(input.selection(), 0..address.len());
            assert_eq!(input.marked_text_range(window, cx), None);
        });
    });
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Tab,
    Enter,
    Escape,
    Blur,
    Commit,
    Unmark,
    Cancel,
    Dismiss,
    Reopen,
    EditBack,
}

#[gpui::test]
fn suggestion_and_composition_lifetimes_across_all_three_step_traces(
    cx: &mut gpui::TestAppContext,
) {
    use Step::*;
    let (state, _, id, _) = start_world();
    let tab = &state.active_tab(id.as_str()).unwrap().id;
    let engine = provider_queries::window_search_engine(&state, &id);
    let steps = [
        Tab, Enter, Escape, Blur, Commit, Unmark, Cancel, Dismiss, Reopen, EditBack,
    ];
    let visual = cx.add_empty_window();
    for code in 0..steps.len().pow(3) {
        let trace = [0, 1, 2].map(|n| steps[code / steps.len().pow(n) % steps.len()]);
        visual.update(|window, cx| {
            let mut panel = CommandPanel::new(cx);
            panel.open_hero(&state, tab, InputStyle::default(), window, cx);
            panel.input.update(cx, |input, cx| {
                input.replace_and_mark_text_in_range(None, "に", None, window, cx);
            });
            panel.refresh(&state, &id, Edit::default(), 0, cx);
            let ask = panel.begin_remote(&state, &id).unwrap();
            let round = panel.begin_provider_round();
            panel.defer_rows();
            let mut marked = true;
            let mut current = true;
            let mut queued = Vec::new();
            for step in trace {
                match step {
                    Tab if current => {
                        panel.tab_key(&state, &id, false, 0, cx);
                        queued.push(PanelKey::Tab);
                    }
                    Enter if current => {
                        assert_eq!(
                            panel.enter(false, false, false, false, &engine, cx),
                            Outcome::Stay
                        );
                        queued.push(PanelKey::Enter {
                            meta: false,
                            alt: false,
                            shift: false,
                            ctrl: false,
                        });
                    }
                    Blur => {
                        window.blur(cx);
                        assert!(!panel.input.read(cx).is_focused(window));
                        panel.focus_hero(false, window, cx);
                    }
                    Escape => {
                        assert_eq!(panel.escape(&state, &id, 0, cx), Outcome::Stay);
                        current = false;
                        marked = false;
                    }
                    Unmark => {
                        panel
                            .input
                            .update(cx, |input, cx| input.unmark_text(window, cx));
                        marked = false;
                    }
                    Dismiss => {
                        panel.close_hero(cx);
                        window.blur(cx);
                        current = false;
                        break;
                    }
                    Commit | Cancel if marked => {
                        let text = if matches!(step, Commit) { "日" } else { "" };
                        panel.input.update(cx, |input, cx| {
                            input.replace_text_in_range(None, text, window, cx)
                        });
                        panel.refresh(&state, &id, Edit::default(), 0, cx);
                        panel.begin_remote(&state, &id);
                        panel.begin_provider_round();
                        assert_eq!(panel.typed(), text);
                        current = false;
                        marked = false;
                    }
                    EditBack => {
                        for text in ["other", "に"] {
                            panel
                                .input
                                .update(cx, |input, cx| input.set_text(text, false, cx));
                            panel.refresh(&state, &id, Edit::default(), 0, cx);
                            panel.begin_remote(&state, &id);
                            panel.begin_provider_round();
                        }
                        current = false;
                        marked = false;
                    }
                    Reopen => {
                        let saved = panel.typed().to_owned();
                        panel.close_hero(cx);
                        assert!(panel.resume_index(&state, &id, cx).is_none());
                        panel.open_hero(&state, tab, InputStyle::default(), window, cx);
                        assert_eq!(panel.typed(), saved);
                        current = false;
                        marked = false;
                    }
                    _ => {}
                }
                panel.input.update(cx, |input, cx| {
                    assert!(input.is_focused(window));
                    assert_eq!(
                        input.marked_text_range(window, cx).is_some(),
                        marked,
                        "{trace:?}"
                    );
                });
            }
            let answer = ProviderAnswer {
                id: "hook:test".into(),
                query: "に".into(),
                rows: vec![],
                round,
            };
            assert_eq!(panel.take_provider_rows(answer, &state, &id, 0, cx), None);
            panel.take_remote(&ask, Some(r#"["に",["にほん"]]"#), &state, &id, 0, cx);
            assert_eq!(
                panel.provider_rows.contains_key("hook:test"),
                current,
                "{trace:?}"
            );
            assert_eq!(!panel.remote.is_empty(), current, "{trace:?}");
            assert_eq!(
                panel.resume_index(&state, &id, cx),
                current.then_some(queued),
                "{trace:?}"
            );
            panel.input.update(cx, |input, cx| {
                assert_eq!(input.is_focused(window), panel.is_open(), "{trace:?}");
                if panel.is_open() {
                    assert_eq!(
                        input.marked_text_range(window, cx).is_some(),
                        marked,
                        "{trace:?}"
                    );
                }
            });
        });
    }
}
