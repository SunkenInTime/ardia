import type { ViewContext } from "ardia/ui";
import { LiquidGlass, Markdown, TextInput, VirtualList } from "ardia/widgets";
import { spawn, kill, closeStdin, output, exit } from "ardia/process";
import { active, activeChanged, updated } from "ardia/tabs";
import { get } from "ardia/storage";
import { fired } from "ardia/shortcuts";
import {
  COMMAND_KEY,
  LineSplitter,
  appendAssistant,
  appendBounded,
  appendLog,
  commandFor,
  exitProblem,
  hostOf,
  parseEvent,
  promptWithContext,
  withoutPendingReply,
} from "./runner";
import { Turns, acceptsOutput, adopt, launch } from "./session";
import type { Exit, Message, TabContext } from "./runner";
import type { Replayed } from "./session";

type Output = { id: number; stream: "stdout" | "stderr"; data: string };
type Exited = { id: number } & Exit;
type Early = Replayed<Output, Exited>;

type Run = {
  id: number;
  waiting: boolean;
  stopped: boolean;
  answered: boolean;
  stderr: string;
  splitter: LineSplitter;
  early: Early[];
};

const idle = (): Run => ({
  id: 0,
  waiting: false,
  stopped: false,
  answered: false,
  stderr: "",
  splitter: new LineSplitter(),
  early: [],
});

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function Pill(props: { tab: TabContext }) {
  const tab = props.tab;
  const label = tab ? tab.title || hostOf(tab.url) : "No tab";
  return (
    <div class="flex flex-row items-center gap-2 px-3 py-1 rounded-full bg-surface border border-border min-w-0">
      <div class={tab && tab.loading ? "size-2 rounded-full bg-warning" : "size-2 rounded-full bg-success"} />
      <div class="text-xs text-foreground truncate">{label}</div>
      {tab ? <div class="text-xs text-muted truncate">{hostOf(tab.url)}</div> : null}
    </div>
  );
}

function Bubble(props: { message: Message }) {
  const message = props.message;
  if (message.role === "user") {
    return (
      <div class="flex flex-row justify-end w-full">
        <div class="relative max-w-[85%] rounded-xl overflow-hidden">
          <LiquidGlass radius={14} />
          <div class="relative px-3 py-2 text-sm text-foreground">{message.text}</div>
        </div>
      </div>
    );
  }
  return (
    <div class={message.error ? "w-full text-sm text-danger" : "w-full text-sm text-foreground"}>
      <Markdown source={message.text || "…"} />
    </div>
  );
}

export default function SideChat(_props: {}, cx: ViewContext<{}>) {
  const [tab, setTab] = cx.useState<TabContext>(() => active());
  const [messages, setMessages] = cx.useState<Message[]>([]);
  const [log, setLog] = cx.useState<string[]>([]);
  const [draft, setDraft] = cx.useState<string>("");
  const [busy, setBusy] = cx.useState<boolean>(false);
  const run = cx.useRef<Run>(idle());
  const turns = cx.useRef<Turns>(new Turns());
  const wired = cx.useRef<boolean>(false);

  const take = (line: string) => {
    const event = parseEvent(line);
    if (!event) return;
    run.current.answered = true;
    if (event.kind === "text") setMessages((all) => appendAssistant(all, event.text));
    else if (event.kind === "error") setMessages((all) => appendAssistant(all, event.text, true));
    else if (event.kind === "tool") setLog((all) => appendLog(all, event.text));
  };
  const hear = (event: Output) => {
    if (run.current.stopped) return;
    if (event.stream === "stderr") run.current.stderr = appendBounded(run.current.stderr, event.data);
    else for (const line of run.current.splitter.push(event.data)) take(line);
  };
  const finish = (event: Exited) => {
    const ended = run.current;
    if (!ended.stopped) {
      for (const line of ended.splitter.finish()) take(line);
    }
    const problem = ended.stopped ? null : exitProblem(event, ended.answered, ended.stderr);
    if (problem) setMessages((all) => appendAssistant(all, problem, true));
    run.current = idle();
    setBusy(false);
  };
  const stop = () => {
    turns.current.cancel();
    const current = run.current;
    if (current.waiting) {
      run.current = idle();
      setBusy(false);
      setMessages((all) => withoutPendingReply(all));
      return;
    }
    if (!current.id) return;
    current.stopped = true;
    kill(current.id, "term").catch(() => {});
  };

  if (!wired.current) {
    wired.current = true;
    activeChanged.on((next: TabContext) => setTab(next));
    updated.on((next: TabContext) =>
      setTab((current) => (current && next && current.id === next.id ? next : current)),
    );
    output.on((event: Output) => {
      if (acceptsOutput(run.current, event.id)) hear(event);
      else if (run.current.waiting) run.current.early.push({ kind: "output", event });
    });
    exit.on((event: Exited) => {
      if (event.id === run.current.id) finish(event);
      else if (run.current.waiting) run.current.early.push({ kind: "exit", event });
    });
    fired.on((event: { command: string }) => {
      if (event.command === "opencode-sidechat.new") {
        stop();
        run.current = idle();
        setBusy(false);
        setMessages([]);
        setLog([]);
      } else if (event.command === "opencode-sidechat.stop") {
        stop();
      }
    });
  }

  const send = async (text: string) => {
    const prompt = text.trim();
    if (!prompt || run.current.waiting || run.current.id) return;
    const token = turns.current.begin();
    setDraft("");
    setBusy(true);
    setMessages((all) => [...all, { role: "user", text: prompt }, { role: "assistant", text: "" }]);
    run.current = { ...idle(), waiting: true };
    try {
      const started = await launch(turns.current, token, {
        read: async () => get(COMMAND_KEY),
        start: (stored: unknown) => {
          const [program, ...args] = commandFor(stored);
          return spawn(program, [...args, promptWithContext(prompt, tab)], {});
        },
        kill: (id: number) => {
          kill(id, "kill").catch(() => {});
        },
      });
      if (!started) return;
      const early = run.current.early;
      run.current = { ...idle(), id: started.id };
      adopt(started.id, early, { closeStdin, hear, finish });
    } catch (error) {
      if (!turns.current.live(token)) return;
      run.current = idle();
      setBusy(false);
      setMessages((all) => appendAssistant(all, messageOf(error), true));
    }
  };

  return (
    <div class="flex flex-col size-full bg-background text-foreground">
      <div class="flex flex-row items-center justify-between gap-2 px-3 py-2 shrink-0">
        <div class="text-sm font-semibold">OpenCode</div>
        <Pill tab={tab} />
      </div>
      <div class="flex flex-col flex-1 min-h-0 gap-3 px-3 py-2 overflow-y-scroll">
        {messages.map((message, index) => (
          <Bubble key={index} message={message} />
        ))}
      </div>
      {log.length > 0 ? (
        <div class="h-20 shrink-0 px-3 text-xs text-muted">
          <VirtualList items={log} rowHeight={18} />
        </div>
      ) : null}
      <div class="relative shrink-0 m-3 rounded-2xl overflow-hidden">
        <LiquidGlass radius={18} />
        <div class="relative flex flex-row items-center gap-2 p-2">
          <div class="flex-1 min-w-0">
            <TextInput
              placeholder={busy ? "OpenCode is answering…" : "Ask about this tab…"}
              value={draft}
              onChange={(value: string) => setDraft(value)}
              onSubmit={(value: string) => {
                void send(value);
              }}
            />
          </div>
          {busy ? (
            <div class="px-3 py-1 rounded-full bg-surface-hover text-xs cursor-pointer" onClick={() => stop()}>
              Stop
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}
