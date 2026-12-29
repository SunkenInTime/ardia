import type { Box, Scene } from "./types";

const sidebar = { zoom: 1.65, x: 0, y: 0 };
const rail: Box = { left: "4px", top: "4px", width: "248px", bottom: "4px" };
const pair = ["ardia.dev", "wikipedia"];

export const highlights: Scene[] = [
  {
    version: "0.2.52",
    title: "Watch the update arrive.",
    text: "The Update button in the sidebar fills as the download progresses. One click installs and relaunches.",
    before: "Update found",
    after: "Downloading",
    steps: { during: [{ do: "update", version: "0.2.52" }] },
    camera: { zoom: 2.4, x: 0, y: 1 },
    spot: { left: "5px", bottom: "5px", width: "68px", height: "36px" },
  },
  {
    version: "0.2.51",
    title: "Pick your sidebar text size.",
    text: "Go from 11 to 20 pt. Rows, folders and Top Apps resize with the text.",
    before: "13 pt",
    after: "20 pt",
    steps: { during: [{ do: "range", key: "sidebarTextSize", from: 13, to: 20 }] },
    camera: sidebar,
    spot: [
      { left: "4px", top: "82px", width: "248px", height: "322px" },
      { left: "4px", top: "82px", width: "248px", height: "398px" },
    ],
  },
  {
    version: "0.2.49",
    title: "Split View panes can stack.",
    text: "Drop a tab on the top or bottom edge of a pane to put it above or below.",
    before: "Side by side",
    after: "Stacked",
    steps: { before: [{ do: "split", tabs: pair }], after: [{ do: "split", tabs: pair, stacked: true }] },
    spot: [
      { left: "calc(50% + 126px)", right: "9px", top: "9px", bottom: "9px" },
      { left: "256px", right: "9px", top: "calc(50% + 2px)", bottom: "9px" },
    ],
  },
  {
    version: "0.2.49",
    title: "Minimalism keeps the logos.",
    text: "In Minimalism mode, Top Apps can show site logos instead of letters.",
    before: "Letters",
    after: "Logos",
    steps: {
      before: [{ do: "set", key: "minimalismMode", value: true }],
      after: [{ do: "set", key: "minimalismPinnedIcons", value: "logos" }],
    },
    camera: { zoom: 2.2, x: 0, y: 0 },
    spot: { left: "4px", top: "47px", width: "248px", height: "46px" },
  },
  {
    version: "0.2.47",
    title: "Meet Minimalism mode.",
    text: "Just your tabs and the page. The address field and the sidebar buttons step aside.",
    before: "Everything",
    after: "Just tabs",
    steps: { after: [{ do: "set", key: "minimalismMode", value: true }] },
    camera: sidebar,
    spot: rail,
  },
  {
    version: "0.2.45",
    title: "Go edge to edge.",
    text: "Slide the page frame down until the page touches the window.",
    before: "Framed",
    after: "Edge to edge",
    steps: { during: [{ do: "range", key: "pageFrame", from: 9, to: 0 }] },
    camera: { zoom: 1.65, x: 1, y: 0 },
    spot: [
      { left: "256px", right: "9px", top: "9px", bottom: "9px" },
      { left: "256px", right: "3px", top: "3px", bottom: "3px" },
    ],
  },
  {
    version: "0.2.44",
    title: "Put the sidebar on the right.",
    text: "Your tabs, folders and Top Apps all move with it.",
    before: "Left",
    after: "Right",
    steps: { after: [{ do: "set", key: "sidebarSide", value: "right" }] },
    spot: [rail, { left: "calc(100% - 252px)", top: "4px", width: "248px", bottom: "4px" }],
  },
  {
    version: "0.2.34",
    title: "Drop a tab on a tab.",
    text: "Let go of one tab over another and the two become a group.",
    before: "Two loose tabs",
    after: "One group",
    steps: { after: [{ do: "group", tabs: ["spotify", "ycombinator"], name: "Side quests" }] },
    camera: sidebar,
    spot: [
      { left: "4px", top: "262px", width: "248px", height: "76px" },
      { left: "4px", top: "262px", width: "248px", height: "113px" },
    ],
  },
];
