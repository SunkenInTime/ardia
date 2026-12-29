import type { ViewContext } from "ardia/ui";
import { NativeSlot, TabViewport } from "ardia/widgets";
import { events, host } from "./host";
import { MAX_PANES, addPane, close, closeAt, columnsOf, commit, focusAt, shared, storeFor, wire } from "./tiling";
import type { Tiling } from "./tiling";

const FOCUSED = "flex flex-col flex-1 min-h-0 min-w-0 rounded-xl overflow-hidden border-2 border-accent bg-surface";
const RESTING = "flex flex-col flex-1 min-h-0 min-w-0 rounded-xl overflow-hidden border-2 border-border bg-surface";
const BUTTON = "px-2 py-1 rounded-md text-xs text-foreground bg-surface-hover cursor-pointer";

type Props = { windowId?: string };

export default function ZenShell(props: Props, cx: ViewContext<Props>) {
  const shell = shared();
  wire(shell, host, events);
  const windowId = props.windowId ?? host.active()?.windowId ?? "";
  const store = storeFor(shell, host, windowId);
  const [tiling, setTiling] = cx.useState<Tiling>(() => store.state);
  const bound = cx.useRef<string | null>(null);
  if (bound.current !== store.windowId) {
    bound.current = store.windowId;
    store.bindView(setTiling);
  }

  const pane = (index: number) => {
    const tab = tiling.panes[index];
    const focused = index === tiling.focus;
    return (
      <div key={focused ? `pane:${tab}:focused` : `pane:${tab}`} class={focused ? FOCUSED : RESTING}>
        <div class="flex flex-row items-center gap-2 h-7 px-2 shrink-0">
          <div
            key={`pane-title:${tab}`}
            class={focused ? "flex-1 min-w-0 truncate text-xs text-foreground cursor-pointer" : "flex-1 min-w-0 truncate text-xs text-muted cursor-pointer"}
            onClick={() => commit(store, host, (current) => focusAt(current, index))}
          >
            {focused ? `● Pane ${index + 1}` : `Pane ${index + 1}`}
          </div>
          {tiling.panes.length > 1 ? (
            <div
              key={`pane-close:${tab}`}
              class="px-1 rounded text-xs text-muted cursor-pointer"
              onClick={() => commit(store, host, (current) => closeAt(current, index))}
            >
              ×
            </div>
          ) : null}
        </div>
        <div class="flex-1 min-h-0 min-w-0 relative">
          <TabViewport key={`viewport:${tab}`} tabId={tab} radius={8} class="size-full" />
        </div>
      </div>
    );
  };

  return (
    <div class="flex flex-row size-full gap-2 p-2 bg-background text-foreground">
      <div class="w-60 h-full shrink-0 rounded-xl overflow-hidden">
        <NativeSlot name="sidebar.root" />
      </div>
      <div class="flex flex-col flex-1 min-w-0 h-full gap-2">
        <div class="flex flex-row items-center justify-between gap-2 h-8 px-1 shrink-0">
          <div class="text-sm font-semibold">Zen</div>
          <div class="flex flex-row items-center gap-2">
            <div class="text-xs text-muted">{`${tiling.panes.length} of ${MAX_PANES} panes`}</div>
            {tiling.panes.length < MAX_PANES ? (
              <div key="zen-split" class={BUTTON} onClick={() => addPane(store, host).catch(() => {})}>
                Split
              </div>
            ) : null}
            {tiling.panes.length > 1 ? (
              <div key="zen-close" class={BUTTON} onClick={() => commit(store, host, close)}>
                Close
              </div>
            ) : null}
          </div>
        </div>
        <div class="flex flex-row flex-1 min-h-0 gap-2">
          {columnsOf(tiling.panes.length).map((column, at) => (
            <div key={`column:${at}`} class="flex flex-col flex-1 min-w-0 min-h-0 gap-2">
              {column.map((index) => pane(index))}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
