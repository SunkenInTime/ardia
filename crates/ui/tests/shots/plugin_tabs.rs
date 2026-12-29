use super::*;

const TAB_FACES_SHELL: &str = r##"
import { NativeSlot, PinnedFolder, PinnedTile, StripTab, TabGroup, TabHoverCard, TabRow } from "ardia/widgets";
export default function Faces(_props: any, _cx: any) {
  const mail = { url: "https://mail.example/", title: "Mail", favicon: null, unreadCount: 3 };
  const chat = { url: "https://chat.example/a", title: "Chat", favicon: null, audible: true };
  const notes = { url: "https://notes.example/", title: "Notes", favicon: null, active: true };
  const docs = { url: "https://docs.example/", title: "Docs", favicon: null, discarded: true };
  const news = { url: "https://news.example/", title: "News", favicon: null };
  const music = { url: "https://music.example/", title: "Music", favicon: null };
  const maps = { url: "https://maps.example/", title: "Maps", favicon: null };
  return (
    <div class="flex flex-row size-full">
      <div class="w-64 h-full relative"><NativeSlot name="sidebar.root" /></div>
      <div class="w-64 h-full flex flex-col gap-2 p-2">
        <div class="flex flex-row gap-2">
          <PinnedTile {...mail} width={56} />
          <PinnedTile {...chat} width={56} />
          <PinnedTile {...notes} width={56} />
        </div>
        <div class="flex flex-row gap-2">
          <PinnedFolder members={[news, music]} width={56} />
          <PinnedFolder members={[news, music, maps]} open width={56} />
          <PinnedFolder members={[notes, news]} width={56} />
        </div>
        <TabRow {...notes} />
        <TabRow {...docs} />
        <TabRow {...chat} depth={1} loading />
        <TabGroup title="Work" color="blue">
          <TabRow {...docs} />
          <TabRow {...maps} />
        </TabGroup>
        <TabGroup title="Later" open={false} />
        <div class="flex flex-row">
          <StripTab {...notes} width={150} />
          <StripTab {...mail} width={120} />
          <StripTab {...docs} width={40} />
        </div>
      </div>
      <div class="w-72 h-full flex flex-col gap-2 p-2">
        <TabHoverCard
          {...maps}
          actions={[
            { id: "pin", icon: "pin", label: "Pin" },
            { id: "bookmark", icon: "bookmark", label: "Bookmark" },
            { id: "split", icon: "rectangle.split.2x1", label: "Split" },
          ]}
        />
        <TabHoverCard
          {...docs}
          homeUrl="https://docs.example/start"
          actions={[
            { id: "pin", icon: "pin.slash", label: "Unpin" },
            { id: "bookmark", icon: "bookmark.fill", label: "Bookmark", active: true },
            { id: "reset", icon: "arrow.uturn.backward", label: "Reset" },
          ]}
        />
      </div>
    </div>
  );
}
"##;

pub(super) fn shoot_plugin_tab_faces() {
    use gpui::AppContext;
    use shell::{MemorySource, MountSpec, RuntimeConfig, ShellRuntime, ShellView};
    use ui::chrome_slots::{self, Composition, SlotId, view_contribution};
    let wait = std::time::Duration::from_secs(30);
    for (appearance, minimalism) in [
        ("light", false),
        ("dark", false),
        ("light", true),
        ("dark", true),
    ] {
        let mut shot = Shot::open(|host, window| {
            for (url, title) in [
                ("https://mail.example/", "Mail"),
                ("https://chat.example/a", "Chat"),
                ("https://notes.example/", "Notes"),
                ("https://docs.example/", "Docs"),
                ("https://news.example/", "News"),
                ("https://music.example/", "Music"),
                ("https://maps.example/", "Maps"),
            ] {
                let tab = host
                    .store()
                    .dispatch(Action::NewTab {
                        window: window.clone(),
                        tab: NewTab {
                            url: Some(url.into()),
                            ..NewTab::default()
                        },
                    })
                    .expect("a new tab")
                    .tab
                    .expect("a tab id");
                host.dispatch(Action::UpdatePage {
                    tab,
                    update: state::actions::PageUpdate {
                        title: Some(title.into()),
                        ..Default::default()
                    },
                });
            }
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new()
                    .set("appearance", appearance)
                    .set("minimalismMode", minimalism),
                from_sync: false,
            });
        });
        let state = shot.host.store().snapshot();
        let find = |prefix: &str| {
            state
                .tabs
                .values()
                .find(|tab| tab.url.starts_with(prefix))
                .map(|tab| tab.id.clone())
                .expect("a staged tab")
        };
        let (mail, chat, notes, docs, news, music, maps) = (
            find("https://mail.example/"),
            find("https://chat.example/"),
            find("https://notes.example/"),
            find("https://docs.example/"),
            find("https://news.example/"),
            find("https://music.example/"),
            find("https://maps.example/"),
        );
        for tab in [&mail, &chat, &news, &music] {
            shot.act(Action::SetPin {
                tab: tab.clone(),
                pin: Some(state::model::TabPin::TILE),
            });
        }
        shot.act(Action::AddToTileFolder {
            tabs: vec![music],
            onto: news,
            before: None,
        });
        shot.act(Action::CreateGroup {
            tabs: vec![docs.clone(), maps.clone()],
            name: "Work".into(),
        });
        let group = shot
            .host
            .store()
            .snapshot()
            .group_of(docs.as_str())
            .map(|g| g.id.clone())
            .expect("the group");
        shot.act(Action::UpdateGroup {
            group,
            patch: state::actions::GroupPatch {
                color: Some(Some(state::groups::GroupColor::Blue)),
                ..Default::default()
            },
        });
        shot.act(Action::ActivateTab { tab: notes });
        let source = MemorySource::new();
        source.insert("faces.tsx", TAB_FACES_SHELL);
        let runtime = ShellRuntime::spawn(
            RuntimeConfig::memory(source).widgets(Arc::new(ui::shell_widgets::ardia_widgets())),
        )
        .expect("the shell runtime starts");
        let shell = shot.cx.update(|cx| {
            cx.new(|cx| ShellView::manual(runtime.clone(), MountSpec::new("faces.tsx"), cx))
        });
        let mount = shot.cx.update(|cx| {
            chrome_slots::register(
                view_contribution(
                    "shots",
                    SlotId::WindowRoot,
                    Composition::Replace,
                    shell.clone().into(),
                ),
                cx,
            )
        });
        let deadline = std::time::Instant::now() + wait;
        loop {
            let live = shot.cx.update(|cx| {
                shell.update(cx, |view, cx| {
                    view.flush(wait, cx);
                    view.snapshot().is_some() || view.failure().is_some()
                })
            });
            shot.settle();
            if live || std::time::Instant::now() > deadline {
                break;
            }
        }
        let mode = if minimalism { "-minimalism" } else { "" };
        shot.save(&format!("plugin-tab-faces-{appearance}{mode}"), 0, 520);
        let stock_row = shot
            .cx
            .update_window(shot.handle, |_, window, _| {
                window.debug_bounds(&format!("tab-row:{}", maps.as_str()))
            })
            .ok()
            .flatten();
        if let Some(row) = stock_row {
            hover_and_rest(&mut shot, row.center());
            shot.save(&format!("plugin-hover-card-{appearance}{mode}"), 0, 520);
        }
        shot.cx.update(|cx| {
            mount.dispose(cx);
        });
        shot.settle();
        runtime.shutdown(wait);
    }
}
