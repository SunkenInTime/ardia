import type { FeatureItem } from "./schema.ts";

export const automationCliFeatures: readonly FeatureItem[] = [
  {
    "slug": "link-routing",
    "title": "Air Traffic Control",
    "category": "automation-cli",
    "summary": "Send links from other apps straight to the right Space.",
    "description": "Open work links in the profile where you’re signed in, even when you’re browsing in another Space. The first matching rule wins, and you can pick a default for everything else.",
    "howTo": [
      "Make Ardia your default browser and open Settings › Automations › Link routing. On a phone, open Air Traffic Control in Settings.",
      "On desktop, choose Add Rule… and pick a site or URL pattern to match.",
      "Choose a profile under Open in, then choose a tab, window or Little Ardia under As. Click Add.",
      "Drag more specific rules above broader ones and set Links no rule catches."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux",
      "iphone",
      "android"
    ],
    "docsHref": "https://ardia.dev/docs/automation#links-from-other-apps",
    "settingsPath": "Settings › Automations › Link routing",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      }
    ],
    "since": "0.2.47",
    "clip": "/feature-clips/link-routing.mp4",
    "poster": "/feature-clips/link-routing.webp",
    "clipAlt": "A broad link rule moves below a site rule so the field atlas opens in Research."
  },
  {
    "slug": "test-link",
    "title": "Test a link",
    "category": "automation-cli",
    "summary": "Preview where a link will open before you follow it.",
    "description": "Test a link checks the same rules Ardia uses for incoming links. Change the source app to see how the same address routes from two different places without opening a tab.",
    "howTo": [
      "Open Link routing and scroll to Test a link.",
      "Choose the app that would send the link, or leave the source unknown.",
      "Type the address and read the destination below the field.",
      "If the wrong rule wins, drag the preferred rule higher and check the result again."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/automation#links-from-other-apps",
    "hiddenGem": true,
    "settingsPath": "Settings › Automations › Link routing › Test a link",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      }
    ],
    "since": "0.2.47",
    "clip": "/feature-clips/test-link.mp4",
    "poster": "/feature-clips/test-link.webp",
    "clipAlt": "Typing https://core.example into Test a link previews a tab in Engineering without opening the site."
  },
  {
    "slug": "calendar",
    "title": "Meeting countdown",
    "category": "automation-cli",
    "summary": "See how long you have until your next meeting on a pinned calendar.",
    "description": "Ardia can show a countdown badge from five minutes to an hour before a meeting. Hover over the pinned calendar for a preview of the day.",
    "howTo": [
      "Choose Connect Calendar… in Settings › Automations › Calendar.",
      "Allow calendar access on your Mac and choose which calendars to include.",
      "Set Countdown to next meeting and turn on Show calendar preview.",
      "Pin your calendar tab and hover over it to see upcoming events."
    ],
    "platforms": [
      "mac"
    ],
    "docsHref": "https://ardia.dev/docs/settings#automations",
    "settingsPath": "Settings › Automations › Calendar › Countdown to next meeting",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ]
      }
    ],
    "since": "0.1.0",
    "clip": "/feature-clips/calendar.mp4",
    "poster": "/feature-clips/calendar.webp",
    "clipAlt": "Searching Settings for countdown reveals the lead times for the next meeting badge."
  },
  {
    "slug": "meeting-groups",
    "title": "Group meeting tabs",
    "category": "automation-cli",
    "summary": "Keep the pages you open during a call in one tab group.",
    "description": "Ardia groups meeting tabs when you join a supported call. Grouping works even if you haven’t given Ardia access to your calendar.",
    "howTo": [
      "Open Settings › Automations and find Calendar.",
      "Turn on Group tabs for meetings.",
      "Join a call in Ardia and open a link from the meeting.",
      "Expand the meeting group in the sidebar to return to those pages."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/settings#automations",
    "settingsPath": "Settings › Automations › Calendar › Group tabs for meetings",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      }
    ],
    "since": "0.1.0",
    "clip": "/feature-clips/meeting-groups.mp4",
    "poster": "/feature-clips/meeting-groups.webp",
    "clipAlt": "Group tabs for meetings turns on in Automations while Calendar remains disconnected."
  },
  {
    "slug": "live-folders",
    "title": "Live Folders",
    "category": "automation-cli",
    "summary": "Follow pull requests and recently edited documents from the sidebar.",
    "description": "A Live Folder updates as work changes on GitHub, Bitbucket, Notion, Confluence or Google Drive. Open an item from the folder to read it in a tab.",
    "howTo": [
      "Open Settings › Automations › Live folders.",
      "Connect the service that holds your pull requests or documents.",
      "Right-click the sidebar and choose New Live Folder.",
      "Choose the collection you want, then expand the folder to open an item."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/settings#automations",
    "settingsPath": "Settings › Automations › Live folders",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      }
    ],
    "since": "0.1.0",
    "clip": "/feature-clips/live-folders.mp4",
    "poster": "/feature-clips/live-folders.webp",
    "clipAlt": "An Editorial desk Live Folder expands in the sidebar and opens the Print Archive document."
  },
  {
    "slug": "pull-request-filters",
    "title": "Filter live pull requests",
    "category": "automation-cli",
    "summary": "Keep drafts or unrelated repositories out of your review queue.",
    "description": "A custom filter narrows the pull requests already in a Live Folder. Combine GitHub search terms for repository, organization, author or draft status, and prefix a term with a minus sign to exclude matches.",
    "howTo": [
      "Right-click a Pull Requests folder in the sidebar.",
      "Open the Filters submenu and choose Custom Filter.",
      "Enter draft:false to leave out drafts. Add repo:owner/project with your repository’s name to narrow the list.",
      "Click Filter and check the remaining pull requests."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/settings#automations",
    "since": "0.2.52",
    "settingsPath": "Sidebar › Pull Requests › Filters › Custom Filter…",
    "clip": "/feature-clips/pull-request-filters.mp4",
    "poster": "/feature-clips/pull-request-filters.webp",
    "clipAlt": "The Pull Requests folder narrows to ready reviews, then to changes in the core repository."
  },
  {
    "slug": "install-page",
    "title": "Install a site as an app",
    "category": "automation-cli",
    "summary": "Open a favorite site in its own app window.",
    "description": "An installed site gets a separate window for work you want to keep outside your regular tabs. When you visit the site again, the Open in App arrow takes you back to that window.",
    "howTo": [
      "Open the site you want to install.",
      "Choose File › Install Page as App… or find Install Page as App in the Command Bar.",
      "Review the site and confirm the installation.",
      "Next time you open the site in a tab, click Open in App in the address bar."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "since": "0.2.51",
    "docsHref": "https://ardia.dev/docs/command-bar#what-you-can-type",
    "settingsPath": "File › Install Page as App…",
    "shortcuts": [
      {
        "label": "Open the Command Bar",
        "mac": [
          "⌘",
          "L"
        ],
        "pc": [
          "Ctrl",
          "L"
        ]
      }
    ],
    "clip": "/feature-clips/install-page.mp4",
    "poster": "/feature-clips/install-page.webp",
    "clipAlt": "The Command Bar finds Install Page as App over the Liner Notes website."
  },
  {
    "slug": "developer-tools",
    "title": "Developer Tools",
    "category": "automation-cli",
    "summary": "Inspect a page and see your changes beside it.",
    "description": "Dock Developer Tools next to the page to adjust styles or investigate errors. Device mode lets you check how the same layout fits a smaller screen.",
    "howTo": [
      "Open a page and use the Developer Tools shortcut.",
      "Choose the element picker and click an element on the page.",
      "Edit a rule in Styles and watch the page update.",
      "Press F12 to close Developer Tools."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/shortcuts#developer-tools",
    "shortcuts": [
      {
        "label": "Developer Tools",
        "mac": [
          "⌥",
          "⌘",
          "I"
        ],
        "pc": [
          "Ctrl",
          "Shift",
          "I"
        ]
      },
      {
        "label": "Toggle Developer Tools",
        "mac": [
          "F12"
        ],
        "pc": [
          "F12"
        ]
      },
      {
        "label": "Console",
        "mac": [
          "⌥",
          "⌘",
          "J"
        ],
        "pc": [
          "Ctrl",
          "Shift",
          "J"
        ]
      },
      {
        "label": "Inspect",
        "mac": [
          "⌥",
          "⌘",
          "C"
        ],
        "pc": [
          "Ctrl",
          "Alt",
          "C"
        ]
      }
    ],
    "settingsPath": "Command Bar › Developer Tools",
    "since": "0.2.1",
    "clip": "/feature-clips/developer-tools.mp4",
    "poster": "/feature-clips/developer-tools.webp",
    "clipAlt": "Option–Command–I opens docked Developer Tools beside Form Studio, then F12 restores the full page."
  },
  {
    "slug": "chrome-extensions",
    "title": "Chrome extensions",
    "category": "automation-cli",
    "summary": "Add Chrome Web Store extensions to the profile that needs them.",
    "description": "Each profile keeps its own extensions. You can pin an extension to the toolbar and limit its access to specific sites or to the moment you click it.",
    "howTo": [
      "Open Settings › Profiles and select a profile.",
      "Under Extensions, choose Open Web Store.",
      "Find the extension, review its permissions and confirm the installation.",
      "Return to Installed extensions and select it to set Site access and Pin to toolbar."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/plugins#chrome-extensions",
    "settingsPath": "Settings › Profiles › Extensions",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      }
    ],
    "since": "0.1.0",
    "clip": "/feature-clips/chrome-extensions.mp4",
    "poster": "/feature-clips/chrome-extensions.webp",
    "clipAlt": "A search for Get extensions brings the profile’s extension list and Open Web Store button into view."
  },
  {
    "slug": "plugins",
    "title": "Ardia plugins",
    "category": "automation-cli",
    "summary": "Add commands, toolbar buttons and sidebar views to Ardia.",
    "description": "A plugin lists what it can read and change before you enable it. An official update that asks for more access waits for you to review the new permissions.",
    "howTo": [
      "Open Settings › Plugins and look under Official.",
      "Choose Install… beside a plugin and review the permissions it requests.",
      "Confirm the installation if you trust the plugin.",
      "Open its page to check its status or switch it off."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/plugins",
    "settingsPath": "Settings › Plugins",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      },
      {
        "label": "Plugin Inspector",
        "mac": [
          "⌥",
          "⇧",
          "⌘",
          "P"
        ],
        "pc": [
          "Ctrl",
          "Alt",
          "Shift",
          "P"
        ]
      }
    ],
    "since": "0.2.47",
    "clip": "/feature-clips/plugins.mp4",
    "poster": "/feature-clips/plugins.webp",
    "clipAlt": "Settings opens the Plugins pane with official plugins and a local Field Notes plugin."
  },
  {
    "slug": "keyboard-shortcuts",
    "title": "Custom shortcuts",
    "category": "automation-cli",
    "summary": "Give a browser command a shortcut you’ll remember.",
    "description": "Search by command name or by the keys you already use. Ardia flags conflicts, and on Mac you can also assign a middle or side mouse button.",
    "howTo": [
      "Open Settings › Shortcuts and find Keyboard shortcuts.",
      "Search for a command such as Reopen Closed Tab.",
      "Click the shortcut beside the command and press the new combination.",
      "Resolve any conflict, then try the shortcut in a browser window."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/shortcuts#change-a-shortcut",
    "settingsPath": "Settings › Shortcuts › Keyboard › Keyboard shortcuts",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      }
    ],
    "since": "0.1.0",
    "clip": "/feature-clips/keyboard-shortcuts.mp4",
    "poster": "/feature-clips/keyboard-shortcuts.webp",
    "clipAlt": "A search for Command–Shift–T reveals Reopen Closed Tab and its shortcut editor."
  },
  {
    "slug": "mouse-gestures",
    "title": "Mouse gestures",
    "category": "automation-cli",
    "summary": "Go back or forward with a right-button drag.",
    "description": "Draw a short path anywhere on a page and release the button to navigate. A right-click without movement still opens the usual menu.",
    "howTo": [
      "On Mac, open Settings › Shortcuts › Clicks and turn on Mouse gestures.",
      "Follow a link in the current tab.",
      "Hold the right mouse button, draw left and release to go back.",
      "Draw right with the same button to go forward."
    ],
    "platforms": [
      "mac"
    ],
    "docsHref": "https://ardia.dev/docs/settings#shortcuts",
    "hiddenGem": true,
    "settingsPath": "Settings › Shortcuts › Clicks › Mouse gestures",
    "shortcuts": [
      {
        "label": "Back",
        "mac": [
          "⌘",
          "["
        ]
      },
      {
        "label": "Forward",
        "mac": [
          "⌘",
          "]"
        ]
      }
    ],
    "since": "0.2.51",
    "clip": "/feature-clips/mouse-gestures.mp4",
    "poster": "/feature-clips/mouse-gestures.webp",
    "clipAlt": "A right-button drag left returns from Coastal Walks to Madeira. Drawing right brings the map back."
  },
  {
    "slug": "applescript",
    "title": "AppleScript",
    "category": "automation-cli",
    "summary": "Read tab titles or switch profiles from a Mac script.",
    "description": "Ardia’s AppleScript dictionary describes its windows, tabs and profiles. macOS asks for permission the first time a script controls Ardia.",
    "howTo": [
      "Open a regular Ardia window with a few tabs.",
      "In Script Editor, choose File › Open Dictionary… and select Ardia.",
      "Create a script containing tell application \"Ardia\" to get title of every tab of front window.",
      "Click Run and review the permission request. The result lists your tab titles."
    ],
    "platforms": [
      "mac"
    ],
    "docsHref": "https://ardia.dev/docs/automation#applescript",
    "settingsPath": "Script Editor › File › Open Dictionary… › Ardia",
    "since": "0.1.0"
  },
  {
    "slug": "raycast",
    "title": "Raycast",
    "category": "automation-cli",
    "summary": "Jump to an open tab from Raycast on your Mac.",
    "description": "Search Tabs lists tabs across Ardia windows in sidebar order. Search Profiles lets you switch the front window to another profile or open that profile in a new window.",
    "howTo": [
      "Install the Ardia extension for Raycast using the setup guide and leave Ardia running.",
      "Run Search Tabs in Raycast and allow it to control Ardia if prompted.",
      "Type part of the page title and press Return on the result.",
      "For a whole Space, run Search Profiles and press Command–Return to open it in a new window."
    ],
    "platforms": [
      "mac"
    ],
    "docsHref": "https://ardia.dev/docs/automation#raycast",
    "settingsPath": "Raycast › Ardia › Search Tabs",
    "since": "0.1.0"
  },
  {
    "slug": "launch-actions",
    "title": "Launch actions",
    "category": "automation-cli",
    "summary": "Run a sequence of commands each time Ardia starts.",
    "description": "Ardia runs up to 20 command IDs once per launch, after restoring your tabs. Simple actions such as opening a tab run immediately, while other commands wait for approval.",
    "howTo": [
      "Locate your config folder with ardia config path and open config.json.",
      "Inside settings, add \"launchActions\": [\"newTab\"].",
      "Save and run ardia config check. Review any pending commands in Settings › Advanced › Automation rules.",
      "Quit and reopen Ardia to see the new tab after your session returns."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/config#settings-with-no-row-in-settings",
    "settingsPath": "config.json › settings › launchActions",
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
    "since": "0.2.44",
    "clip": "/feature-clips/launch-actions.mp4",
    "poster": "/feature-clips/launch-actions.webp",
    "clipAlt": "A launch action to duplicate the restored tab waits for approval under Automation rules."
  },
  {
    "slug": "userscripts",
    "title": "Userscripts",
    "category": "automation-cli",
    "summary": "Run your own JavaScript or TypeScript on matching pages.",
    "description": "A userscript can change how a site looks or behaves whenever you visit. Test it in a separate background tab before installing it, and keep browser control on only while you need it.",
    "howTo": [
      "Run ardia scripts new tidy-news in a terminal.",
      "Edit tidy-news.user.ts and set @match to the site you want to customize.",
      "Turn on Command Line and run ardia scripts test tidy-news.user.ts. Check the output for errors.",
      "Run ardia scripts install tidy-news.user.ts and reload a matching page."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/config#userscripts",
    "settingsPath": "Settings › Plugins › Command Line",
    "shortcuts": [
      {
        "label": "Reload page",
        "mac": [
          "⌘",
          "R"
        ],
        "pc": [
          "Ctrl",
          "R"
        ]
      }
    ],
    "since": "0.2.39",
    "clip": "/feature-clips/userscripts.mp4",
    "poster": "/feature-clips/userscripts.webp",
    "clipAlt": "A userscript adds a button to the roadmap that hides completed work and brings it back."
  },
  {
    "slug": "hooks",
    "title": "Browser hooks",
    "category": "automation-cli",
    "summary": "Run a command when a browser event or schedule matches.",
    "description": "Hooks can respond to a new tab, follow a schedule or act on links before they open. Ardia handles link rules itself, while events and schedules need a running hook process.",
    "howTo": [
      "Create hooks.json in your Ardia config folder with a hooks list.",
      "Add a named rule with one trigger and one action, such as app.launched and the newTab command.",
      "Run ardia hooks list to check the file and review any pending Automation rules in Settings.",
      "For events or schedules, run ardia hooks run and leave that terminal open."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/config#hooks",
    "settingsPath": "Settings › Advanced › Automation rules",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      }
    ],
    "since": "0.2.44",
    "clip": "/feature-clips/hooks.mp4",
    "poster": "/feature-clips/hooks.webp",
    "clipAlt": "Automation rules shows a pending hook for routing proof links to Editorial."
  },
  {
    "slug": "command-line",
    "title": "Ardia CLI",
    "category": "automation-cli",
    "summary": "Drive your running browser from the terminal.",
    "description": "The ardia command can open tabs, organize groups and work with signed-in pages. Control gives programs broad access, so switch it off when you finish.",
    "howTo": [
      "On Mac or Linux, open Settings › Plugins › Official and install Command Line. Review its permissions first.",
      "Turn on its switch, or use Settings › Advanced › Let programs control Ardia where the plugin isn’t available.",
      "Open a terminal and run ardia --version, then ardia commands.",
      "Run ardia run newTab and watch Ardia open a tab."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/cli",
    "settingsPath": "Settings › Plugins › Command Line",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      }
    ],
    "since": "0.2.44",
    "clip": "/feature-clips/command-line.mp4",
    "poster": "/feature-clips/command-line.webp",
    "clipAlt": "Searching Settings for Command Line highlights the official plugin in the Plugins pane."
  },
  {
    "slug": "cli-tabs",
    "title": "Arrange tabs from the terminal",
    "category": "automation-cli",
    "summary": "Move open tabs into a named group from the terminal.",
    "description": "The sidebar tree gives every tab and group a stable ID. Use those IDs to arrange tabs in the background while the page you’re reading stays selected.",
    "howTo": [
      "Run ardia tabs --json and pick two tab IDs from the same Space.",
      "Run ardia groups create tab-1 tab-2 --name Work with those IDs.",
      "Add a page with ardia tabs open https://example.com --group Work.",
      "Run ardia tabs to check the group and its contents."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/cli/tabs#organize-tabs",
    "settingsPath": "Terminal › ardia tabs",
    "since": "0.2.45",
    "clip": "/feature-clips/cli-tabs.mp4",
    "poster": "/feature-clips/cli-tabs.webp",
    "clipAlt": "Terminal commands group the Field Journal and Specimen Index, move Moss Survey into the group and pin it as a row."
  },
  {
    "slug": "cli-layout",
    "title": "Apply a workspace layout",
    "category": "automation-cli",
    "summary": "Build a layout of tabs and nested groups in one command.",
    "description": "Ardia checks every operation before it starts and runs the list in order. If an operation fails, Ardia stops and tells you which earlier changes took effect.",
    "howTo": [
      "Create layout.json with a list of operations from the layout guide.",
      "Start with a group.create operation named Research and give it a list of URLs.",
      "Add another group.create named Papers with \"parent\": \"$0\" to nest it under Research.",
      "Run ardia apply layout.json and check the result with ardia tabs."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/cli/tabs#apply-a-whole-layout",
    "settingsPath": "Terminal › ardia apply",
    "since": "0.2.45",
    "clip": "/feature-clips/cli-layout.mp4",
    "poster": "/feature-clips/cli-layout.webp",
    "clipAlt": "A batch builds nested Release and Checks groups, then the API guide and architecture diagram open side by side."
  },
  {
    "slug": "cli-browse",
    "title": "Read a page in the background",
    "category": "automation-cli",
    "summary": "Read a page in the background without leaving your current tab.",
    "description": "An ardia browse session opens its own tab and can return text, links or table rows. Closing the session removes only the tabs it opened.",
    "howTo": [
      "Enable browser control and keep your current page selected.",
      "Run ardia browse open example.com --read to print the page text.",
      "Run ardia browse get text h1 to read just the heading.",
      "Run ardia browse close to close the session’s tabs."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/cli/browse#how-a-session-works",
    "settingsPath": "Terminal › ardia browse",
    "since": "0.2.44",
    "clip": "/feature-clips/cli-browse.mp4",
    "poster": "/feature-clips/cli-browse.webp",
    "clipAlt": "A temporary Tea House Guide tab appears in the sidebar and closes after a background read. Kyoto Journal stays selected."
  },
  {
    "slug": "cli-events",
    "title": "Live browser events",
    "category": "automation-cli",
    "summary": "Watch tab openings and page changes in real time.",
    "description": "Choose the events your terminal should print or use ardia on to run a program for each match. Private windows stay out of the stream, and URLs omit queries and fragments by default.",
    "howTo": [
      "Enable control and run ardia events tab.opened tab.navigated.",
      "Open a regular tab and follow a link.",
      "Compare the two event names and tab IDs in the terminal.",
      "Press Control–C to stop listening."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/cli/events#watch-events",
    "settingsPath": "Terminal › ardia events",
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
    "since": "0.2.44",
    "clip": "/feature-clips/cli-events.mp4",
    "poster": "/feature-clips/cli-events.webp",
    "clipAlt": "Switching to Pantry Index triggers a tab activation event. A listener pins the selected recipe reference to the sidebar."
  },
  {
    "slug": "control-indicator",
    "title": "Stop browser control",
    "category": "automation-cli",
    "summary": "See which program is driving Ardia and stop it at any time.",
    "description": "A pill at the bottom of the page identifies the program while it acts. Closing the pill hides it, while Stop ends the operation and switches off control.",
    "howTo": [
      "Start a command that acts on a page, such as ardia browse open example.com.",
      "Point at the icon in the pill to see the program name.",
      "Choose Stop to revoke control. Check the page before repeating an interrupted action."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/cli#the-control-pill",
    "settingsPath": "Settings › Plugins › Command Line › Show the control pill",
    "shortcuts": [
      {
        "label": "Open Settings",
        "mac": [
          "⌘",
          ","
        ],
        "pc": [
          "Ctrl",
          ","
        ]
      }
    ],
    "since": "0.2.41",
    "clip": "/feature-clips/control-indicator.mp4",
    "poster": "/feature-clips/control-indicator.webp",
    "clipAlt": "Searching Settings for “control pill” leads to the Command Line controls."
  },
  {
    "slug": "tab-usage",
    "title": "Tab resource usage",
    "category": "automation-cli",
    "summary": "Find the tabs using the most CPU and memory.",
    "description": "Ardia lists the busiest processes first. Tabs that share a process show the same numbers, and sleeping tabs have no reading.",
    "howTo": [
      "Run ardia tabs --usage and give the first CPU sample a couple of seconds.",
      "Find a busy row and note its process ID.",
      "Run ardia tabs --pid 61234 with that ID to see which tabs share the process.",
      "For a live view, open the Command Bar and choose Task Manager."
    ],
    "platforms": [
      "mac",
      "windows",
      "linux"
    ],
    "docsHref": "https://ardia.dev/docs/cli/tabs#which-tab-is-using-my-cpu",
    "settingsPath": "Terminal › ardia tabs --usage",
    "shortcuts": [
      {
        "label": "Open the Command Bar",
        "mac": [
          "⌘",
          "L"
        ],
        "pc": [
          "Ctrl",
          "L"
        ]
      }
    ],
    "since": "0.2.46",
    "clip": "/feature-clips/tab-usage.mp4",
    "poster": "/feature-clips/tab-usage.webp",
    "clipAlt": "The Command Bar finds Task Manager over the roadmap, showing where to check tab activity."
  }
];
