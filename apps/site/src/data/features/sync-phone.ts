import { ALL_PLATFORMS, DESKTOP_PLATFORMS, MOBILE_PLATFORMS, docsUrl, type FeatureItem } from "./schema.ts";

const syncDocs = docsUrl("sync");
const phoneDocs = docsUrl("phone");
const desktopSync = "Settings › General › Sync";
const openSettings = [{ label: "Open Settings", mac: ["⌘", ","], pc: ["Ctrl", ","] }];
const phoneSync = "Settings › Sync With Computer › Connect to Your Computer";
const browseSettings = "iPhone · Browse for Me › More › Browse for Me Settings / Android · Settings › Experimental › Browse for Me";

export const syncPhoneFeatures: readonly FeatureItem[] = [
  {
    slug: "encrypted-sync",
    title: "Encrypted folder sync",
    category: "sync-phone",
    summary: "Keep your devices in sync through a folder you choose, without an Ardia account.",
    description: "Ardia encrypts your data on each device before writing it to the folder. Your storage service carries the encrypted files between devices, and only devices with your key can read them. Ardia runs no sync server.",
    howTo: [
      "On your first computer, open Settings › General › Sync.",
      "Use iCloud Drive › Ardia Sync on a Mac, or choose a folder that a service such as OneDrive or Syncthing keeps up to date.",
      "Click Turn On and save your Recovery Kit somewhere private, away from this computer.",
      "On your next computer, choose the same folder and click Enter Recovery Phrase… to join."
    ],
    settingsPath: desktopSync,
    shortcuts: openSettings,
    platforms: ALL_PLATFORMS,
    since: "0.2.4",
    docsHref: syncDocs,
    clip: "/feature-clips/encrypted-sync.mp4",
    poster: "/feature-clips/encrypted-sync.webp",
    clipAlt: "Searching General settings for Sync reveals the end-to-end encryption message and the Turn On button."
  },
  {
    slug: "recovery-kit",
    title: "Recovery Kit",
    category: "sync-phone",
    summary: "Save the 24 words that unlock your encrypted sync folder.",
    description: "Your Recovery Kit contains the key you need to connect another computer or recover your data. Anyone with the phrase and the folder can read your data. If you lose the phrase and every connected device, Ardia can’t recover it for you.",
    howTo: [
      "On a computer that’s already syncing, open Settings › General › Sync.",
      "Choose Save Recovery Kit… from the Advanced… menu.",
      "Click Save… and keep the kit somewhere private, separate from your sync folder.",
      "To recover your data, select the same folder on another computer, click Enter Recovery Phrase… and type the 24 words."
    ],
    settingsPath: desktopSync + " › Advanced… › Save Recovery Kit…",
    shortcuts: openSettings,
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.4",
    docsHref: syncDocs,
    clip: "/feature-clips/recovery-kit.mp4",
    poster: "/feature-clips/recovery-kit.webp",
    clipAlt: "Turning on Sync opens Save Your Recovery Kit with a masked preview and a reminder to store it separately."
  },
  {
    slug: "sync-selection",
    title: "Choose what syncs",
    category: "sync-phone",
    summary: "Sync work bookmarks across computers while keeping your personal profile local.",
    description: "Choose which profiles take part and which kinds of data they share. Bookmarks, the last 90 days of history, open tabs, pins and groups, passwords, extensions and settings each have a separate checkbox.",
    howTo: [
      "Turn on Sync under Settings › General on your computer.",
      "Under What syncs, check Bookmarks and clear any categories you want to keep local.",
      "Open Settings › Profiles, select your work profile and turn on Sync this profile.",
      "Select your personal profile and leave Sync this profile off."
    ],
    settingsPath: desktopSync + " › What syncs",
    shortcuts: openSettings,
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.4",
    docsHref: syncDocs,
    clip: "/feature-clips/sync-selection.mp4",
    poster: "/feature-clips/sync-selection.webp",
    clipAlt: "The What syncs checklist keeps Bookmarks selected while History and Extensions are turned off."
  },
  {
    slug: "synced-tabs",
    title: "Tabs from other devices",
    category: "sync-phone",
    summary: "Open a page from your phone on your computer without sending yourself a link.",
    description: "The tab menu groups open pages by device, so you can pick up one page at a time. To keep a whole profile’s tabs and groups together across computers, turn on Sync All Open Tabs in that profile’s settings.",
    howTo: [
      "Connect both devices to the same sync folder and leave a page open on one of them.",
      "On your computer, check Open Tabs under Settings › General › Sync › What syncs.",
      "Click the chevron beside New Tab and open the other device’s tabs. If several devices appear, choose one under Your Devices.",
      "Select the page you want to open."
    ],
    settingsPath: desktopSync + " › What syncs › Open Tabs",
    shortcuts: openSettings,
    platforms: ALL_PLATFORMS,
    since: "0.2.4",
    docsHref: syncDocs,
    clip: "/feature-clips/synced-tabs.mp4",
    poster: "/feature-clips/synced-tabs.webp",
    clipAlt: "In the Travel profile, Sync All Open Tabs turns on so unpinned pages can follow the profile across computers."
  },
  {
    slug: "iphone-sync",
    title: "Pair an iPhone",
    category: "sync-phone",
    summary: "Scan a code to bring your Mac’s tabs, pins and bookmarks to your iPhone.",
    description: "Your iPhone joins the same end-to-end encrypted folder as your Mac. The code carries your recovery phrase, which your iPhone stores in Keychain. You can also type the 24 words if you can’t scan.",
    howTo: [
      "On your Mac, turn on Sync in Settings › General using iCloud Drive › Ardia Sync.",
      "On your iPhone, go to Settings › Sync With Computer and tap Connect to Your Computer.",
      "On your Mac, click Connect Another Device… and Show Code. Tap Scan Code on your iPhone and point the camera at the code.",
      "Tap Choose Folder… and select Ardia Sync in iCloud Drive."
    ],
    settingsPath: phoneSync,
    platforms: ["iphone"],
    since: "0.2.47",
    docsHref: phoneDocs
  },
  {
    slug: "android-sync",
    title: "Pair an Android phone",
    category: "sync-phone",
    summary: "Connect Android to the encrypted folder your computer already uses.",
    description: "For folder sync, another app such as Syncthing copies the files in both directions. Android can’t use iCloud Drive, so choose a folder both devices can reach. Changes appear once the files arrive.",
    howTo: [
      "Turn on Sync on your computer, set up two-way copying and wait for the Ardia Sync files to reach your phone.",
      "On your computer, open Settings › General › Sync › Connect Another Device… and click Show Words.",
      "On Android, open Settings › Sync With Computer › Connect to Your Computer. Tap Enter Recovery Phrase, type the 24 words and tap Use Phrase.",
      "Tap Choose Folder…, select the copied Ardia Sync folder and tap Use this folder to allow access."
    ],
    settingsPath: phoneSync,
    platforms: ["android"],
    since: "0.2.47",
    docsHref: phoneDocs
  },
  {
    slug: "send-tab",
    title: "Send a tab to a computer",
    category: "sync-phone",
    summary: "Send the page you’re reading straight to a paired computer.",
    description: "On iPhone, you can choose a particular Space on your Mac, even if Ardia is closed there. The page waits for Ardia to reopen. Android lists available computers in the page menu.",
    howTo: [
      "Pair your phone under Settings › Sync With Computer and open the page you want to send.",
      "On iPhone, tap Share, choose Ardia and pick a Mac and Space.",
      "On Android, open the page menu and tap Send to followed by your computer’s name. If you have several computers, pick one under Send to Device.",
      "Open Ardia on the receiving computer after the sync folder updates."
    ],
    settingsPath: "iPhone · Share › Ardia / Android · Page menu › Send to Device",
    platforms: MOBILE_PLATFORMS,
    since: "0.2.47",
    docsHref: phoneDocs
  },
  {
    slug: "reading-list",
    title: "Reading List",
    category: "sync-phone",
    summary: "Save an article for later and close its tab.",
    description: "Reading List keeps saved links together in your Library. Search the list to find an article even if you’ve closed the original page.",
    howTo: [
      "Open an article in a regular tab and tap the page menu.",
      "Choose Add to Reading List.",
      "Open Reading List in the Library and search for a word from the title.",
      "Tap the result to open the article."
    ],
    settingsPath: "Page menu › Add to Reading List",
    platforms: MOBILE_PLATFORMS,
    since: "1.0.1 (iPhone build 31)",
    docsHref: phoneDocs
  },
  {
    slug: "start-page",
    title: "Customize the Start Page",
    category: "sync-phone",
    summary: "Put saved articles and bookmarks on your Start Page.",
    description: "Choose which collections appear when you start browsing. You can also change the backdrop and choose what opens when you tap Home.",
    howTo: [
      "Open the Start Page and tap Customize.",
      "Under Sections, turn on Reading List or Bookmarks.",
      "Turn off Recent History if you’d prefer to keep recent visits out of view.",
      "Dismiss the sheet to see your new Start Page."
    ],
    settingsPath: "Start Page › Customize › Sections",
    platforms: ["android"],
    since: "1.1.0",
    docsHref: phoneDocs
  },
  {
    slug: "tab-deck",
    title: "Tab deck",
    category: "sync-phone",
    summary: "Flip through open pages as cards or see them together in a grid.",
    description: "Stack puts recently used tabs within reach, while Grid lets you scan several previews at once. On iPhone, hold a card for a larger preview or drag it to change the order.",
    howTo: [
      "Open Settings › Tabs and choose Stack or Grid under Tab View.",
      "Return to a page and tap the tab count in the bottom bar.",
      "Swipe through the cards or scroll the grid, then tap a preview to open that tab."
    ],
    settingsPath: "Settings › Tabs › Tab View",
    platforms: MOBILE_PLATFORMS,
    since: "0.2.47",
    docsHref: phoneDocs
  },
  {
    slug: "hold-tabs",
    title: "Hold the Tabs button",
    category: "sync-phone",
    summary: "Jump to a recent tab without opening the whole deck.",
    description: "Hold the tab count to see recent pages and shortcuts for opening or closing a tab. On iPhone you can also start an Incognito tab directly from this menu.",
    howTo: [
      "Open a few pages and leave one on screen.",
      "Press and hold the Tabs button in the bottom bar.",
      "Tap a recent page title to switch to it, or choose New Tab to start fresh."
    ],
    settingsPath: "Bottom bar › Press and hold Tabs",
    platforms: MOBILE_PLATFORMS,
    since: "1.0.1 (iPhone build 34)",
    hiddenGem: true,
    docsHref: phoneDocs
  },
  {
    slug: "home-screen",
    title: "Add to Home Screen",
    category: "sync-phone",
    summary: "Open a favorite website from an icon beside your apps.",
    description: "A Home Screen shortcut opens the site even after you close its tab. On iPhone the action lives in the share sheet, and Android offers it when your launcher supports pinned shortcuts.",
    howTo: [
      "Open the site in a regular tab and let it finish loading.",
      "Tap Share on iPhone or open the page menu on Android.",
      "Choose Add to Home Screen and confirm the shortcut when prompted.",
      "Tap the new icon on your Home Screen to open the site."
    ],
    settingsPath: "iPhone · Share › Add to Home Screen / Android · Page menu › Add to Home Screen",
    platforms: MOBILE_PLATFORMS,
    since: "1.0.1 (iPhone build 31)",
    docsHref: phoneDocs
  },
  {
    slug: "clear-on-exit",
    title: "Clear Data on Exit",
    category: "sync-phone",
    summary: "Clear tabs, history and website data automatically when you leave Ardia.",
    description: "One switch closes your tabs and clears history, cookies and cached site data together. Clearing cookies can sign you out of sites, so save any pages you want to revisit first.",
    howTo: [
      "Save important links to Bookmarks or Reading List.",
      "Open Settings › Privacy on iPhone or Settings › General on Android.",
      "Turn on Clear Data on Exit.",
      "Leave Ardia to put it in the background and start clearing your data."
    ],
    settingsPath: "iPhone · Settings › Privacy › Clear Data on Exit / Android · Settings › General › Privacy › Clear Data on Exit",
    platforms: MOBILE_PLATFORMS,
    since: "0.2.51",
    docsHref: phoneDocs
  },
  {
    slug: "browse-for-me",
    title: "Browse for Me",
    category: "sync-phone",
    summary: "Ask a question and follow the citations back to the pages behind the answer.",
    description: "Ardia searches DuckDuckGo and reads up to five results without your cookies or logins. Apple Intelligence on iPhone or Gemini Nano on supported Android phones can write the answer locally. Connecting ChatGPT Plus or Pro sends your search and the pages’ text to OpenAI and counts toward your plan’s limits.",
    howTo: [
      "Tap the address bar and type a question with at least three characters.",
      "Tap Browse for Me below the search field.",
      "If prompted, choose Continue with ChatGPT only if you want to use your plan.",
      "Tap a citation to check the original page."
    ],
    settingsPath: browseSettings,
    platforms: MOBILE_PLATFORMS,
    since: "0.2.47",
    docsHref: phoneDocs
  },
  {
    slug: "talk-to-me",
    title: "Talk to Me",
    category: "sync-phone",
    summary: "Listen to a Browse for Me answer by raising your phone to your ear.",
    description: "After a one-time voice download, Talk to Me reads English answers aloud on your phone. Playback starts when you ask, and the voice doesn’t send the answer off your device. Android requires a build with the voice engine included.",
    howTo: [
      "On iPhone, open a Browse for Me answer and choose More › Browse for Me Settings. On Android, open Settings › Experimental › Browse for Me.",
      "Turn on Talk to Me and let the voice finish downloading.",
      "Ask a question with Browse for Me and wait for the answer.",
      "Tap the playback control below the answer or hold your phone to your ear."
    ],
    settingsPath: "iPhone · More › Browse for Me Settings › Talk to Me / Android · Settings › Experimental › Browse for Me › Talk to Me",
    platforms: MOBILE_PLATFORMS,
    since: "0.2.47",
    hiddenGem: true,
    docsHref: phoneDocs
  },
  {
    slug: "pinch-summary",
    title: "Pinch to Summarize",
    category: "sync-phone",
    summary: "Pinch a page to see its main points in a card over the article.",
    description: "Apple Intelligence summarizes on iPhone, with key lines from the page as a fallback. Android uses Gemini Nano where available, or you can choose ChatGPT to send regular pages’ text to OpenAI. In Incognito on Android, Ardia sends text to OpenAI only if you tap Summarize with ChatGPT on the card.",
    howTo: [
      "Open Settings › Experimental and find Pinch to Summarize.",
      "On iPhone, turn on the switch. On Android, open the setting, turn it on and choose On This Phone or ChatGPT.",
      "Open an article and zoom all the way out.",
      "Pinch inward again, or choose Summarize Page from the page menu."
    ],
    settingsPath: "Settings › Experimental › Pinch to Summarize",
    platforms: MOBILE_PLATFORMS,
    since: "0.2.47",
    docsHref: phoneDocs
  },
  {
    slug: "android-appearance",
    title: "Android appearance",
    category: "sync-phone",
    summary: "Choose Classic or Material 3 for Android’s tabs, menus and controls.",
    description: "Settings previews both interface styles in your current colors. Material 3 can use colors from your wallpaper, while Classic lets you edit a custom theme. If you use the glass style, the Clarity slider adjusts it from Frosted to Clear.",
    howTo: [
      "Open Settings › Appearance and scroll to Interface style.",
      "Tap the Classic or Material 3 preview.",
      "Under Color, choose a custom theme in Classic or try Dynamic Colors in Material 3.",
      "Open the page menu to see the new style."
    ],
    settingsPath: "Settings › Appearance › Interface style",
    platforms: ["android"],
    since: "1.1.0",
    docsHref: phoneDocs
  },
  {
    slug: "android-capture",
    title: "Capture more on Android",
    category: "sync-phone",
    summary: "Save a long stretch of a page in one screenshot.",
    description: "On Android 12 and later, scrolling screenshots can include content below the visible screen. You choose where the image ends before saving it.",
    howTo: [
      "Open a long page and scroll to the part you want to capture.",
      "Take a screenshot and tap Capture more in Android’s screenshot controls.",
      "Drag the crop handles to include the rest of the section.",
      "Tap Save."
    ],
    settingsPath: "Android screenshot controls › Capture more",
    platforms: ["android"],
    since: "1.0.3",
    docsHref: phoneDocs
  },
  {
    slug: "android-site-settings",
    title: "Desktop sites on Android",
    category: "sync-phone",
    summary: "Request a site’s desktop layout from the page menu.",
    description: "Desktop Site asks the site for the version it serves to a computer. If the text comes out too small, adjust Zoom in the same panel.",
    howTo: [
      "Open the website on your Android phone.",
      "Tap the page menu and choose Site Settings.",
      "Turn on Desktop Site and let the page reload.",
      "Use the plus or minus beside Zoom to adjust the text size."
    ],
    settingsPath: "Page menu › Site Settings › Desktop Site",
    platforms: ["android"],
    since: "1.0.3",
    docsHref: phoneDocs
  }
];
