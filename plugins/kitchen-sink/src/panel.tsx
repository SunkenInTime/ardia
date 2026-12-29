import type { ViewContext } from "ardia/ui";
import { LiquidGlass, NativeSlot, TextInput, VirtualList } from "ardia/widgets";
import { message, connected, disconnected, list } from "ardia/extensions";
import { list as listScripts, updateStyle } from "ardia/scripts";
import { overrides } from "ardia/theme";
import { active, activeChanged } from "ardia/tabs";
import { start, post, message as workerMessage } from "ardia/worker";
import { appendFeed, badgeCss, describe, hostOf } from "./sink";
import type { BridgeMessage, Feed } from "./sink";

type TabContext = { id: string; url: string; title: string } | null;
type Streamed = { id: number; data: { part: string; index: number; done: boolean } };

const BADGE_COLORS = ["#ff6b35", "#3a86ff", "#2ec4b6"];

export default function KitchenSink(_props: {}, cx: ViewContext<{}>) {
  const [tab, setTab] = cx.useState<TabContext>(() => active());
  const [feed, setFeed] = cx.useState<Feed>([]);
  const [clients, setClients] = cx.useState<number>(() => list().clients.length);
  const [streamed, setStreamed] = cx.useState<string>("");
  const [draft, setDraft] = cx.useState<string>("");
  const [themed, setThemed] = cx.useState<boolean>(false);
  const [color, setColor] = cx.useState<number>(0);
  const worker = cx.useRef<number>(0);
  const wired = cx.useRef<boolean>(false);

  const note = (line: string) => setFeed((all) => appendFeed(all, line, Date.now()));

  if (!wired.current) {
    wired.current = true;
    activeChanged.on((next: TabContext) => setTab(next));
    message.on((event: BridgeMessage) => note(describe(event)));
    connected.on(() => setClients(list().clients.length));
    disconnected.on(() => setClients(list().clients.length));
    overrides.on((state: { active: boolean }) => setThemed(state.active));
    workerMessage.on((event: Streamed) => {
      if (event.id !== worker.current) return;
      setStreamed((text) => (event.data.index === 0 ? event.data.part : `${text} ${event.data.part}`));
    });
    start("src/worker.ts")
      .then((started: { id: number }) => {
        worker.current = started.id;
      })
      .catch((error: unknown) => note(String(error)));
  }

  const recolor = () => {
    const next = (color + 1) % BADGE_COLORS.length;
    setColor(next);
    updateStyle("page", badgeCss(BADGE_COLORS[next]));
    note(`page style → ${BADGE_COLORS[next]}`);
  };

  const registered = listScripts();

  return (
    <div class="flex flex-col size-full bg-background text-foreground">
      <div class="flex flex-row items-center justify-between gap-2 px-3 py-2 shrink-0">
        <div class="text-sm font-semibold">Kitchen Sink</div>
        <div class="text-xs text-muted truncate">{tab ? hostOf(tab.url) : "No tab"}</div>
      </div>
      <div class="flex flex-row gap-2 px-3 text-xs text-muted shrink-0">
        <div>{`${clients} bridge client${clients === 1 ? "" : "s"}`}</div>
        <div>{`${registered.scripts.length} scripts · ${registered.styles.length} styles`}</div>
        <div>{themed ? "theme on" : "stock theme"}</div>
      </div>
      <div class="flex flex-row gap-2 px-3 py-2 shrink-0">
        <div class="px-3 py-1 rounded-full bg-surface-hover text-xs cursor-pointer" onClick={recolor}>
          Recolor page badge
        </div>
      </div>
      <div class="flex-1 min-h-0 px-3 text-xs">
        <VirtualList items={feed.map((entry) => entry.line)} rowHeight={18} />
      </div>
      <div class="px-3 py-2 text-sm min-h-8 shrink-0">{streamed}</div>
      <div class="relative shrink-0 m-3 rounded-2xl overflow-hidden">
        <LiquidGlass radius={18} />
        <div class="relative p-2">
          <TextInput
            placeholder="Stream text through the worker…"
            value={draft}
            onChange={(value: string) => setDraft(value)}
            onSubmit={(value: string) => {
              if (worker.current) post(worker.current, value);
              setDraft("");
            }}
          />
        </div>
      </div>
    </div>
  );
}

export function TabRow(_props: {}, cx: ViewContext<{}>) {
  const [clients, setClients] = cx.useState<number>(() => list().clients.length);
  const wired = cx.useRef<boolean>(false);
  if (!wired.current) {
    wired.current = true;
    connected.on(() => setClients(list().clients.length));
    disconnected.on(() => setClients(list().clients.length));
  }
  return (
    <div class="flex flex-row items-center w-full min-w-0">
      <div class="flex-1 min-w-0">
        <NativeSlot />
      </div>
      {clients > 0 ? <div class="size-2 rounded-full bg-success shrink-0 mr-2" /> : null}
    </div>
  );
}
