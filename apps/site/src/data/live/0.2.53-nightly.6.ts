import doc from "../../assets/demo/doc.png?inline";
import sheet from "../../assets/demo/sheet.png?inline";
import slides from "../../assets/demo/slides.png?inline";
import type { Scene, Step } from "./types";

const rail = { zoom: 1.65, x: 0, y: 0 };
const work = [
  { tab: "spreadsheets", title: "Trip budget", png: sheet },
  { tab: "document", title: "Packing list", png: doc },
  { tab: "presentation", title: "Kyoto pitch", png: slides },
];
const openWork: Step[] = work.map(({ tab, title }) => ({ do: "open", url: `https://docs.google.com/${tab}/1`, title, background: true }));

export const nightly6: Scene[] = [
  {
    points: ["slim scroll bars"],
    before: "Always there",
    after: "Only while you scroll",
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
    points: ["find and replace replaces", "find and replace leaves"],
    title: "Find and Replace replaces.",
    before: "Found it, gave up",
    after: "Replaced",
    steps: { before: [{ do: "activate", tab: "wikipedia" }, { do: "find", tab: "wikipedia", query: "station", count: 2, replace: true }] },
    props: [
      { kind: "panel", when: "before", title: "Saturday", field: "Meet at the station at nine. The station café opens at eight.", rows: [{ text: "Not in a text field", mark: "no" }] },
      { kind: "panel", when: "after", title: "Saturday", field: "Meet at the harbor at nine. The harbor café opens at eight.", rows: [{ text: "Replaced 2", mark: "yes" }] },
    ],
  },
  {
    points: ["split view buttons"],
    before: "Every page’s buttons",
    after: "Just where you point",
    steps: {
      before: [
        { do: "set", key: "addressBar", value: "toolbar" },
        { do: "set", key: "addressBarButtons", value: "always" },
        { do: "split", tabs: ["ardia.dev", "wikipedia"] },
      ],
      after: [{ do: "set", key: "addressBarButtons", value: "hover" }],
    },
    spot: { left: "257px", right: "9px", top: "9px", height: "42px" },
  },
  {
    points: ["the toolbar shows when you open"],
    before: "Stayed shrunk",
    after: "Back at full size",
    steps: { before: [{ do: "set", key: "addressBar", value: "toolbar" }, { do: "activate", tab: "wikipedia" }] },
    props: [{ kind: "shrunk", when: "before" }],
    spot: { left: "257px", right: "9px", top: "9px", height: "42px" },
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
    points: ["a pinned tab stays pinned", "clicking a sleeping pinned tab"],
    title: "Pinned tabs stay put.",
    text: "Both happened when windows share their tabs.",
    before: "One went missing",
    after: "All there",
    steps: { before: [{ do: "pin", tab: "youtube" }, { do: "close", tabs: ["youtube"] }], after: [{ do: "open", url: "https://www.youtube.com/@BlenderStudio/videos", icon: "youtube", pin: "tile", background: true }] },
    camera: { zoom: 2.2, x: 0, y: 0 },
    spot: { left: "4px", top: "79px", width: "248px", height: "48px" },
  },
  {
    points: ["turning a profile's sync back on"],
    before: "Old look came back",
    after: "Your new one stays",
    steps: {
      before: [{ do: "set", key: "addressBar", value: "toolbar" }],
      after: [{ do: "profile", name: "Home", color: "green" }],
    },
    camera: rail,
    spot: { left: "4px", top: "4px", width: "248px", bottom: "4px" },
  },
  {
    points: ["downloads no longer misses", "a download opened from another app"],
    title: "Downloads shows every download.",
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
    points: ["a window that stopped drawing", "a new window draws its first page", "a page takes clicks again", "a window keeps up", "a window on wayland recovers"],
    title: "Windows keep drawing.",
    before: "Stuck empty",
    after: "Draws right away",
    props: [{ kind: "blank", when: "before" }],
    spot: { left: "257px", right: "9px", top: "9px", bottom: "9px" },
  },
  {
    points: ["links to other sites open in peek", "peek opens from the link"],
    title: "Peek works on Windows.",
    before: "Opened a new tab",
    after: "Peeks over the page",
    steps: { before: [{ do: "open", url: "https://react.dev/learn", icon: "react" }], after: [{ do: "close", tabs: ["react.dev"] }, { do: "activate", tab: "ardia.dev" }] },
    props: [{ kind: "page", when: "after", title: "Quick Start", address: "react.dev/learn" }],
  },
  {
    points: ["pages you use now come before", "the command bar gives five better", "search suggestions no longer send"],
    title: "The command bar knows you better.",
    before: "Missed your open tab",
    after: "Finds your open tab",
    props: [
      { kind: "panel", when: "before", field: "NEWS.YCOMBINATOR.COM", rows: [{ text: "NEWS.YCOMBINATOR.COM", detail: "Open again" }], at: { top: "90px" } },
      { kind: "panel", when: "after", field: "NEWS.YCOMBINATOR.COM", rows: [{ text: "Hacker News", detail: "Switch to Tab" }], at: { top: "90px" } },
    ],
  },
  {
    points: ["ctrl+enter waits", "enter and the arrow keys", "option shortcuts no longer"],
    title: "Typing goes where you type.",
    before: "Keys went missing",
    after: "Every letter lands",
    props: [
      { kind: "panel", when: "before", title: "Reply", field: "Sk", rows: [{ text: "⌥A ran a shortcut", mark: "no" }] },
      { kind: "panel", when: "after", title: "Reply", field: "Skål!", rows: [{ text: "⌥A typed å", mark: "yes" }] },
    ],
  },
  {
    points: ["copy link address leaves out", "links that a page adds later", "a link opened while ardia starts"],
    title: "Links arrive in one piece.",
    before: "Trackers came along",
    after: "Just the link",
    props: [
      { kind: "panel", when: "before", title: "Copied", field: "en.wikipedia.org/wiki/Kyoto?utm_source=mail&fbclid=IwAR2x" },
      { kind: "panel", when: "after", title: "Copied", field: "en.wikipedia.org/wiki/Kyoto" },
    ],
  },
  {
    points: ["share works on windows"],
    before: "Nothing opened",
    after: "The Windows dialog",
    props: [{ kind: "panel", when: "after", title: "Share link", field: "Ardia – Room to browse", rows: [{ text: "Nearby sharing" }, { text: "Mail" }, { text: "Copy link" }] }],
  },
  {
    points: ["ardia warns about a tab"],
    before: "No warning",
    after: "You decide",
    props: [{ kind: "panel", when: "after", title: "This tab uses a lot of power", rows: [{ text: "Deep Focus | Spotify Playlist" }], buttons: ["Keep Running", "Put to Sleep"], at: { top: "24px", left: "auto", right: "24px" } }],
  },
  {
    points: ["the icloud passwords popover"],
    before: "Closed itself",
    after: "Stays open",
    props: [{ kind: "panel", when: "after", title: "iCloud Passwords", rows: [{ text: "mina", detail: "github.com" }, { text: "mina-work", detail: "github.com" }], at: { top: "24px", left: "auto", right: "24px" } }],
  },
  {
    points: ["editing a saved password", "an address that can't be saved"],
    title: "What you edit is what you get.",
    before: "Kept the old one",
    after: "Fills the new one",
    props: [
      { kind: "panel", when: "before", title: "github.com", rows: [{ text: "You typed", detail: "new-harbor-27" }, { text: "Ardia fills", detail: "old-station-9", mark: "no" }] },
      { kind: "panel", when: "after", title: "github.com", rows: [{ text: "You typed", detail: "new-harbor-27" }, { text: "Ardia fills", detail: "new-harbor-27", mark: "yes" }] },
    ],
  },
  {
    points: ["importing from arc works", "importing on windows and linux"],
    title: "Imports bring what they can.",
    before: "Left out, not a word",
    after: "Lists what’s missing",
    props: [
      { kind: "panel", when: "before", title: "Imported from Arc", rows: [{ text: "Personal", mark: "yes" }] },
      { kind: "panel", when: "after", title: "Imported from Arc", rows: [{ text: "Personal", mark: "yes" }, { text: "Work", mark: "yes" }, { text: "Your search engine", mark: "yes" }, { text: "Couldn’t read 2 tabs in Travel", mark: "no" }] },
    ],
  },
  {
    points: ["deleting a profile deletes its data", "deleting part of your history"],
    title: "Deleted means deleted.",
    before: "Still on disk",
    after: "Gone",
    props: [
      { kind: "panel", when: "before", title: "After deleting Work", rows: [{ text: "Cookies", detail: "Still there", mark: "no" }, { text: "History", detail: "Still there", mark: "no" }, { text: "Saved passwords", detail: "Still there", mark: "no" }, { text: "Site icons", detail: "Still there", mark: "no" }] },
      { kind: "panel", when: "after", title: "After deleting Work", rows: [{ text: "Cookies", detail: "Deleted", mark: "yes" }, { text: "History", detail: "Deleted", mark: "yes" }, { text: "Saved passwords", detail: "Deleted", mark: "yes" }, { text: "Site icons", detail: "Deleted", mark: "yes" }] },
    ],
  },
  {
    points: ["every rule you add to ublock"],
    before: "The banner stayed",
    after: "Blocked",
    props: [{ kind: "panel", when: "before", title: "We value your privacy", note: "We and our 847 partners store cookies on your device.", buttons: ["Manage", "Accept all"], at: { top: "auto", bottom: "24px" } }],
  },
  {
    points: ["a picture in picture window closes"],
    before: "The video stayed",
    after: "Closes with its tab",
    props: [{ kind: "film", when: "before" }],
    spot: { right: "20px", bottom: "20px", width: "292px", height: "172px" },
  },
  {
    points: ["starting ardia in incognito"],
    before: "All windows opened",
    after: "Only the private one",
    props: [{ kind: "gone", when: "after" }, { kind: "panel", title: "Incognito", field: "Search or enter address", note: "Ardia won’t keep your history or cookies from this window." }],
  },
  {
    points: ["tiling desktops such as niri"],
    before: "Wallpaper showed",
    after: "Square corners",
    props: [
      { kind: "roundCorners", when: "before" },
      { kind: "squareCorners", when: "after" },
    ],
    camera: { zoom: 2.2, x: 0, y: 0 },
  },
  {
    points: ["ardia opens faster on linux", "ardia starts on linux with older", "the first window no longer waits for two", "the first window no longer waits for a file", "preparing the graphics card"],
    title: "It opens sooner.",
    before: "Waiting to open",
    after: "Open",
    props: [{ kind: "gone", when: "before" }],
  },
  {
    points: ["checking a site's certificate", "quitting saves the last changes", "saving your session", "opening a link while the disk", "changing a sync setting", "drawing and moving the pointer"],
    title: "Nothing holds up the window.",
    before: "Waits for the disk",
    after: "Keeps moving",
    props: [{ kind: "frozen", when: "before" }],
  },
  {
    points: ["a closed page can no longer take", "a page in a container tab", "pages that search through", "a tab no longer gets stuck", "screenshots of tabs"],
    title: "Fewer crashes and hangs.",
    before: "Ardia closed",
    after: "Keeps going",
    props: [
      { kind: "gone", when: "before" },
      { kind: "panel", when: "before", title: "Ardia quit unexpectedly", buttons: ["Reopen"] },
    ],
  },
  {
    points: ["sync no longer uses more and more", "sync rests when nothing"],
    title: "Sync takes a rest.",
    before: "Checked all day",
    after: "Only when it changes",
    props: [
      { kind: "panel", when: "before", title: "Sync, nothing changed", rows: [{ text: "Checks an hour", detail: "Thousands", mark: "no" }, { text: "Memory", detail: "Keeps growing", mark: "no" }] },
      { kind: "panel", when: "after", title: "Sync, nothing changed", rows: [{ text: "Checks an hour", detail: "Resting", mark: "yes" }, { text: "Memory", detail: "Stays flat", mark: "yes" }] },
    ],
  },
  {
    points: ["performance traces work", "show in files works", "you can add an extension", "your choice of stable or nightly", "linux asks for your login", "searching for selected text"],
    title: "Windows and Linux catch up.",
    before: "Not there",
    after: "Works",
    props: [
      { kind: "panel", when: "before", title: "On Windows and Linux", rows: [{ text: "Record a trace", mark: "no" }, { text: "Add an extension from a link", mark: "no" }, { text: "Keep your update channel", mark: "no" }, { text: "Search with your own engine", mark: "no" }] },
      { kind: "panel", when: "after", title: "On Windows and Linux", rows: [{ text: "Record a trace", mark: "yes" }, { text: "Add an extension from a link", mark: "yes" }, { text: "Keep your update channel", mark: "yes" }, { text: "Search with your own engine", mark: "yes" }] },
    ],
  },
  {
    points: ["removing a plugin tells", "an official plugin repairs", "a program that listens", "a performance trace that can't"],
    title: "Plugins and tools own up.",
    before: "Said it was all gone",
    after: "Says what’s left",
    props: [
      { kind: "panel", when: "before", title: "Plugin removed", rows: [{ text: "Everything is gone", mark: "yes" }] },
      { kind: "panel", when: "after", title: "Plugin removed", rows: [{ text: "One folder was left behind", mark: "no" }] },
    ],
  },
];
