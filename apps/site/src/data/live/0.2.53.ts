import doc from "../../assets/demo/doc.png?inline";
import sheet from "../../assets/demo/sheet.png?inline";
import slides from "../../assets/demo/slides.png?inline";
import { zoomOverRightThenLeftPage } from "./props.ts";
import type { Scene, Step } from "./types";

const sidebar = { zoom: 1.65, x: 0, y: 0.3 };
const work = [
  { tab: "spreadsheets", title: "Trip budget", png: sheet },
  { tab: "document", title: "Packing list", png: doc },
  { tab: "presentation", title: "Kyoto pitch", png: slides },
];
const openWork: Step[] = work.map(({ tab, title }) => ({ do: "open", url: `https://docs.google.com/${tab}/1`, title, background: true }));

const tabs = [
  { url: "https://news.ycombinator.com/", icon: "hackernews" },
  { url: "https://open.spotify.com/playlist/37i9dQZF1DWZeKCadgRdKQ", icon: "spotify" },
];
const closed: Step = { do: "close", tabs: ["spotify", "ycombinator"] };
const reopened: Step[] = tabs.map((tab) => ({ do: "open", ...tab, background: true }));
const copies = tabs.map(({ url, icon }) => ({ url: `${url}#copy`, icon }));

export const stable0253: Scene[] = [
  {
    points: ["mix a profile's theme"],
    before: "Old colors",
    after: "New colors",
    steps: { after: [{ do: "profile", color: "orange" }] },
  },
  {
    points: ["a compact command bar"],
    before: "Expanded",
    after: "Compact",
    steps: {
      before: [{ do: "commandBar", text: "", newTab: true }],
      after: [{ do: "set", key: "newTabCommandBar", value: "compact" }, { do: "commandBar", text: "", newTab: true }],
    },
  },
  {
    points: ["a dialog in one tab"],
    before: "The others froze",
    after: "The others carry on",
    props: [
      { kind: "panel", when: "before", title: "One tab asks “Leave site?”", rows: [{ text: "The site’s other tabs", detail: "Frozen", mark: "no" }] },
      { kind: "panel", when: "after", title: "One tab asks “Leave site?”", rows: [{ text: "The site’s other tabs", detail: "Carry on", mark: "yes" }] },
    ],
  },
  {
    points: ["links can switch to a tab"],
    before: "Opens it again",
    after: "Switches to it",
    steps: {
      before: [{ do: "open", url: "https://ardia.dev/#again", icon: "ardia" }],
      after: [{ do: "close", tabs: ["ardia.dev/#again"] }, { do: "activate", tab: "ardia.dev" }],
    },
    camera: sidebar,
  },
  {
    points: ["pages have slim scroll bars"],
    before: "Always there",
    after: "While you scroll",
    steps: { before: [{ do: "activate", tab: "wikipedia" }] },
    props: [
      { kind: "wideBar", when: "before" },
      { kind: "slimBar", when: "after" },
    ],
    camera: { zoom: 1.5, x: 1, y: 0 },
    spot: [
      { right: "8px", top: "8px", width: "22px", bottom: "8px" },
      { right: "8px", top: "8px", width: "22px", height: "220px" },
    ],
  },
  {
    points: ["a computer that joins sync"],
    before: "Everything twice",
    after: "Matching ones pair",
    steps: {
      before: copies.map((copy): Step => ({ do: "open", ...copy, background: true })),
      after: [{ do: "close", tabs: copies.map(({ url }) => url) }],
    },
    camera: sidebar,
  },
  {
    points: ["downloads shows every download"],
    before: "One is missing",
    after: "Both there",
    steps: {
      before: [
        { do: "download", file: { id: "live-1", filename: "kyoto-map.pdf", state: "downloading", received: 9000000, total: 12000000, startTime: 1 } },
        { do: "popover", name: "downloads" },
      ],
      after: [
        { do: "download", file: { id: "live-2", filename: "tickets.zip", state: "downloading", received: 21000000, total: 64000000, startTime: 2 } },
        { do: "popover", name: "downloads" },
      ],
    },
    camera: { zoom: 1.8, x: 0, y: 1 },
  },
  {
    points: ["your newest changes survive signing out", "your newest changes survive more logouts", "your tabs come back when"],
    title: "Your tabs come through.",
    before: "Some went missing",
    after: "Still there",
    steps: { before: [closed], after: reopened },
    camera: sidebar,
  },
  {
    points: ["google sheets, docs and slides"],
    before: "All the same",
    after: "Each its own",
    steps: {
      before: [...openWork, ...work.map(({ tab }): Step => ({ do: "icon", tab, png: doc }))],
      after: work.map(({ tab, png }): Step => ({ do: "icon", tab, png })),
    },
    camera: { zoom: 1.65, x: 0, y: 0.45 },
    spot: { left: "4px", top: "336px", width: "248px", height: "114px" },
  },
  {
    points: ["split view opens things"],
    before: "Over the other page",
    after: "Over your page",
    steps: { before: [{ do: "split", tabs: ["ardia.dev", "wikipedia"] }, { do: "activate", tab: "ardia.dev" }] },
    props: zoomOverRightThenLeftPage,
  },
  {
    points: ["find and replace replaces"],
    before: "Found it, gave up",
    after: "Replaced",
    steps: { before: [{ do: "activate", tab: "wikipedia" }, { do: "find", tab: "wikipedia", query: "station", count: 2, replace: true }] },
    props: [
      { kind: "panel", when: "before", title: "Saturday", field: "Meet at the station at nine. The station café opens at eight.", rows: [{ text: "Not in a text field", mark: "no" }] },
      { kind: "panel", when: "after", title: "Saturday", field: "Meet at the harbor at nine. The harbor café opens at eight.", rows: [{ text: "Replaced 2", mark: "yes" }] },
    ],
  },
  {
    points: ["editing a saved password"],
    before: "Kept the old one",
    after: "Fills the new one",
    props: [
      { kind: "panel", when: "before", title: "github.com", rows: [{ text: "You typed", detail: "new-harbor-27" }, { text: "Ardia fills", detail: "old-station-9", mark: "no" }] },
      { kind: "panel", when: "after", title: "github.com", rows: [{ text: "You typed", detail: "new-harbor-27" }, { text: "Ardia fills", detail: "new-harbor-27", mark: "yes" }] },
    ],
  },
  {
    points: ["copied links leave trackers out"],
    before: "Trackers came along",
    after: "Just the link",
    props: [
      { kind: "panel", when: "before", title: "Copied", field: "en.wikipedia.org/wiki/Kyoto?utm_source=mail&fbclid=IwAR2x" },
      { kind: "panel", when: "after", title: "Copied", field: "en.wikipedia.org/wiki/Kyoto" },
    ],
  },
  {
    points: ["closed tabs can be reopened"],
    before: "Gone for good",
    after: "Back again",
    steps: { before: [closed], after: [...reopened, { do: "group", tabs: ["spotify", "ycombinator"], name: "Later" }] },
    camera: sidebar,
  },
  {
    points: ["deleting a profile deletes its data"],
    before: "Still on disk",
    after: "Deleted",
    props: [
      { kind: "panel", when: "before", title: "After deleting Work", rows: [{ text: "Cookies", detail: "Still there", mark: "no" }, { text: "History", detail: "Still there", mark: "no" }, { text: "Saved passwords", detail: "Still there", mark: "no" }] },
      { kind: "panel", when: "after", title: "After deleting Work", rows: [{ text: "Cookies", detail: "Deleted", mark: "yes" }, { text: "History", detail: "Deleted", mark: "yes" }, { text: "Saved passwords", detail: "Deleted", mark: "yes" }] },
    ],
  },
  {
    points: ["ardia warns about a tab"],
    before: "No warning",
    after: "You decide",
    props: [{ kind: "panel", when: "after", title: "This tab uses a lot of power", rows: [{ text: "Deep Focus | Spotify Playlist" }], buttons: ["Keep Running", "Put to Sleep"], at: { top: "24px", left: "auto", right: "24px" } }],
  },
];
