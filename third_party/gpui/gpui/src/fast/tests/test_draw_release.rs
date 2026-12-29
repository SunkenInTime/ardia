use crate::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    TestAppContext, Window, div,
};

struct FocusedItem {
    shown: bool,
}

impl Render for FocusedItem {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let item = self.shown.then(|| {
            let focus =
                window.use_keyed_state("item", cx, |_, cx| cx.focus_handle().tab_stop(true));
            div().track_focus(focus.read(cx))
        });
        div().children(item)
    }
}

#[crate::test]
fn removing_the_focused_element_blurs_the_window_in_the_same_update(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| FocusedItem { shown: true });
    cx.update_window(window.into(), |_, window, cx| {
        window.focus_next(cx);
        window.draw(cx).clear(cx);
        assert!(window.focused(cx).is_some());
    })
    .unwrap();

    window
        .update(cx, |item, _, cx| {
            item.shown = false;
            cx.notify();
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.focused(cx).is_none());
    })
    .unwrap();
}
