import { ALL_PLATFORMS, DESKTOP_PLATFORMS, docsUrl, type FeatureItem } from "./schema.ts";

const blocking = "Settings › General › Content blocking";
const filters = blocking + " › Filters and exceptions";
const controls = "Address bar › Site Controls";
const siteSettings = "Settings › Profiles › This profile › Site settings";
const allSites = siteSettings + " › All sites";
const privacy = "Settings › General › Privacy";
const performance = "Settings › Advanced › Performance";
const openSettings = { label: "Open Settings", mac: ["⌘", ","], pc: ["Ctrl", ","] };
const openMacSettings = { label: "Open Settings", mac: openSettings.mac };

export const privacySpeedFeatures: readonly FeatureItem[] = [
  {
    slug: "content-blocking",
    title: "Ad and tracker blocking",
    category: "privacy-speed",
    summary: "Block ads, trackers and cookie banners independently.",
    description: "Ardia blocks ads and trackers from the first launch. On desktop, the built-in uBlock Origin updates its filter lists automatically.",
    howTo: [
      "Open Settings › General and scroll to Content blocking. On your phone, open Privacy in Settings.",
      "Choose whether to block ads and trackers with the two separate switches.",
      "Turn on Block cookie banners if you also want to hide consent prompts.",
      "Reload an open page to see the change."
    ],
    settingsPath: blocking,
    shortcuts: [openSettings],
    platforms: ALL_PLATFORMS,
    since: "0.1.0",
    docsHref: docsUrl("site-controls#ad-and-tracker-blocking"),
    clip: "/feature-clips/content-blocking.mp4",
    poster: "/feature-clips/content-blocking.webp",
    clipAlt: "Searching for Block cookie banners brings the ad, tracker and banner switches into view together."
  },
  {
    slug: "site-exceptions",
    title: "Allow a site through",
    category: "privacy-speed",
    summary: "Pause blocking on a site that won’t load correctly.",
    description: "The exception covers that site and its subdomains in every profile. Other sites keep your usual blocking rules.",
    howTo: [
      "Open the affected page and click the sliders beside its address.",
      "Turn off Block Ads & Trackers and try the page again.",
      "To remove the exception later, open Filters and exceptions in Settings.",
      "Under Sites without blocking, click Block Again next to the site."
    ],
    settingsPath: filters + " › Sites without blocking",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.1.0",
    docsHref: docsUrl("site-controls#turn-blocking-off-for-one-site"),
    clip: "/feature-clips/site-exceptions.mp4",
    poster: "/feature-clips/site-exceptions.webp",
    clipAlt: "Site Controls shows Block Ads & Trackers on for Liner Notes, then off for that site while blocking stays on elsewhere."
  },
  {
    slug: "filter-lists",
    title: "Filter lists",
    category: "privacy-speed",
    summary: "Add filters for regional ads, annoyances or known scams.",
    description: "Choose which lists uBlock Origin uses in each category. On Mac and Linux, you can also subscribe to a list in Adblock Plus or uBlock Origin format.",
    howTo: [
      "Open Settings › General and find Content blocking.",
      "Click Filters and exceptions.",
      "Find a category such as Regional blockers and switch on the lists you need.",
      "On Mac or Linux, add a list of your own by entering its web address under Your lists."
    ],
    settingsPath: filters,
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.1.0",
    hiddenGem: true,
    docsHref: docsUrl("site-controls#choose-filter-lists"),
    clip: "/feature-clips/filter-lists.mp4",
    poster: "/feature-clips/filter-lists.webp",
    clipAlt: "Filters and exceptions opens from General settings and scrolls from custom lists to the built-in filters."
  },
  {
    slug: "element-zap",
    title: "Element Zap",
    category: "privacy-speed",
    summary: "Pick a banner or sidebar to hide on future visits.",
    description: "Ardia saves a rule for the part of the page you select. You can bring back one hidden item without undoing your other choices.",
    howTo: [
      "On desktop, choose View › Hide Element… while the page is open.",
      "Move over the page until the outline fits the item, then click it.",
      "On a phone, choose Hide Distracting Items from the page menu, tap the item and confirm with Hide.",
      "To undo a desktop rule, find the item under Hidden elements in Settings and click Show Again."
    ],
    settingsPath: filters + " › Hidden elements",
    shortcuts: [
      { label: "Hide element", mac: ["⇧", "⌘", "H"], pc: ["Ctrl", "Shift", "H"] },
      { label: "Hidden elements on this site", mac: ["⇧", "⌘", "U"], pc: ["Ctrl", "Shift", "U"] }
    ],
    platforms: ALL_PLATFORMS,
    since: "0.2.47",
    hiddenGem: true,
    docsHref: docsUrl("site-controls#hide-an-element-on-a-page"),
    clip: "/feature-clips/element-zap.mp4",
    poster: "/feature-clips/element-zap.webp",
    clipAlt: "Hide Element outlines the Form Studio introduction. Pressing Return hides the paragraph and moves the artwork up."
  },
  {
    slug: "site-controls",
    title: "Site Controls",
    category: "privacy-speed",
    summary: "Check a page’s connection and permissions beside its address.",
    description: "Site Controls shows permissions you’ve set or the page is using. A site can have different camera or microphone permissions in each profile.",
    howTo: [
      "Click the sliders in the address bar.",
      "Click the connection status to inspect the connection and any certificate details.",
      "Choose a permission in the panel to change its value.",
      "For the full list on a Chromium page, open More Site Controls › Site Settings…"
    ],
    settingsPath: controls,
    platforms: DESKTOP_PLATFORMS,
    since: "0.1.0",
    docsHref: docsUrl("site-controls#the-site-controls-panel"),
    clip: "/feature-clips/site-controls.mp4",
    poster: "/feature-clips/site-controls.webp",
    clipAlt: "The sliders beside the Fern Atlas address open Site Controls, including the site’s muted sound setting."
  },
  {
    slug: "clear-site",
    title: "Clear one site’s data",
    category: "privacy-speed",
    summary: "Sign out of one site and remove its offline data.",
    description: "Try this when a site keeps loading stale information or gets stuck signing you in. Ardia clears cookies and stored data for the site and its subdomains in the current profile.",
    howTo: [
      "Open the site in the profile you want to clear.",
      "Click the sliders beside its address and choose More Site Controls.",
      "Select Clear Cookies and Site Data…",
      "Check the site name in the prompt before clicking Clear."
    ],
    settingsPath: siteSettings + " › Sites › [site] › Clear Site Data",
    platforms: DESKTOP_PLATFORMS,
    since: "0.1.0",
    hiddenGem: true,
    docsHref: docsUrl("site-controls#clear-a-sites-cookies-and-data"),
    clip: "/feature-clips/clear-site.mp4",
    poster: "/feature-clips/clear-site.webp",
    clipAlt: "The Madeira entry opens in Site settings. Scrolling past permissions reveals Clear Site Data for that site alone."
  },
  {
    slug: "block-autoplay",
    title: "Block autoplay",
    category: "privacy-speed",
    summary: "Keep videos paused until you press Play.",
    description: "The autoplay switch applies to Chromium tabs across all profiles on your Mac. You can still let a favorite video site start playback automatically.",
    howTo: [
      "Open Settings › Profiles and choose a profile.",
      "Open Site settings and find All sites.",
      "Turn on Block autoplay on every site.",
      "For an exception, open the site and allow Autoplay in Site Controls."
    ],
    settingsPath: allSites + " › Block autoplay on every site",
    shortcuts: [openMacSettings],
    platforms: ["mac"],
    since: "0.2.47",
    docsHref: docsUrl("site-controls#permissions"),
    clip: "/feature-clips/block-autoplay.mp4",
    poster: "/feature-clips/block-autoplay.webp",
    clipAlt: "Site settings opens for Product and Block autoplay on every site turns on under All sites."
  },
  {
    slug: "notification-requests",
    title: "Quiet notification requests",
    category: "privacy-speed",
    summary: "Stop new sites from asking to send notifications.",
    description: "Ardia blocks new requests across all profiles on your Mac. Sites you’ve already allowed can still send alerts until you change their individual permissions.",
    howTo: [
      "Choose a profile in Settings › Profiles.",
      "Open Site settings and find All sites.",
      "Turn on Block requests to send notifications.",
      "To silence a site you allowed earlier, select it under Sites and change Notifications to Block."
    ],
    settingsPath: allSites + " › Block requests to send notifications",
    shortcuts: [openMacSettings],
    platforms: ["mac"],
    since: "0.2.47",
    docsHref: docsUrl("site-controls#permissions"),
    clip: "/feature-clips/notification-requests.mp4",
    poster: "/feature-clips/notification-requests.webp",
    clipAlt: "The notification request switch turns on below the autoplay control in Site settings."
  },
  {
    slug: "zoom",
    title: "Zoom by site",
    category: "privacy-speed",
    summary: "Give each site its own reading size.",
    description: "Ardia remembers the zoom level you choose for a site. A separate default controls the starting size for sites you haven’t adjusted.",
    howTo: [
      "Open Site Controls beside the address, or Site Settings on your phone.",
      "Use the plus and minus controls to adjust Zoom.",
      "On desktop, click the magnifier in the address bar and choose Reset to return the page to actual size.",
      "To change the starting size for other sites, open Settings › Appearance and choose Default page zoom."
    ],
    settingsPath: "Settings › Appearance › Size and text › Default page zoom",
    shortcuts: [
      { label: "Actual size", mac: ["⌘", "0"], pc: ["Ctrl", "0"] },
      { label: "Zoom in", mac: ["⌘", "+"], pc: ["Ctrl", "="] },
      { label: "Zoom out", mac: ["⌘", "-"], pc: ["Ctrl", "-"] }
    ],
    platforms: ALL_PLATFORMS,
    since: "0.1.0",
    docsHref: docsUrl("site-controls#zoom"),
    clip: "/feature-clips/zoom.mp4",
    poster: "/feature-clips/zoom.webp",
    clipAlt: "The Madeira guide grows two steps, then shrinks one step before Reset returns the page to 100% and hides the magnifier."
  },
  {
    slug: "secure-dns",
    title: "Secure DNS",
    category: "privacy-speed",
    summary: "Choose how Chromium looks up website addresses on this computer.",
    description: "Automatic can fall back to unencrypted DNS. A specific provider requires encrypted lookups for ordinary browsing, so pages may fail to load if that provider is unavailable. This setting covers all Chromium profiles and private windows and stays on this computer.",
    howTo: [
      "Open Settings › General and scroll to Privacy.",
      "Turn on Use secure DNS.",
      "Choose Automatic or select a provider from the list.",
      "For your own provider, choose Custom, enter its full DNS over HTTPS address and click Save."
    ],
    settingsPath: privacy + " › Use secure DNS",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.54-nightly.1",
    docsHref: docsUrl("settings#secure-dns"),
    clip: "/feature-clips/secure-dns.mp4",
    poster: "/feature-clips/secure-dns.webp",
    clipAlt: "A search for secure DNS reveals the Chromium DNS controls under Privacy in General settings."
  },
  {
    slug: "private-browsing",
    title: "Incognito",
    category: "privacy-speed",
    summary: "Browse without adding visits to your regular history.",
    description: "Incognito windows use a dark theme and keep their cookies separate from ordinary tabs. Closing the last private window for a profile discards its private cookies and site data.",
    howTo: [
      "Choose File › New Incognito Window on desktop, or open an Incognito tab on your phone.",
      "Check for the Incognito label before entering an address.",
      "When you’re done, close every private window for that profile or close your private tabs on mobile."
    ],
    settingsPath: "File › New Incognito Window",
    shortcuts: [{ label: "New incognito window", mac: ["⇧", "⌘", "N"], pc: ["Ctrl", "Shift", "N"] }],
    platforms: ALL_PLATFORMS,
    since: "0.1.0",
    docsHref: docsUrl("spaces-and-profiles#private-windows"),
    clip: "/feature-clips/private-browsing.mp4",
    poster: "/feature-clips/private-browsing.webp",
    clipAlt: "A new Incognito window opens the Madeira travel guide in its own private tab."
  },
  {
    slug: "clear-data",
    title: "Clear browsing data",
    category: "privacy-speed",
    summary: "Choose which records to remove and how far back to go.",
    description: "Clearing browsing history removes visits from History and the command bar. Clearing cookies, site data and cached files also signs you out of most sites in the profile.",
    howTo: [
      "Select a profile in Settings › Profiles and click Clear… under Data. On a phone, open Clear Browsing Data in Settings.",
      "Choose the time range on desktop.",
      "Select the kinds of data to remove and leave anything you want to keep unchecked.",
      "Review the profile and your selections, then click Clear Data."
    ],
    settingsPath: "Settings › Profiles › Data › Clear browsing data",
    shortcuts: [{ label: "Clear browsing data", mac: ["⇧", "⌘", "⌫"], pc: ["Ctrl", "Shift", "Del"] }],
    platforms: ALL_PLATFORMS,
    since: "0.1.0",
    docsHref: docsUrl("settings#profiles"),
    clip: "/feature-clips/clear-data.mp4",
    poster: "/feature-clips/clear-data.webp",
    clipAlt: "Clear Browsing Data opens over History to review the time range and data types. Escape closes it and leaves Market Notes in history."
  },
  {
    slug: "clean-link",
    title: "Copy a clean link",
    category: "privacy-speed",
    summary: "Strip tracking parameters from an address as you copy it.",
    description: "Ardia removes known tracking tags such as utm_source from the copied link. The Markdown option pairs the cleaned address with the page title.",
    howTo: [
      "Open the page you want to share.",
      "Click the sliders in the address bar and choose Copy Clean Link.",
      "For a titled link, use the Markdown shortcut instead, or choose Copy Link as Markdown in the phone’s page menu.",
      "Paste the result into your note or message."
    ],
    settingsPath: controls + " › Copy Clean Link",
    shortcuts: [
      { label: "Clean link", mac: ["⇧", "⌘", "C"], pc: ["Ctrl", "Shift", "C"] },
      { label: "Markdown", mac: ["⌥", "⇧", "⌘", "C"], pc: ["Ctrl", "Alt", "Shift", "C"] }
    ],
    platforms: ALL_PLATFORMS,
    since: "0.1.0",
    hiddenGem: true,
    docsHref: docsUrl("shortcuts#address-bar-and-pages"),
    clip: "/feature-clips/clean-link.mp4",
    poster: "/feature-clips/clean-link.webp",
    clipAlt: "A toast confirms that Copy Clean Link removed the tracker. Pasting into the Command Bar shows the Kyoto Journal address without utm_source."
  },
  {
    slug: "passwords",
    title: "Passwords and autofill",
    category: "privacy-speed",
    summary: "Choose which sign-ins and form details Ardia fills for you.",
    description: "On Mac, each profile has controls for saved passwords, addresses and payment cards. You can review or import sign-ins there and choose a saved login on your phone.",
    howTo: [
      "On Mac, open Settings › Profiles and select the profile you use for the site.",
      "Under Passwords and autofill, choose Ardia as the password manager and turn on Save and fill passwords.",
      "Open Saved passwords to review the list or import logins.",
      "When you return to the site, select the matching account in the sign-in field."
    ],
    settingsPath: "Settings › Profiles › Passwords and autofill › Saved passwords",
    shortcuts: [openMacSettings],
    platforms: ["mac", "iphone", "android"],
    since: "0.1.0",
    docsHref: docsUrl("settings#profiles"),
    clip: "/feature-clips/passwords.mp4",
    poster: "/feature-clips/passwords.webp",
    clipAlt: "A search for saved passwords opens the profile’s password list with the CSV import and export controls."
  },
  {
    slug: "passkeys",
    title: "iCloud Keychain passkeys",
    category: "privacy-speed",
    summary: "Sign in on your Mac with a passkey saved in Apple Passwords.",
    description: "Ardia can use the same iCloud Keychain passkeys you use on your iPhone. The first time a site requests one, macOS may ask you to allow Ardia to use passkeys.",
    howTo: [
      "Open Settings › Advanced › Web engine and choose How engines differ.",
      "Read the Passkeys row to check whether Ardia has access on this Mac.",
      "On a supported site, choose the option to sign in with a passkey.",
      "Select the account in Passwords and confirm your identity when macOS asks."
    ],
    settingsPath: "Settings › Advanced › Web engine › WebKit pages › How engines differ › Passkeys",
    shortcuts: [openMacSettings],
    platforms: ["mac"],
    since: "0.2.48",
    docsHref: docsUrl("settings#advanced"),
    clip: "/feature-clips/passkeys.mp4",
    poster: "/feature-clips/passkeys.webp",
    clipAlt: "How engines differ opens in Advanced settings, showing the Mac’s passkey access status."
  },
  {
    slug: "memory-saver",
    title: "Memory Saver",
    category: "privacy-speed",
    summary: "Free memory from idle tabs while keeping important sites awake.",
    description: "When memory runs low, Ardia considers the size of idle tabs and puts heavier ones to sleep first. Sleeping pages keep their place, but they won’t send notifications until you open them again.",
    howTo: [
      "Open Settings › Advanced and find Performance.",
      "Set Memory Saver to Moderate, Balanced or Maximum.",
      "Choose an idle time under Sleep tabs unused for.",
      "Add sites you rely on for alerts to Keep these sites awake."
    ],
    settingsPath: performance + " › Memory Saver",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.43",
    docsHref: docsUrl("settings#advanced"),
    clip: "/feature-clips/memory-saver.mp4",
    poster: "/feature-clips/memory-saver.webp",
    clipAlt: "Settings finds Memory Saver and switches from Off to Balanced, making the sleep interval available."
  },
  {
    slug: "sleep-tab",
    title: "Sleep tabs on demand",
    category: "privacy-speed",
    summary: "Free memory from a tab or group without closing it.",
    description: "A sleeping tab keeps its spot in the sidebar and reloads when you select it. If a page is playing audio or holding text you’ve entered, Ardia can keep it awake and tell you why.",
    howTo: [
      "Switch to a different tab so the page you want to put to sleep is in the background.",
      "Right-click its row and choose Sleep Tab, or right-click a group and choose Sleep Tabs.",
      "To make sleeping rows easier to spot, choose Fade icon and title in the Tabs settings.",
      "Click a sleeping tab to wake it."
    ],
    settingsPath: "Settings › Tabs › Tabs and Top Apps › Sleeping and unloaded tabs",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.47",
    hiddenGem: true,
    docsHref: docsUrl("sidebar-and-tabs#keep-the-tab-list-tidy"),
    clip: "/feature-clips/sleep-tab.mp4",
    poster: "/feature-clips/sleep-tab.webp",
    clipAlt: "The Systems tab fades as it goes to sleep. Selecting it brings the page back and restores its title."
  },
  {
    slug: "busy-tabs",
    title: "Busy tab warnings",
    category: "privacy-speed",
    summary: "Get a warning when a background tab keeps the processor busy.",
    description: "Ardia warns you after a hidden tab stays busy for two minutes. You can put that page to sleep or let it finish what it’s doing.",
    howTo: [
      "Go to Settings › Advanced › Performance.",
      "Turn on Warn about busy background tabs.",
      "When a warning appears, choose Sleep or Keep Running.",
      "To exempt a site from future warnings, add it to Keep these sites awake."
    ],
    settingsPath: performance + " › Warn about busy background tabs",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.49",
    docsHref: docsUrl("settings#advanced"),
    clip: "/feature-clips/busy-tabs.mp4",
    poster: "/feature-clips/busy-tabs.webp",
    clipAlt: "The busy background tab warning turns on in the Performance section of Advanced settings."
  },
  {
    slug: "battery-saver",
    title: "Battery Saver",
    category: "privacy-speed",
    summary: "Choose when Ardia pauses busy background tabs to save power.",
    description: "The low-battery option starts at 20% charge or when your computer enters power-saving mode. The unplugged option also saves power whenever your laptop runs on battery.",
    howTo: [
      "Open Settings › Advanced and scroll to Performance.",
      "Open the Battery Saver menu.",
      "Choose When battery is low or When unplugged.",
      "Choose Never to let background tabs and animations keep running at full speed."
    ],
    settingsPath: performance + " › Battery Saver",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.1.0",
    docsHref: docsUrl("settings#advanced"),
    clip: "/feature-clips/battery-saver.mp4",
    poster: "/feature-clips/battery-saver.webp",
    clipAlt: "A search reveals Battery Saver, then the choice changes from low battery to When unplugged."
  },
  {
    slug: "restore-session",
    title: "Restore tabs unloaded",
    category: "privacy-speed",
    summary: "Keep yesterday’s tabs without loading every page at startup.",
    description: "Ardia opens a new tab and restores the saved pages to your sidebar. Each page waits until you select it to load.",
    howTo: [
      "Open Settings › General and find Startup and quitting.",
      "Set When Ardia quits to Keep tabs unloaded.",
      "Quit Ardia with your tabs still open, then launch it again.",
      "Select a restored tab to load that page."
    ],
    settingsPath: "Settings › General › Startup and quitting › When Ardia quits",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.51",
    hiddenGem: true,
    docsHref: docsUrl("settings#general"),
    clip: "/feature-clips/restore-session.mp4",
    poster: "/feature-clips/restore-session.webp",
    clipAlt: "Searching for restore brings up When Ardia quits, which changes to Keep tabs unloaded."
  },
  {
    slug: "preload",
    title: "Preload pages",
    category: "privacy-speed",
    summary: "Let likely destinations start loading before you click.",
    description: "Preloading can make a link open faster, but it can also fetch pages you never visit. You can choose a different setting for each profile.",
    howTo: [
      "Open Settings › Profiles.",
      "Select the profile you want to change at the top of the pane.",
      "Under This profile, turn Preload pages on or off.",
      "Select another profile to review its choice separately."
    ],
    settingsPath: "Settings › Profiles › This profile › Preload pages",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.47",
    docsHref: docsUrl("settings#profiles"),
    clip: "/feature-clips/preload.mp4",
    poster: "/feature-clips/preload.webp",
    clipAlt: "Settings highlights Preload pages for the Kitchen profile and explains which links may load early."
  },
  {
    slug: "usage-reports",
    title: "Review shared diagnostics",
    category: "privacy-speed",
    summary: "See what optional crash reports and usage stats include.",
    description: "Sharing starts off, and turning it off clears reports waiting to be sent. The anonymous daily open count and update checks are separate. You can review the local records even when sharing is off.",
    howTo: [
      "Open Settings › General and scroll to Privacy.",
      "Click What’s sent to see which details Ardia shares and which stay on this computer.",
      "Choose View My Data to save a copy in Downloads.",
      "Return to Privacy to change Share anonymous crash reports and usage stats."
    ],
    settingsPath: privacy + " › What’s sent",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.8",
    docsHref: docsUrl("privacy#crash-reports-and-usage-stats"),
    clip: "/feature-clips/usage-reports.mp4",
    poster: "/feature-clips/usage-reports.webp",
    clipAlt: "What’s sent opens from Privacy and scrolls through the diagnostic categories with sharing off."
  },
  {
    slug: "updates",
    title: "Stable and Nightly updates",
    category: "privacy-speed",
    summary: "Choose a release channel and check which version you’re running.",
    description: "Stable follows regular releases, while Nightly gets fixes earlier. If a package manager handles your installation, Ardia shows how to update it there.",
    howTo: [
      "Open Settings › General and find Updates.",
      "Check Version and choose Stable or Nightly under Update channel when available.",
      "Click Check Now to look for a newer build, or follow the instructions for your package manager.",
      "If Ardia offers an update, install it and relaunch when you’re ready."
    ],
    settingsPath: "Settings › General › Updates",
    shortcuts: [openSettings],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.37",
    docsHref: docsUrl("settings#general"),
    clip: "/feature-clips/updates.mp4",
    poster: "/feature-clips/updates.webp",
    clipAlt: "A search for Version scrolls General settings to Updates and the current Ardia build."
  }
];
