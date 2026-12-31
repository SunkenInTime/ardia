import { ALL_PLATFORMS, DESKTOP_PLATFORMS, docsUrl, type FeatureItem } from "./schema.ts";

const splitGuide = docsUrl("split-view#split-view");
const peekGuide = docsUrl("split-view#peek");
const littleGuide = docsUrl("split-view#little-ardia");
const keyboard = "Settings › Shortcuts › Keyboard › Keyboard shortcuts";
const links = "Settings › Tabs › Links";
const splitClick = "Settings › Shortcuts › Clicks › Open a link in split view with";
const peekClick = "Settings › Shortcuts › Clicks › Peek a link with";
const showProfiles = "Settings › Profiles › All profiles › Show the profile switcher in the sidebar";
const newLittle = { label: "New Little Ardia window", mac: ["⌥", "⌘", "N"], pc: ["Ctrl", "Alt", "N"] };
const keepLittle = { label: "Open in Ardia", mac: ["⌘", "O"], pc: ["Ctrl", "O"] };
const dismiss = { label: "Dismiss", mac: ["Esc"], pc: ["Esc"] };
const preview = { label: "Peek at link", mac: ["⇧", "Click"], pc: ["Shift", "Click"] };

export const splitPeekLittleFeatures: readonly FeatureItem[] = [
  {
    slug: "split-view",
    title: "Split View",
    category: "split-peek-little",
    summary: "Read two or three pages side by side or stack them vertically.",
    description: "Keep a map beside a walking guide, or give a draft the top half of the window and put two sources below it. The pages share one sidebar row. A ring in your profile color marks the pane that receives keystrokes.",
    howTo: [
      "Open the first page and drag a second tab from the sidebar onto it.",
      "Move to the left, right, top or bottom edge and release when the preview shows the layout you want.",
      "Drag the divider to resize the panes, or double-click it to make them even.",
      "Drop a third tab on the edge of either pane, or choose Split View › Separate All Tabs to finish."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: splitGuide,
    startHereOrder: 3,
    settingsPath: splitClick,
    shortcuts: [
      { label: "Add right split", mac: ["⌃", "⇧", "="], pc: ["Ctrl", "\\"] },
      { label: "Add bottom split", mac: ["⌃", "⇧", "-"], pc: ["Ctrl", "Shift", "\\"] }
    ],
    since: "0.1.0",
    clip: "/feature-clips/split-view.mp4",
    poster: "/feature-clips/split-view.webp",
    clipAlt: "A system architecture diagram opens beside the Core API docs. Dragging the divider gives the diagram more room."
  },
  {
    slug: "peek",
    title: "Peek",
    category: "split-peek-little",
    summary: "Read a link in a card over the page you’re on.",
    description: "Check a footnote while your article holds its scroll position. Close the card to pick up where you left off, or keep the page as a tab. On desktop you can also put the two pages side by side.",
    howTo: [
      "Shift-click a link on desktop. On your phone, press and hold the link and choose Peek.",
      "Scroll inside the card to read the linked page.",
      "To keep the preview, choose Open as Tab or use Open in Split View on desktop.",
      "If you’re done reading, dismiss the card to return to the original page. On desktop, press Esc."
    ],
    platforms: ALL_PLATFORMS,
    docsHref: peekGuide,
    startHereOrder: 5,
    settingsPath: peekClick,
    shortcuts: [preview, { ...keepLittle, label: "Open as tab" }, dismiss],
    since: "0.2.40",
    clip: "/feature-clips/peek.mp4",
    poster: "/feature-clips/peek.webp",
    clipAlt: "The Tea House Guide opens in a Peek card over Kyoto Journal and closes to reveal the original link."
  },
  {
    slug: "little-ardia",
    title: "Little Ardia",
    category: "split-peek-little",
    summary: "Look something up in a small window with one page and no sidebar.",
    description: "Check a train time while you write a message, then close the window to get back to your draft. If you want to keep the page, Open in Ardia moves it into your main window without reloading it.",
    howTo: [
      "Choose File › New Little Ardia Window or use the window shortcut below.",
      "Type a search or paste an address and press Enter.",
      "Follow links in the small window and use Back to retrace your steps.",
      "Choose Open in Ardia to keep the page as a tab, or press Esc to close the window."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: littleGuide,
    startHereOrder: 4,
    settingsPath: keyboard + " › New Little Ardia Window",
    shortcuts: [newLittle, keepLittle, dismiss],
    since: "0.2.15",
    clip: "/feature-clips/little-ardia.mp4",
    poster: "/feature-clips/little-ardia.webp",
    clipAlt: "A single Little Ardia window switches from Core API Docs to System Architecture as a new address is entered in its bar."
  },
  {
    slug: "split-link",
    title: "Open a link beside the page",
    category: "split-peek-little",
    summary: "Open a link in a new pane to the right of its source.",
    description: "Compare a product with its specifications while both pages stay in view. You can change the click shortcut or use the link’s context menu.",
    howTo: [
      "Find a link on the page you want to keep in view.",
      "Right-click it and choose Open Link in Split View, or hold Option and Shift on Mac or Alt and Shift on PC as you click.",
      "Drag the divider to give the linked page more room."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: splitGuide,
    settingsPath: splitClick,
    shortcuts: [{ label: "Open link in split", mac: ["⌥", "⇧", "Click"], pc: ["Alt", "Shift", "Click"] }],
    since: "0.1.0",
    clip: "/feature-clips/split-link.mp4",
    poster: "/feature-clips/split-link.webp",
    clipAlt: "Option-Shift-clicking Explore coastal walks opens a trail map to the right of the Madeira guide."
  },
  {
    slug: "split-command",
    title: "Split from the Command Bar",
    category: "split-peek-little",
    summary: "Open a search or address beside your current page from the keyboard.",
    description: "Look up a term while the paragraph that mentions it stays visible. The split shortcut sends what you typed to a new pane on the right.",
    howTo: [
      "Press Command-L on Mac or Ctrl+L on Windows and Linux to open the Command Bar.",
      "Type a search or paste an address.",
      "Press Option-Return on Mac or Alt+Shift+Enter on Windows and Linux to open it beside the first page."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: splitGuide,
    hiddenGem: true,
    shortcuts: [
      { label: "Open in split", mac: ["⌥", "↩"], pc: ["Alt", "Shift", "Enter"] },
      { label: "Command Bar", mac: ["⌘", "L"], pc: ["Ctrl", "L"] }
    ],
    since: "0.2.46",
    clip: "/feature-clips/split-command.mp4",
    poster: "/feature-clips/split-command.webp",
    clipAlt: "The Command Bar opens Type Foundry beside a Form Studio project with Option-Return."
  },
  {
    slug: "split-sidebar",
    title: "Pair tabs in the sidebar",
    category: "split-peek-little",
    summary: "Drag one sidebar tab onto another to put the pages side by side.",
    description: "The half of the row you drop on sets the order of the pages. The two titles then share a row, so you can return to the pair together.",
    howTo: [
      "Open both tabs in the same window with the sidebar visible.",
      "Hold one tab over the middle of the other row. If a group preview appears, keep holding until you see the split preview.",
      "Move to the left or right half of the row and release when the preview shows the side you want."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: splitGuide,
    settingsPath: "Settings › Tabs › Tabs and Top Apps › Holding a tab over another tab",
    hiddenGem: true,
    since: "0.2.47",
    clip: "/feature-clips/split-sidebar.mp4",
    poster: "/feature-clips/split-sidebar.webp",
    clipAlt: "Dragging System Architecture onto the right half of the Core API Docs row pairs the pages in the sidebar."
  },
  {
    slug: "focus-pane",
    title: "Focus a pane",
    category: "split-peek-little",
    summary: "Move the keyboard from one page to another in a split.",
    description: "A ring in your profile color follows the active pane. Check it before you search a document or type in a form.",
    howTo: [
      "Click a page in a split and look for the colored ring around it.",
      "Use Focus Next Split Pane to move the ring to the next page.",
      "Use Focus Previous Split Pane to move back. On Linux, use Super in place of the Windows key."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: splitGuide,
    settingsPath: keyboard + " › Focus Next Split Pane",
    shortcuts: [
      { label: "Next pane", mac: ["⌃", "⇧", "]"], pc: ["Win", "Shift", "]"] },
      { label: "Previous pane", mac: ["⌃", "⇧", "["], pc: ["Win", "Shift", "["] }
    ],
    since: "0.1.0",
    clip: "/feature-clips/focus-pane.mp4",
    poster: "/feature-clips/focus-pane.webp",
    clipAlt: "The focus ring moves from Liner Notes to Vinyl Index and back as the active pane changes."
  },
  {
    slug: "balance-panes",
    title: "Even out a split",
    category: "split-peek-little",
    summary: "Double-click a divider to give the panes equal space again.",
    description: "Widen a table to read the last column, then restore the layout in one move. The same gesture evens out the heights of stacked pages.",
    howTo: [
      "Open two pages in Split View.",
      "Drag the divider toward one page to give the other more room.",
      "Double-click the divider in its new position to center it."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: splitGuide,
    hiddenGem: true,
    since: "0.2.47",
    clip: "/feature-clips/balance-panes.mp4",
    poster: "/feature-clips/balance-panes.webp",
    clipAlt: "The Madeira guide grows wider as the divider moves right. A double-click restores equal widths for the guide and trail map."
  },
  {
    slug: "move-pane",
    title: "Swap or move panes",
    category: "split-peek-little",
    summary: "Trade places with another pane or dock a page on a different edge.",
    description: "Move a draft from the right side of a split to the top so it has room for longer lines. The other pages stay open as the layout changes.",
    howTo: [
      "Point at the page you want to move and grab its Split View button.",
      "Drag over another pane to swap places, or toward an edge to dock there.",
      "Release when the preview shows the new arrangement."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: splitGuide,
    settingsPath: keyboard + " › Move Split Pane Left",
    shortcuts: [
      { label: "Move left", mac: ["⌃", "⌥", "←"], pc: ["Alt", "Shift", "Left"] },
      { label: "Move right", mac: ["⌃", "⌥", "→"], pc: ["Alt", "Shift", "Right"] },
      { label: "Move up", mac: ["⌃", "⌥", "↑"], pc: ["Alt", "Shift", "Up"] },
      { label: "Move down", mac: ["⌃", "⌥", "↓"], pc: ["Alt", "Shift", "Down"] }
    ],
    since: "0.2.49",
    clip: "/feature-clips/move-pane.mp4",
    poster: "/feature-clips/move-pane.webp",
    clipAlt: "The sourdough schedule moves to the right of the pantry index, then returns to the left."
  },
  {
    slug: "separate-panes",
    title: "Separate a split",
    category: "split-peek-little",
    summary: "Turn a split back into individual tabs without closing the pages.",
    description: "Take one page out of a three-way comparison and leave the other two together. You can also give every page its own row in one step.",
    howTo: [
      "Point at the pane you want to take out of the split.",
      "Click its Split View button.",
      "Choose Remove from Split View for just that page, or Separate All Tabs for the whole set."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: splitGuide,
    since: "0.1.0",
    clip: "/feature-clips/separate-panes.mp4",
    poster: "/feature-clips/separate-panes.webp",
    clipAlt: "Moss Survey leaves a three-page split, then Field Journal and Specimen Index return to individual sidebar rows."
  },
  {
    slug: "pin-split",
    title: "Pin a split",
    category: "split-peek-little",
    summary: "Pin a pair of pages as one sidebar row.",
    description: "Keep a project plan and its launch notes together above your everyday tabs. Selecting the pinned row brings back the whole comparison.",
    howTo: [
      "Put the pages in Split View and find their shared row in the sidebar.",
      "Drag the row into the pinned section above the regular tabs.",
      "Switch to another tab, then click the pinned row to bring both pages back."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: splitGuide,
    hiddenGem: true,
    since: "0.2.40",
    clip: "/feature-clips/pin-split.mp4",
    poster: "/feature-clips/pin-split.webp",
    clipAlt: "Q4 Roadmap and Launch Notes move together into the pinned rows. After a visit to Metrics Board, the pair returns in one split."
  },
  {
    slug: "peek-links",
    title: "Automatic Peek",
    category: "split-peek-little",
    summary: "Preview links to other sites from Top Apps and pinned tabs with a regular click.",
    description: "Read a link from your inbox while the original message stays underneath. A separate setting lets you preview links that would normally open a new tab.",
    howTo: [
      "Go to Settings › Tabs › Links and set Links to other sites open in to Peek.",
      "For links that request a new tab, choose Peek under Links that would open a new tab too.",
      "Click a link to another site in a Top App or pinned tab.",
      "Press Esc to dismiss the preview and return to the original page."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: peekGuide,
    settingsPath: links + " › Links to other sites open in",
    since: "0.2.43",
    clip: "/feature-clips/peek-links.mp4",
    poster: "/feature-clips/peek-links.webp",
    clipAlt: "A regular click in the pinned Kyoto Journal opens the Tea House Guide in Peek. Dismissing the card leaves the pin on its original page."
  },
  {
    slug: "peek-placement",
    title: "Move Peek controls",
    category: "split-peek-little",
    summary: "Put Peek’s buttons in the title bar or along either side of the card.",
    description: "Keep Close, Open as Tab and Open in Split View near the edge you reach most often. Choose the title bar to keep all three inside the card.",
    howTo: [
      "Go to Settings › Tabs › Links and find Show Peek buttons.",
      "Choose In the title bar, On the left or On the right.",
      "Shift-click a link and look for the controls in their new position."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: peekGuide,
    settingsPath: links + " › Show Peek buttons",
    since: "0.2.47",
    clip: "/feature-clips/peek-placement.mp4",
    poster: "/feature-clips/peek-placement.webp",
    clipAlt: "The controls on a Coastal Walks preview move from the title bar to the left side of the card, then to the right."
  },
  {
    slug: "persistent-peek",
    title: "Return to a Peek",
    category: "split-peek-little",
    summary: "Switch tabs and come back to the same open preview.",
    description: "Each Peek belongs to the tab that opened it. You can check a date on another page and return to the form in the card.",
    howTo: [
      "Shift-click a link to open a Peek.",
      "Leave the card open and select a different tab in the sidebar.",
      "Return to the original tab to continue reading the preview.",
      "Press Esc when you’re finished."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: peekGuide,
    shortcuts: [preview, dismiss],
    hiddenGem: true,
    since: "0.2.47",
    clip: "/feature-clips/persistent-peek.mp4",
    poster: "/feature-clips/persistent-peek.webp",
    clipAlt: "The Tea House Guide stays attached to Kyoto Journal during a visit to Print Archive and reappears when the journal is selected."
  },
  {
    slug: "little-links",
    title: "Little Ardia for outside links",
    category: "split-peek-little",
    summary: "Open links from email and chat in a small window of their own.",
    description: "Read a page from a message without adding a tab to your main window. If the page is worth keeping, move it to Ardia with its current scroll position.",
    howTo: [
      "Make Ardia your default browser.",
      "In Settings › Tabs › Links, turn on Open links from other apps in Little Ardia.",
      "Click a web link in an email or message.",
      "Press Esc to close the window or choose Open in Ardia to keep the page."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: littleGuide,
    settingsPath: links + " › Open links from other apps in Little Ardia",
    shortcuts: [keepLittle, dismiss],
    since: "0.2.15",
    clip: "/feature-clips/little-links.mp4",
    poster: "/feature-clips/little-links.webp",
    clipAlt: "A Madeira link from outside Ardia opens in a small window. Its coastal walks link leads to a trail map in the same window."
  },
  {
    slug: "little-global",
    title: "Little Ardia from any app",
    category: "split-peek-little",
    summary: "Open Little Ardia while another app is in front.",
    description: "Start a lookup without switching away from a document or conversation first. Ardia needs to be running, and Wayland desktops must allow global shortcuts.",
    howTo: [
      "In Settings › Tabs › Links, turn on Shortcut opens Little Ardia from other apps.",
      "Switch to another app and press Option-Command-N on Mac or Ctrl+Alt+N on Windows and Linux.",
      "Enter an address or search in the small window and press Enter.",
      "Press Esc to close the window when you’re done."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: littleGuide,
    settingsPath: links + " › Shortcut opens Little Ardia from other apps",
    shortcuts: [newLittle, dismiss],
    since: "0.2.47",
    clip: "/feature-clips/little-global.mp4",
    poster: "/feature-clips/little-global.webp",
    clipAlt: "Searching Settings for global shortcut reveals Shortcut opens Little Ardia from other apps, then the switch turns on."
  },
  {
    slug: "little-search",
    title: "Search with Little Ardia",
    category: "split-peek-little",
    summary: "Choose a destination in a search field before opening Little Ardia.",
    description: "Give Search with Little Ardia its own shortcut to bring up the field from another app. The shortcut starts unassigned. Pressing Esc dismisses the field without creating a window.",
    howTo: [
      "Open Settings › Shortcuts and find Search with Little Ardia in Keyboard shortcuts.",
      "Record an unused key combination and leave Ardia running.",
      "Press that combination in another app and type a search or address.",
      "Press Enter to open the result in Little Ardia, or Esc to cancel."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: littleGuide,
    settingsPath: keyboard + " › Search with Little Ardia",
    hiddenGem: true,
    since: "0.2.52",
    clip: "/feature-clips/little-search.mp4",
    poster: "/feature-clips/little-search.webp",
    clipAlt: "Searching Settings for a custom Control-Option-Command-S shortcut reveals Search with Little Ardia in Keyboard shortcuts."
  },
  {
    slug: "little-on-top",
    title: "Keep Little Ardia on top",
    category: "split-peek-little",
    summary: "Keep a reference page visible while you work in another window.",
    description: "Pin a recipe above a shopping list, then unpin it when you need the space. You can also set the default for new Little Ardia windows. On Linux, this control is available on X11.",
    howTo: [
      "Open a page in Little Ardia and find the pin in its bar.",
      "Click the pin if it’s empty, then select another window to see the page stay on top.",
      "Click the filled pin to let other windows cover this one.",
      "To change the default, set Keep Little Ardia on top of other windows in Settings › Tabs › Links."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: littleGuide,
    settingsPath: links + " › Keep Little Ardia on top of other windows",
    since: "0.2.52",
    clip: "/feature-clips/little-on-top.mp4",
    poster: "/feature-clips/little-on-top.webp",
    clipAlt: "A Settings search locates Keep Little Ardia on top of other windows and the default switches on for new windows."
  },
  {
    slug: "little-pinch",
    title: "Pinch to close or expand",
    category: "split-peek-little",
    summary: "Use a two-finger gesture to keep or dismiss a Little Ardia page.",
    description: "Spread your fingers to move the page into your main window as a tab. Pinch inward to close the small window. The same gestures work on a Peek card.",
    howTo: [
      "Open a page in Little Ardia on a Mac with a trackpad.",
      "Move the pointer over the page.",
      "Spread two fingers on the trackpad to keep the page, or pinch them together to dismiss it."
    ],
    platforms: ["mac"],
    docsHref: littleGuide,
    hiddenGem: true,
    since: "0.2.46",
    clip: "/feature-clips/little-pinch.mp4",
    poster: "/feature-clips/little-pinch.webp",
    clipAlt: "Liner Notes shrinks under a pinch, expands under a spread, and settles back into the same Little Ardia window."
  },
  {
    slug: "little-profile",
    title: "Change profiles in Little Ardia",
    category: "split-peek-little",
    summary: "Switch a Little Ardia page to the profile with the right account.",
    description: "If a work link opens in your personal profile, change profiles in the small window. Open in Ardia keeps the page in the profile you chose.",
    howTo: [
      "With at least two profiles, open the link in Little Ardia.",
      "Click the profile dot or icon at the right end of the bar. If it’s missing, turn on Show the profile switcher in the sidebar in Settings › Profiles.",
      "Choose the profile you use for that site.",
      "Select Open in Ardia to keep the page in that profile’s tabs."
    ],
    platforms: DESKTOP_PLATFORMS,
    docsHref: littleGuide,
    settingsPath: showProfiles,
    shortcuts: [{ label: "Next profile", mac: ["⌥", "⌘", "→"], pc: ["Ctrl", "Alt", "Right"] }, keepLittle],
    since: "0.2.40",
    clip: "/feature-clips/little-profile.mp4",
    poster: "/feature-clips/little-profile.webp",
    clipAlt: "The profile shortcut switches Form Studio from Product to Studio in the same Little Ardia window."
  }
];
