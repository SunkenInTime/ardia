import type { Scene, Step } from "./types";

const topTiles = { zoom: 2.2, x: 0, y: 0 };

const reopened: Step[] = [
  { do: "open", url: "https://news.ycombinator.com/", icon: "hackernews", background: true },
  { do: "open", url: "https://open.spotify.com/playlist/37i9dQZF1DWZeKCadgRdKQ", icon: "spotify", background: true },
];
const more: Step[] = [
  { do: "open", url: "https://react.dev/learn", icon: "react", background: true },
  { do: "open", url: "https://vite.dev/guide/", icon: "vite", background: true },
];

export const nightly7: Scene[] = [
  {
    points: ["every tab you close"],
    before: "Gone for good",
    after: "Back again",
    steps: { before: [{ do: "close", tabs: ["spotify", "ycombinator"] }], after: [...reopened, { do: "group", tabs: ["spotify", "ycombinator"], name: "Later" }] },
    camera: { zoom: 1.65, x: 0, y: 0.3 },
  },
  {
    points: ["the zoom bubble in split view"],
    before: "Over the other page",
    after: "Over your page",
    steps: { before: [{ do: "split", tabs: ["ardia.dev", "wikipedia"] }, { do: "activate", tab: "ardia.dev" }] },
    props: [
      { kind: "panel", when: "before", rows: [{ text: "Zoom", detail: "125%" }], at: { top: "24px", left: "auto", right: "28px", width: "230px" } },
      { kind: "panel", when: "after", rows: [{ text: "Zoom", detail: "125%" }], at: { top: "24px", left: "auto", right: "42%", width: "230px" } },
    ],
  },
  {
    points: ["a full-screen window comes back"],
    before: "Out of sight",
    after: "On the other screen",
    props: [{ kind: "gone", when: "before" }],
  },
  {
    points: ["a page can no longer use up your memory"],
    before: "Kept every message",
    after: "5,000 a second, max",
    props: [
      { kind: "panel", when: "before", title: "One page, writing without end", rows: [{ text: "Messages passed on", detail: "All of them", mark: "no" }, { text: "Memory", detail: "Grows by gigabytes", mark: "no" }] },
      { kind: "panel", when: "after", title: "One page, writing without end", rows: [{ text: "Messages passed on", detail: "5,000 a second", mark: "yes" }, { text: "Real errors", detail: "Still arrive", mark: "yes" }] },
    ],
  },
  {
    points: ["your newest tabs survive", "a damaged session keeps", "changes you make during an import"],
    title: "Your tabs come through.",
    before: "Some went missing",
    after: "All there",
    steps: { before: [{ do: "close", tabs: ["spotify", "ycombinator"] }], after: [...reopened, ...more] },
    camera: { zoom: 1.65, x: 0, y: 0.3 },
  },
  {
    points: ["a tab keeps its address"],
    before: "Reload was empty",
    after: "Reload tries again",
    props: [
      { kind: "blank" },
      { kind: "panel", when: "before", title: "You stopped this page", field: "about:blank", rows: [{ text: "The address is gone", mark: "no" }] },
      { kind: "panel", when: "after", title: "You stopped this page", field: "en.wikipedia.org/wiki/Kyoto", rows: [{ text: "Ready to reload", mark: "yes" }] },
    ],
  },
  {
    points: ["closing a top app", "links from a pinned tab", "undo tidy pins"],
    title: "Pins behave.",
    before: "Still open elsewhere",
    after: "Closed in both",
    steps: { after: [{ do: "pin", tab: "youtube" }, { do: "close", tabs: ["youtube"] }] },
    camera: topTiles,
    spot: { left: "4px", top: "79px", width: "248px", height: "48px" },
  },
  {
    points: ["a card number never"],
    before: "Number as the name",
    after: "The name stays",
    props: [
      { kind: "panel", when: "before", title: "Edit card", rows: [{ text: "Name", detail: "4242 4242 4242 4242", mark: "no" }, { text: "Number", detail: "•••• 4242" }] },
      { kind: "panel", when: "after", title: "Edit card", rows: [{ text: "Name", detail: "Everyday card", mark: "yes" }, { text: "Number", detail: "•••• 4242" }] },
    ],
  },
  {
    points: ["deleting a profile finishes"],
    before: "The name came back",
    after: "Finishes next launch",
    props: [
      { kind: "panel", when: "before", title: "Profiles", rows: [{ text: "Personal" }, { text: "Work", detail: "Empty", mark: "no" }] },
      { kind: "panel", when: "after", title: "Profiles", rows: [{ text: "Personal" }] },
    ],
  },
  {
    points: ["ardia stays open when you cancel"],
    before: "Ardia closed anyway",
    after: "Still open",
    props: [{ kind: "gone", when: "before" }],
  },
  {
    points: ["ardia says when windows blocks", "updates install on windows"],
    title: "Windows gets an answer.",
    before: "No reason given",
    after: "Says what’s wrong",
    props: [
      { kind: "gone" },
      { kind: "panel", when: "after", title: "Windows blocked Ardia", note: "A security policy stops Ardia from starting. Installing it again won’t help.", buttons: ["Open help page"] },
    ],
  },
  {
    points: ["ardia should start on more amd", "a crashed page on linux"],
    title: "Linux gets going.",
    before: "Wouldn’t start",
    after: "Should start now",
    props: [{ kind: "gone", when: "before" }],
  },
  {
    points: ["command line stays off"],
    before: "Came back on",
    after: "Off means off",
    props: [
      { kind: "panel", when: "before", title: "Settings", rows: [{ text: "Command Line", detail: "On", mark: "no" }] },
      { kind: "panel", when: "after", title: "Settings", rows: [{ text: "Command Line", detail: "Off", mark: "yes" }] },
    ],
  },
];
