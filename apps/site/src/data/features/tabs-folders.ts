import type { FeatureItem } from "./schema.ts";

export const tabsFoldersFeatures: readonly FeatureItem[] = [
  {
    "slug": "pinned-tabs",
    "title": "Pinned tabs",
    "category": "tabs-folders",
    "summary": "Keep a page above the divider with its title in view.",
    "description": "Pin a project board or reading list to give it a permanent row in this Space. Clear leaves it in place, and closing the page keeps the pin.",
    "howTo": [
      "Open the page you want to keep.",
      "Right-click its sidebar row and choose Pin Tab.",
      "Drag the pin above or below another pin to set the order.",
      "To put it back in the regular list, select it and use the pin shortcut again."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "shortcuts": [
      {
        "mac": [
          "⌥",
          "⇧",
          "⌘",
          "D"
        ],
        "pc": [
          "Ctrl",
          "Alt",
          "Shift",
          "D"
        ]
      }
    ],
    "since": "0.2.7",
    "settingsPath": "Settings › Tabs › Tabs and Top Apps › Reopen closed pinned tabs at their pinned URL",
    "clip": "/feature-clips/pinned-tabs.mp4",
    "poster": "/feature-clips/pinned-tabs.webp",
    "clipAlt": "Form Studio moves above the divider as a pin, then returns to the regular tab list."
  },
  {
    "slug": "return-to-pin",
    "title": "Back to the pinned address",
    "category": "tabs-folders",
    "summary": "Go straight back to the page you pinned.",
    "description": "A pin remembers its starting address as you follow links. You can open a thread from a pinned inbox and return to the inbox without stepping back through every message.",
    "howTo": [
      "Open a pinned tab and follow a link in that tab.",
      "Click outside any text field on the page.",
      "Press ⌘↩ on Mac or Ctrl+Enter on Windows or Linux. You can also right-click the row and choose Reset Pinned Tab."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "hiddenGem": true,
    "shortcuts": [
      {
        "mac": [
          "⌘",
          "↩"
        ],
        "pc": [
          "Ctrl",
          "Enter"
        ]
      }
    ],
    "since": "0.1.0",
    "settingsPath": "Settings › Tabs › Tabs and Top Apps › Reopen closed pinned tabs at their pinned URL",
    "clip": "/feature-clips/return-to-pin.mp4",
    "poster": "/feature-clips/return-to-pin.webp",
    "clipAlt": "The Madeira pin returns from Coastal Walks to its saved island guide."
  },
  {
    "slug": "edit-pin",
    "title": "Change a pinned address",
    "category": "tabs-folders",
    "summary": "Change where a pin takes you without moving the row.",
    "description": "When a dashboard moves, give the existing pin its new address. You can save the page you’re viewing or enter an address by hand.",
    "howTo": [
      "Navigate to the new page in the pinned tab.",
      "Right-click the pin and open Customize.",
      "Choose Replace Pinned URL with Current. To type a different address, choose Edit Pinned URL… instead."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "hiddenGem": true,
    "since": "0.1.0",
    "settingsPath": "Settings › Tabs › Tabs and Top Apps › Reopen closed pinned tabs at their pinned URL",
    "clip": "/feature-clips/edit-pin.mp4",
    "poster": "/feature-clips/edit-pin.webp",
    "clipAlt": "The Kyoto Journal pin adopts Tea House Guide as its saved address."
  },
  {
    "slug": "unload-pin",
    "title": "Unload a pin",
    "category": "tabs-folders",
    "summary": "Close a pinned page and keep its spot in the sidebar.",
    "description": "The minus button unloads the page behind a pin. On a pinned group, the same button unloads all its pages together.",
    "howTo": [
      "Hover over a loaded pin or pinned group.",
      "Click − once. The row stays in place.",
      "Select the pin to load its page again. Clicking the × on an unloaded pin removes it."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "hiddenGem": true,
    "since": "0.2.41",
    "settingsPath": "Settings › Tabs › Tabs and Top Apps › Sleeping and unloaded tabs",
    "shortcuts": [
      {
        "label": "Unload the active pin",
        "mac": [
          "⌘",
          "W"
        ],
        "pc": [
          "Ctrl",
          "W"
        ]
      }
    ],
    "clip": "/feature-clips/unload-pin.mp4",
    "poster": "/feature-clips/unload-pin.webp",
    "clipAlt": "Set lists unloads, keeps its pinned row, then opens again in the same spot."
  },
  {
    "slug": "collapse-pins",
    "title": "Collapse pinned tabs",
    "category": "tabs-folders",
    "summary": "Fold the pinned section away to see more open tabs.",
    "description": "The Pinned label on the divider folds the rows and folders above it. Your most recent loaded pin can stay visible, and each Space remembers the setting.",
    "howTo": [
      "Move the pointer to the divider below your pins.",
      "Click Pinned at the left end of the divider.",
      "Click Pinned again to bring the rows and folders back."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "hiddenGem": true,
    "since": "0.2.43",
    "settingsPath": "Settings › Shortcuts › Keyboard",
    "clip": "/feature-clips/collapse-pins.mp4",
    "poster": "/feature-clips/collapse-pins.webp",
    "clipAlt": "The Research pins fold above the tab list, then expand again."
  },
  {
    "slug": "tab-groups",
    "title": "Tab groups",
    "category": "tabs-folders",
    "summary": "Collect related tabs under one name.",
    "description": "A group gives a project its own heading in the tab list. Collapse it to save space or choose Ungroup to keep the pages as separate tabs.",
    "howTo": [
      "Select one or more tabs in the sidebar. On a phone, open a tab’s menu in the deck and choose New Group…",
      "On desktop, press ⌃⌘N on Mac, Ctrl+Win+N on Windows or Ctrl+Super+N on Linux.",
      "Give the group a name, then add any other pages you need.",
      "Select the group heading to fold or expand it."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux",
      "iphone",
      "android"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "shortcuts": [
      {
        "label": "Group selection · Use Super for Win on Linux",
        "mac": [
          "⌃",
          "⌘",
          "N"
        ],
        "pc": [
          "Ctrl",
          "Win",
          "N"
        ]
      }
    ],
    "since": "0.1.0",
    "settingsPath": "Settings › Shortcuts › Keyboard",
    "clip": "/feature-clips/tab-groups.mp4",
    "poster": "/feature-clips/tab-groups.webp",
    "clipAlt": "Launch Notes and Metrics Board form a blue Launch group that folds to one row."
  },
  {
    "slug": "nested-groups",
    "title": "Nested folders",
    "category": "tabs-folders",
    "summary": "Put smaller folders inside a project group.",
    "description": "Keep drafts, sources and reviews in separate folders under one heading. You can fold a single folder or collapse the entire project.",
    "howTo": [
      "Right-click the parent group in the sidebar.",
      "Choose Customize › New Nested Group.",
      "Rename the new group and drag the tabs you want into it.",
      "Collapse the parent to tuck away all its folders."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.2.40",
    "clip": "/feature-clips/nested-groups.mp4",
    "poster": "/feature-clips/nested-groups.webp",
    "clipAlt": "A Diagnostics folder with Perf Traces and Schema Diff appears inside Release prep."
  },
  {
    "slug": "group-drop",
    "title": "Drop to group",
    "category": "tabs-folders",
    "summary": "Drag one tab onto another to make a group.",
    "description": "The center of a row is a target for grouping. If you hold longer, the preview changes to Split View.",
    "howTo": [
      "In Settings › Tabs › Tabs and Top Apps, set Holding a tab over another tab to “Group, then split view”.",
      "Drag a tab to the center of an ungrouped row and pause.",
      "Release as soon as the group preview appears.",
      "Right-click the new heading and choose Rename… to name the group."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/settings#tabs",
    "hiddenGem": true,
    "since": "0.2.34",
    "settingsPath": "Settings › Tabs › Tabs and Top Apps › Holding a tab over another tab",
    "clip": "/feature-clips/group-drop.mp4",
    "poster": "/feature-clips/group-drop.webp",
    "clipAlt": "Market Notes drops onto Pantry Index and the two pages form a group."
  },
  {
    "slug": "group-search",
    "title": "Search a closed folder",
    "category": "tabs-folders",
    "summary": "Find a page inside a collapsed group without opening the folder.",
    "description": "The preview lists the tabs you used most recently first. Filter the list to jump straight to a page in a large folder.",
    "howTo": [
      "Click an expanded group’s heading to collapse it.",
      "Rest the pointer over the heading until its preview opens.",
      "Type part of the page title in the search field.",
      "Click a result or use the arrow keys and press Enter."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "hiddenGem": true,
    "since": "0.2.41",
    "clip": "/feature-clips/group-search.mp4",
    "poster": "/feature-clips/group-search.webp",
    "clipAlt": "The collapsed Infrastructure folder reveals its preview, filters to Service logs and opens the result."
  },
  {
    "slug": "group-new-tab",
    "title": "New tab in a group",
    "category": "tabs-folders",
    "summary": "Open your next page inside the current group.",
    "description": "New Tab in Group files the page as soon as you open it. You can keep adding sources to a research folder without dragging each one into place.",
    "howTo": [
      "Expand the group and select one of its tabs.",
      "Press ⌥⌘T on Mac or Ctrl+Alt+T on Windows or Linux.",
      "Type a search or address and press Enter."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "shortcuts": [
      {
        "mac": [
          "⌥",
          "⌘",
          "T"
        ],
        "pc": [
          "Ctrl",
          "Alt",
          "T"
        ]
      }
    ],
    "since": "0.1.0",
    "settingsPath": "Settings › Shortcuts › Keyboard",
    "clip": "/feature-clips/group-new-tab.mp4",
    "poster": "/feature-clips/group-new-tab.webp",
    "clipAlt": "A new Tide Table tab joins Madeira and Coastal Walks in the Weekend group."
  },
  {
    "slug": "pinned-folders",
    "title": "Pinned folders",
    "category": "tabs-folders",
    "summary": "Keep an entire project above the Clear button.",
    "description": "A pinned folder keeps its tabs and nested groups together when you clear the rest of the sidebar. You can collapse it to leave just the project name in view.",
    "howTo": [
      "Group the pages you want to keep.",
      "Right-click the group heading and choose Pin Group, or drag it above the divider.",
      "Drag more tabs onto the folder to keep them with the project.",
      "Choose Unpin Group from the heading’s menu to return it to the regular tab list."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.1.0",
    "settingsPath": "Settings › Tabs › Tabs and Top Apps › Reopen closed pinned tabs at their pinned URL",
    "clip": "/feature-clips/pinned-folders.mp4",
    "poster": "/feature-clips/pinned-folders.webp",
    "clipAlt": "The References folder moves above the divider with Type Foundry and Motion Archive inside."
  },
  {
    "slug": "shared-folders",
    "title": "Share a pinned folder",
    "category": "tabs-folders",
    "summary": "Share a folder of links with someone through iCloud Drive.",
    "description": "Ardia puts the shared folder in Ardia Shared on iCloud Drive. Each person can add links from their own profile.",
    "howTo": [
      "On Mac, make sure iCloud Drive is on and pin the folder you want to share.",
      "Right-click the pinned folder and choose Share Folder…",
      "Choose who can access it in the Mac share sheet and send the invitation.",
      "Drag a tab into the shared folder to add its link for everyone."
    ],
    "platforms": [
      "mac"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.2.44"
  },
  {
    "slug": "multi-select",
    "title": "Select several tabs",
    "category": "tabs-folders",
    "summary": "Select individual tabs or a whole range for one action.",
    "description": "Pick scattered pages with a modifier key or select neighboring rows with Shift. You can move the selection together or turn it into a group.",
    "howTo": [
      "Click the first tab in the sidebar.",
      "Command-click more rows on Mac or Ctrl-click them on Windows or Linux. To select a range, Shift-click the last row.",
      "Right-click a selected row to see actions for the whole selection.",
      "Choose a destination under Move to or drag the selection into a folder."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.1.0",
    "clip": "/feature-clips/multi-select.mp4",
    "poster": "/feature-clips/multi-select.webp",
    "clipAlt": "A Shift-click selects three Music tabs and one shortcut groups all three."
  },
  {
    "slug": "tab-labels",
    "title": "Tab names and icons",
    "category": "tabs-folders",
    "summary": "Give similar tabs distinct names and icons.",
    "description": "A short label makes two documents from the same site easier to tell apart. Reset Name and Reset Icon restore the site’s own labels.",
    "howTo": [
      "Double-click a tab’s title in the sidebar.",
      "Type a name and press Enter.",
      "Right-click the row and choose Customize › Change Icon…",
      "Choose an emoji or symbol for the tab."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.1.0",
    "settingsPath": "Settings › Shortcuts › Keyboard",
    "clip": "/feature-clips/tab-labels.mp4",
    "poster": "/feature-clips/tab-labels.webp",
    "clipAlt": "The Sourdough Timing tab gets the shorter name Weekend loaf."
  },
  {
    "slug": "clear-tabs",
    "title": "Clear unpinned tabs",
    "category": "tabs-folders",
    "summary": "Clear ordinary tabs while keeping pins and playing audio.",
    "description": "On desktop, Clear closes unpinned tabs in the current Space and leaves pages playing sound open. Undo brings the cleared tabs back together.",
    "howTo": [
      "Pin any pages you want to keep.",
      "Hover over the divider above your regular tabs and click Clear. On a phone, use Close All Tabs in the tab deck.",
      "Choose Undo if you want the tabs back."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux",
      "iphone",
      "android"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "shortcuts": [
      {
        "mac": [
          "⇧",
          "⌘",
          "K"
        ],
        "pc": [
          "Ctrl",
          "Shift",
          "K"
        ]
      }
    ],
    "since": "0.2.6",
    "settingsPath": "Settings › Tabs › Layout › Show buttons",
    "clip": "/feature-clips/clear-tabs.mp4",
    "poster": "/feature-clips/clear-tabs.webp",
    "clipAlt": "Clear removes the Product tabs below the divider and leaves Feedback inbox and Team goals in place."
  },
  {
    "slug": "clean-up",
    "title": "Clean Up Tabs",
    "category": "tabs-folders",
    "summary": "Close tabs you haven’t used lately in one pass.",
    "description": "Clean Up Tabs closes extra copies and tabs you haven’t used within your chosen interval. With automatic cleanup off, it uses 12 hours. Recover individual pages from Recently Cleaned.",
    "howTo": [
      "Open the Space you want to clean up.",
      "Press ⌥⌘K on Mac or Ctrl+Alt+K on Windows or Linux.",
      "Click the chevron beside New Tab and open Recently Closed › Recently Cleaned.",
      "Select any page you want to bring back."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "shortcuts": [
      {
        "mac": [
          "⌥",
          "⌘",
          "K"
        ],
        "pc": [
          "Ctrl",
          "Alt",
          "K"
        ]
      }
    ],
    "since": "0.1.0",
    "settingsPath": "Settings › Tabs › Clean up › Close unused tabs after",
    "clip": "/feature-clips/clean-up.mp4",
    "poster": "/feature-clips/clean-up.webp",
    "clipAlt": "Clean Up Tabs removes two old field notes while the recent survey pages stay open."
  },
  {
    "slug": "auto-archive",
    "title": "Automatic tab cleanup",
    "category": "tabs-folders",
    "summary": "Choose how long Ardia keeps inactive tabs open.",
    "description": "Ardia checks for unused tabs automatically. On desktop it protects active pages, pins, groups and split views. On a phone, inactive tabs move to the archive.",
    "howTo": [
      "Open Settings › Tabs and find Clean up.",
      "Choose an interval under Close unused tabs after. On a phone, look for Archive Inactive Tabs.",
      "To recover a page on desktop, open the menu beside New Tab and choose Recently Closed › Recently Cleaned. On a phone, open the archive.",
      "Choose Never to turn automatic cleanup off."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux",
      "iphone",
      "android"
    ],
    "docsHref": "https://ardia.dev/docs/settings#tabs",
    "since": "0.1.0",
    "settingsPath": "Settings › Tabs › Clean up › Close unused tabs after",
    "clip": "/feature-clips/auto-archive.mp4",
    "poster": "/feature-clips/auto-archive.webp",
    "clipAlt": "Two inactive story tabs disappear automatically while Kyoto Journal stays open."
  },
  {
    "slug": "restore-groups",
    "title": "Recently Deleted Groups",
    "category": "tabs-folders",
    "summary": "Bring back a deleted group with its tabs.",
    "description": "Deleted groups stay in Recently Deleted Groups for a week. A group you closed goes to Recently Closed instead.",
    "howTo": [
      "Click the chevron beside New Tab in the sidebar.",
      "Choose Recently Closed › Recently Deleted Groups.",
      "Choose the group by name to restore it.",
      "Expand its heading to pick up where you left off."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "hiddenGem": true,
    "since": "0.2.3",
    "settingsPath": "Settings › Tabs › New tabs › Show tab menu button",
    "clip": "/feature-clips/restore-groups.mp4",
    "poster": "/feature-clips/restore-groups.webp",
    "clipAlt": "Recently Closed restores the Type studies folder with Type Foundry and Brand Kit together."
  },
  {
    "slug": "tidy-tabs",
    "title": "Tidy Tabs",
    "category": "tabs-folders",
    "summary": "Group loose tabs by site in one click.",
    "description": "Tidy appears on the desktop divider when you have more than six ordinary tabs and Tidy Tabs is on. It leaves pins alone and offers Undo to restore the previous layout.",
    "howTo": [
      "Turn on Tidy Tabs under Settings › Tabs › Clean up.",
      "Open several pages from the same site among your regular tabs.",
      "Hover over the divider and click Tidy. On a phone, choose Tidy Tabs in the tab deck.",
      "Expand a new group to see its pages or choose Undo to restore the list."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux",
      "iphone",
      "android"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.2.47",
    "settingsPath": "Settings › Tabs › Clean up › Tidy Tabs",
    "clip": "/feature-clips/tidy-tabs.mp4",
    "poster": "/feature-clips/tidy-tabs.webp",
    "clipAlt": "Tidy gathers three Type Foundry pages and two Motion Archive pages into separate site groups."
  },
  {
    "slug": "tidy-pins",
    "title": "Tidy Pins",
    "category": "tabs-folders",
    "summary": "Gather loose pins from the same site into folders.",
    "description": "Tidy Pins removes duplicate pins and files pages in matching folders. Two or more loose pins from one site can form a new folder.",
    "howTo": [
      "Open the command bar and type Tidy Pins.",
      "Select Tidy Pins and press Enter.",
      "Open a folder to review its links, or choose Undo to restore the old arrangement."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "hiddenGem": true,
    "since": "0.2.40",
    "settingsPath": "Settings › Shortcuts › Keyboard",
    "clip": "/feature-clips/tidy-pins.mp4",
    "poster": "/feature-clips/tidy-pins.webp",
    "clipAlt": "Tidy Pins gathers three recipe pins into a single folder in the Kitchen sidebar."
  },
  {
    "slug": "duplicate-tabs",
    "title": "Close duplicate tabs",
    "category": "tabs-folders",
    "summary": "Close extra copies of the same page.",
    "description": "Ardia checks unpinned tabs for matching addresses. Separate views of a site, such as two folders in your inbox, can stay open together.",
    "howTo": [
      "Open the sidebar menu beside New Tab or the File menu.",
      "Choose Close Duplicate Tabs. On a phone, use the same action in the tab deck.",
      "Check the remaining pages and choose Undo if you need the extra copies."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux",
      "iphone",
      "android"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.2.49",
    "settingsPath": "Settings › Shortcuts › Keyboard",
    "clip": "/feature-clips/duplicate-tabs.mp4",
    "poster": "/feature-clips/duplicate-tabs.webp",
    "clipAlt": "Close Duplicate Tabs removes extra copies of Launch Notes and Metrics Board."
  },
  {
    "slug": "sort-tabs",
    "title": "Sort by site or title",
    "category": "tabs-folders",
    "summary": "Order tabs by site or title without creating folders.",
    "description": "Sort the main list or just the pages inside one group. Existing groups keep their places and pinned rows stay put.",
    "howTo": [
      "Right-click an empty part of the sidebar and open Sort Tabs.",
      "Choose By Site to bring related addresses together or By Title for alphabetical order.",
      "To sort a single group, right-click its heading and choose Sort Tabs › By Site or By Title."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.2.49",
    "settingsPath": "Settings › Shortcuts › Keyboard",
    "clip": "/feature-clips/sort-tabs.mp4",
    "poster": "/feature-clips/sort-tabs.webp",
    "clipAlt": "Sort Tabs by Title moves Live Sessions above Synth Patchbook and Vinyl Index while the pins stay put."
  },
  {
    "slug": "reopen-tabs",
    "title": "Reopen a closed tab",
    "category": "tabs-folders",
    "summary": "Recover a closed tab with its place and history.",
    "description": "Reopen Closed Tab brings back the last page you closed. On desktop you can go back and forward within the restored tab or pick an older page from Recently Closed.",
    "howTo": [
      "Press ⇧⌘T on Mac or Ctrl+Shift+T on Windows or Linux. On a phone, choose Reopen Closed Tab.",
      "Repeat the shortcut to step back through earlier closures.",
      "For a specific page, click the chevron beside New Tab and choose it from Recently Closed."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux",
      "iphone",
      "android"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "shortcuts": [
      {
        "mac": [
          "⇧",
          "⌘",
          "T"
        ],
        "pc": [
          "Ctrl",
          "Shift",
          "T"
        ]
      }
    ],
    "since": "0.1.0",
    "settingsPath": "Settings › Tabs › New tabs › Show tab menu button",
    "clip": "/feature-clips/reopen-tabs.mp4",
    "poster": "/feature-clips/reopen-tabs.webp",
    "clipAlt": "System Architecture closes, then reopens beside Core API Docs in its original position."
  },
  {
    "slug": "undo-tab-moves",
    "title": "Undo a sidebar move",
    "category": "tabs-folders",
    "summary": "Undo a move, a pin or a change to a folder.",
    "description": "Outside text fields, Undo can put a tab back where it was before you moved or closed it. Inside a text field, it still undoes typing.",
    "howTo": [
      "Open Settings › Shortcuts › Keyboard and enable undo for closing and moving tabs.",
      "Move a tab to a different position or folder.",
      "With the focus outside a text field, press ⌘Z on Mac or Ctrl+Z on Windows or Linux.",
      "Press ⇧⌘Z or Ctrl+Shift+Z to redo the change."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/shortcuts",
    "hiddenGem": true,
    "shortcuts": [
      {
        "label": "Undo",
        "mac": [
          "⌘",
          "Z"
        ],
        "pc": [
          "Ctrl",
          "Z"
        ]
      },
      {
        "label": "Redo",
        "mac": [
          "⇧",
          "⌘",
          "Z"
        ],
        "pc": [
          "Ctrl",
          "Shift",
          "Z"
        ]
      }
    ],
    "since": "0.2.51",
    "settingsPath": "Settings › Shortcuts › Keyboard › ⌘Z undoes closing and moving tabs",
    "clip": "/feature-clips/undo-tab-moves.mp4",
    "poster": "/feature-clips/undo-tab-moves.webp",
    "clipAlt": "Fern Atlas moves into the pins and Undo restores the original sidebar order."
  },
  {
    "slug": "reuse-open-tabs",
    "title": "Switch to existing tabs",
    "category": "tabs-folders",
    "summary": "Go to a page you already have open when you follow its link.",
    "description": "Ardia checks the destination profile for a matching tab, including pinned rows and excluding Top Apps. Links that open in the same tab, Peek, Little Ardia or an installed app still follow their usual routes.",
    "howTo": [
      "Open Settings › Tabs › Links.",
      "Set Switch to existing tabs to In this window or In all windows.",
      "Follow a link that would open a new tab for a page already open in that profile.",
      "To open another copy deliberately, middle-click the link."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.2.53",
    "settingsPath": "Settings › Tabs › Links › Switch to existing tabs",
    "clip": "/feature-clips/reuse-open-tabs.mp4",
    "poster": "/feature-clips/reuse-open-tabs.webp",
    "clipAlt": "The island guide opens the existing Coastal Walks tab without adding another copy."
  },
  {
    "slug": "after-close",
    "title": "Choose the next tab",
    "category": "tabs-folders",
    "summary": "Choose which page comes forward when you close a tab.",
    "description": "Return to the last page you used or keep moving through neighboring tabs in order. With tabs across the top, the neighbors are to the left and right.",
    "howTo": [
      "Open Settings › Tabs › Switching tabs.",
      "Under After closing a tab, pick Previously active tab, Tab above or Tab below.",
      "Open a tab in the middle of your list and close it to try the new behavior."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/settings#tabs",
    "since": "0.2.49",
    "settingsPath": "Settings › Tabs › Switching tabs › After closing a tab",
    "shortcuts": [
      {
        "label": "Close tab",
        "mac": [
          "⌘",
          "W"
        ],
        "pc": [
          "Ctrl",
          "W"
        ]
      }
    ],
    "clip": "/feature-clips/after-close.mp4",
    "poster": "/feature-clips/after-close.webp",
    "clipAlt": "Closing Coastal Walks selects Tide Table directly below it, skipping the previously active Madeira guide."
  },
  {
    "slug": "new-tab-position",
    "title": "New tab position",
    "category": "tabs-folders",
    "summary": "Open tabs at the top, at the bottom or beside the current tab.",
    "description": "Choose where new pages enter the list. Links from other apps can still go just below the pins, even when you add other tabs at the bottom.",
    "howTo": [
      "Open Settings › Tabs › New tabs.",
      "Under Add new tabs, choose At the top, At the bottom or Below the current tab.",
      "Open a new tab from the middle of the list to check its placement.",
      "For outside links, turn on Put external links first when they open as tabs under Links."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/settings#tabs",
    "since": "0.1.0",
    "settingsPath": "Settings › Tabs › New tabs › Add new tabs",
    "shortcuts": [
      {
        "label": "New tab",
        "mac": [
          "⌘",
          "T"
        ],
        "pc": [
          "Ctrl",
          "T"
        ]
      }
    ],
    "clip": "/feature-clips/new-tab-position.mp4",
    "poster": "/feature-clips/new-tab-position.webp",
    "clipAlt": "Tea House Guide opens directly below Kyoto Journal, ahead of Print Archive."
  },
  {
    "slug": "group-links",
    "title": "Group links as you open them",
    "category": "tabs-folders",
    "summary": "Keep background links together with the page they came from.",
    "description": "A search results page and the links you open from it can share a group. You can keep reading the original page while the other tabs load.",
    "howTo": [
      "Open Settings › Shortcuts › Clicks.",
      "Turn on the option to create tab groups when you Command-click or Ctrl-click links.",
      "Command-click links on Mac or Ctrl-click them on Windows or Linux.",
      "Expand the group in the sidebar to see the source and its links."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/settings",
    "hiddenGem": true,
    "since": "0.1.0",
    "settingsPath": "Settings › Shortcuts › Clicks › ⌘-clicking links creates tab groups",
    "clip": "/feature-clips/group-links.mp4",
    "poster": "/feature-clips/group-links.webp",
    "clipAlt": "Command-clicking Tea House Guide groups the new background page with Kyoto Journal."
  },
  {
    "slug": "jump-to-new-tab",
    "title": "Jump to a background tab",
    "category": "tabs-folders",
    "summary": "Jump to a background tab before the notification disappears.",
    "description": "When a link opens in the background, New Tab Created appears briefly over the page. Click it to go straight to the new tab or let it fade to keep reading.",
    "howTo": [
      "Find a link on the current page.",
      "Middle-click it, or Command-click on Mac or Ctrl-click on Windows or Linux.",
      "Click New Tab Created near the top of the page."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "hiddenGem": true,
    "since": "0.2.46",
    "clip": "/feature-clips/jump-to-new-tab.mp4",
    "poster": "/feature-clips/jump-to-new-tab.webp",
    "clipAlt": "A background link opens Coastal Walks, and clicking New Tab Created switches to the trail map."
  },
  {
    "slug": "toolbar-swipe",
    "title": "Swipe through tabs",
    "category": "tabs-folders",
    "summary": "Swipe across the address bar to switch to a neighboring tab.",
    "description": "On Mac, the gesture works on the toolbar and on the address bar in the sidebar. On a phone, swipe across the browser bar with one finger.",
    "howTo": [
      "On Mac, turn on Swipe between tabs under Settings › Tabs › Tabs and Top Apps.",
      "Place the pointer over the toolbar or sidebar address bar.",
      "Swipe horizontally with two fingers on the trackpad.",
      "Swipe the other way to return."
    ],
    "platforms": [
      "mac",
      "iphone",
      "android"
    ],
    "docsHref": "https://ardia.dev/docs/settings#tabs",
    "hiddenGem": true,
    "since": "0.2.49",
    "settingsPath": "Settings › Tabs › Tabs and Top Apps › Swipe between tabs",
    "clip": "/feature-clips/toolbar-swipe.mp4",
    "poster": "/feature-clips/toolbar-swipe.webp",
    "clipAlt": "A two-finger swipe over the toolbar switches from Core API Docs to System Architecture and back."
  },
  {
    "slug": "tab-hover",
    "title": "Tab hover cards",
    "category": "tabs-folders",
    "summary": "Check a tab’s address without leaving the current page.",
    "description": "Rest the pointer on a row to see the site’s domain and quick actions. You can also show the full address to tell similar pages apart.",
    "howTo": [
      "Turn on Show tab hover menu under Settings › Tabs › Tabs and Top Apps.",
      "For the whole URL, enable Show full address in tab hover menu.",
      "Pause over a tab in the sidebar to read the card.",
      "Move away to dismiss it."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/settings#tabs",
    "since": "0.1.0",
    "settingsPath": "Settings › Tabs › Tabs and Top Apps › Show tab hover menu",
    "clip": "/feature-clips/tab-hover.mp4",
    "poster": "/feature-clips/tab-hover.webp",
    "clipAlt": "The Form Studio hover card shows its domain and the Pin action adds a Top Apps tile."
  },
  {
    "slug": "drop-links",
    "title": "Drop links into the sidebar",
    "category": "tabs-folders",
    "summary": "Drag a link into the sidebar to save it for later.",
    "description": "Drop a link between rows to open a background tab in that spot. The pinned section and Top Apps turn the same link into a pin or tile.",
    "howTo": [
      "Drag a link from the page toward the sidebar.",
      "Point between two rows or below the last tab to add it at the end.",
      "Release when the insertion line appears.",
      "Select the new tab when you’re ready to read it."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.2.51",
    "clip": "/feature-clips/drop-links.mp4",
    "poster": "/feature-clips/drop-links.webp",
    "clipAlt": "The Tea House Guide link appears below the last sidebar row as a background tab while Kyoto Journal stays open."
  },
  {
    "slug": "move-between-windows",
    "title": "Move tabs between windows",
    "category": "tabs-folders",
    "summary": "Move a tab to a specific spot in another window.",
    "description": "Give a project its own window while keeping the rest of your tabs where they are. With Share tabs across windows off, you can choose exactly where a page goes in the other sidebar.",
    "howTo": [
      "Arrange two Ardia windows so you can see both sidebars.",
      "Drag a tab from the first window into the other sidebar.",
      "Move the pointer between the rows where you want the tab.",
      "Release at the insertion line and select the moved tab."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/sidebar-and-tabs",
    "since": "0.1.0",
    "settingsPath": "Settings › Tabs › New tabs › Share tabs across windows",
    "clip": "/feature-clips/move-between-windows.mp4",
    "poster": "/feature-clips/move-between-windows.webp",
    "clipAlt": "Coastal Walks arrives from another window below Madeira and opens to the trail map."
  }
];
