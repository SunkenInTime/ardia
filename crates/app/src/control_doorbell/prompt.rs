use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::control_doorbell::{PromptResult, Question, TITLE, shown_window_unavailable};
use crate::coordinator::AppCoordinator;

const ASK_LEVEL: gpui::PromptLevel = gpui::PromptLevel::Critical;
const CLOSING_LOOK: Duration = Duration::from_millis(50);
const CLOSING_LOOKS: usize = 100;

struct OpenPrompt {
    coordinator: std::sync::Weak<AppCoordinator>,
    window: gpui::AnyWindowHandle,
    fallback: Option<gpui::EntityId>,
    answering: gpui::Task<()>,
}

thread_local! {
    static OPEN_PROMPTS: std::cell::RefCell<HashMap<u64, OpenPrompt>> =
        std::cell::RefCell::new(HashMap::new());
}

fn settle_open_prompt(ask: u64, result: PromptResult) {
    let opened = OPEN_PROMPTS.with(|open| open.borrow_mut().remove(&ask));
    let Some(open) = opened else {
        return;
    };
    open.answering.detach();
    if let Some(coordinator) = open.coordinator.upgrade() {
        coordinator.answer_control_peer(ask, result);
    }
}

fn prompt_buttons(question: &Question) -> Vec<gpui::PromptButton> {
    let cancel = question.cancel_choice();
    question
        .titles()
        .into_iter()
        .enumerate()
        .map(|(index, title)| {
            if index == cancel {
                gpui::PromptButton::cancel(title)
            } else {
                gpui::PromptButton::new(title)
            }
        })
        .collect()
}

pub fn present(
    coordinator: &Arc<AppCoordinator>,
    question: Question,
    window: Option<state::WindowId>,
    cx: &mut gpui::App,
) {
    let ask = question.ask;
    let policy = coordinator.control_policy();
    let parent = (!shown_window_unavailable(coordinator.config().background, &policy))
        .then_some(window)
        .flatten()
        .and_then(|window| coordinator.gpui_window(&window));
    let buttons = prompt_buttons(&question);
    let message = question.message();
    let asked = parent.and_then(|handle| {
        handle
            .update(cx, |_, window, cx| {
                if window.has_open_dialog() {
                    return None;
                }
                let answer = window.prompt(ASK_LEVEL, TITLE, Some(&message), &buttons, cx);
                Some((answer, handle, window.active_prompt_id()))
            })
            .ok()
    });
    let (answer, window, fallback) = match asked {
        Some(Some(shown)) => shown,
        unasked => {
            let _counting = question.asked_under.enter();
            let result = if unasked.is_some() {
                PromptResult::Busy
            } else {
                PromptResult::Unshown
            };
            coordinator.answer_control_peer(ask, result);
            return;
        }
    };
    question.count_shown();
    let count = buttons.len();
    let carried = question.asked_under;
    let answering = cx.spawn(async move |cx| {
        let result = match answer.await {
            Ok(index) => PromptResult::Chose(Some(index).filter(|index| *index < count)),
            Err(_) if window.update(cx, |_, _, _| ()).is_ok() => PromptResult::Replaced,
            Err(_) => PromptResult::Chose(None),
        };
        let _counting = carried.enter();
        settle_open_prompt(ask, result);
    });
    OPEN_PROMPTS.with(|open| {
        open.borrow_mut().insert(
            ask,
            OpenPrompt {
                coordinator: Arc::downgrade(coordinator),
                window,
                fallback,
                answering,
            },
        );
    });
}

pub fn dismiss(ask: u64, cx: &mut gpui::App) {
    let Some(open) = OPEN_PROMPTS.with(|prompts| prompts.borrow_mut().remove(&ask)) else {
        return;
    };
    let OpenPrompt {
        coordinator,
        window,
        fallback,
        answering,
    } = open;
    let ended = move || {
        if let Some(coordinator) = coordinator.upgrade() {
            coordinator.answer_control_peer(ask, PromptResult::Chose(None));
        }
    };
    if let Some(id) = fallback {
        let _ = window.update(cx, |_, window, cx| window.dismiss_prompt(id, cx));
        return ended();
    }
    drop(answering);
    crate::counted::spawn_in_app(cx, async move |cx| {
        for _ in 0..CLOSING_LOOKS {
            let open = window.update(cx, |_, window, _| window.has_open_dialog());
            if !open.unwrap_or(false) {
                break;
            }
            cx.background_executor().timer(CLOSING_LOOK).await;
        }
        ended();
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_doorbell::tests::{
        ask_to_show, end_question, open_questions, queue_question, settling_rig_in, shown_count,
    };

    fn question(ask: u64, remember: bool) -> Question {
        Question {
            ask,
            name: "ardia".into(),
            signed_by: "Not signed".into(),
            path: "/usr/bin/ardia".into(),
            identifier: "ardia".into(),
            remember,
            deadline: 0.0,
            asked_under: crate::counted::carried(),
        }
    }

    #[gpui::test]
    fn a_question_counts_as_shown_only_when_a_window_draws_it(cx: &mut gpui::TestAppContext) {
        a_second_question_is_not_shown(cx, false);
    }

    #[gpui::test]
    fn a_question_never_waits_behind_a_native_dialog(cx: &mut gpui::TestAppContext) {
        a_second_question_is_not_shown(cx, true);
    }

    fn a_second_question_is_not_shown(cx: &mut gpui::TestAppContext, native: bool) {
        let _scope = crate::control_scope::ControlScope::isolated();
        let _started = crate::telemetry::test_client::start_isolated(true);
        let (app, _) = settling_rig_in(None);
        if !native {
            cx.update(|cx| cx.set_prompt_builder(gpui::fallback_prompt_renderer));
        }
        let id = state::WindowId::new("w");
        let window: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
        app.bridge.lock().gpui.insert(id.clone(), window);
        let show = |ask, window| {
            let _ = shown_count();
            let question = ask_to_show(&app, question(ask, true));
            cx.update(|cx| present(&app, question, window, cx));
            cx.run_until_parked();
            shown_count()
        };
        assert_eq!(show(1, None), 0, "no window can show it");
        assert_eq!(show(2, Some(id.clone())), 1, "the window draws it");
        assert_eq!(show(3, Some(id)), 0, "another question is open there");
    }

    #[gpui::test]
    fn a_question_that_ended_leaves_the_window_free_for_the_next_one(
        cx: &mut gpui::TestAppContext,
    ) {
        let _scope = crate::control_scope::ControlScope::isolated();
        for native in [true, false] {
            let (app, _) = settling_rig_in(None);
            if !native {
                cx.update(|cx| cx.set_prompt_builder(gpui::fallback_prompt_renderer));
            }
            let id = state::WindowId::new("w");
            let window: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
            app.bridge.lock().gpui.insert(id.clone(), window);
            let asking = |cx: &mut gpui::TestAppContext| {
                window
                    .update(cx, |_, window, _| window.has_open_dialog())
                    .expect("the window is open")
            };
            let until_answered = Question {
                deadline: f64::MAX,
                ..question(1, true)
            };
            queue_question(&app, until_answered.clone());
            cx.update(|cx| present(&app, until_answered, Some(id.clone()), cx));
            cx.run_until_parked();
            assert!(asking(cx), "native: {native}");
            end_question(&app, 1);
            cx.update(|cx| dismiss(1, cx));
            cx.run_until_parked();
            assert!(!asking(cx), "native: {native}: the question went away");
            assert_eq!(open_questions(&app).0, None, "native: {native}");
            let next = question(2, true);
            cx.update(|cx| present(&app, next, Some(id), cx));
            cx.run_until_parked();
            assert!(asking(cx), "native: {native}: the next one shows");
        }
    }

    #[test]
    fn the_desktop_prompt_offers_the_mac_choices_and_enter_never_lets_a_program_in() {
        for remember in [true, false] {
            let question = question(1, remember);
            let buttons = prompt_buttons(&question);
            let labels: Vec<&str> = buttons.iter().map(|b| b.label().as_ref()).collect();
            assert_eq!(labels, question.titles());
            let cancels: Vec<usize> = (0..buttons.len())
                .filter(|&index| buttons[index].is_cancel())
                .collect();
            assert_eq!(cancels, vec![question.cancel_choice()]);
            assert_eq!(
                gpui::default_prompt_answer(ASK_LEVEL, &buttons),
                question.cancel_choice()
            );
        }
    }
}
