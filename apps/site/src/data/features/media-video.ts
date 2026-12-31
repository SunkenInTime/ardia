import { ALL_PLATFORMS, DESKTOP_PLATFORMS, MOBILE_PLATFORMS, docsUrl, type FeatureItem } from "./schema.ts";

const floatingVideo = docsUrl("split-view#picture-in-picture");
const sidebarPlayer = docsUrl("split-view#the-sidebar-player");
const openSettings = { label: "Open Settings", mac: ["⌘", ","], pc: ["Ctrl", ","] };
const showSidebar = { label: "Show or hide the sidebar", mac: ["⌘", "S"], pc: ["Ctrl", "S"] };
const downloads = { label: "Open Downloads", mac: ["⇧", "⌘", "J"], pc: ["Ctrl", "J"] };

export const mediaVideoFeatures: readonly FeatureItem[] = [
  {
    slug: "picture-in-picture",
    title: "Picture in Picture",
    category: "media-video",
    summary: "Keep a video in view while you work in another tab or app.",
    description: "Float a tutorial beside the project you’re working on. On Mac, a video you pop out yourself stays afloat even when you revisit its tab.",
    howTo: [
      "Start a video and leave it playing.",
      "On desktop, choose Picture in Picture in Site Controls or click the same button in the sidebar player.",
      "On iPhone, tap the floating player button beside the video. On Android, leave Ardia with a full-screen video playing and Automatic Picture in Picture on.",
      "On Mac, right-click the floating video and choose Back to Tab to put it back in the page."
    ],
    settingsPath: "Site Controls › Picture in Picture",
    platforms: ALL_PLATFORMS,
    since: "0.1.0",
    docsHref: floatingVideo,
    clip: "/feature-clips/picture-in-picture.mp4",
    poster: "/feature-clips/picture-in-picture.webp",
    clipAlt: "After switching to Motion Archive, the viewer turns Picture in Picture on and back off from the sidebar player."
  },
  {
    slug: "automatic-pip",
    title: "Automatic Picture in Picture",
    category: "media-video",
    summary: "Let the player pop out when you leave a video.",
    description: "On Mac, Windows and Linux, you can take notes in another tab while the video floats beside it. Returning to the original tab puts the video back in the page. Supported calls can pop out too.",
    howTo: [
      "On Mac, Windows or Linux, open Settings › Tabs and turn on Automatic Picture in Picture under Media.",
      "On iPhone, turn on Mini Player and Pop Out Video When Switching Tabs in Settings › Picture in Picture. On Android, enable Automatic Picture in Picture there.",
      "Play a video and switch tabs. On Android, enter full screen and leave Ardia instead.",
      "Return to the video to keep watching in the page."
    ],
    settingsPath: "Settings › Tabs › Media › Automatic Picture in Picture",
    shortcuts: [openSettings],
    platforms: ALL_PLATFORMS,
    since: "0.1.0",
    docsHref: floatingVideo,
    clip: "/feature-clips/automatic-pip.mp4",
    poster: "/feature-clips/automatic-pip.webp",
    clipAlt: "The Media pane opens in Tabs settings and Automatic Picture in Picture switches on."
  },
  {
    slug: "pip-sites",
    title: "Picture in Picture by site",
    category: "media-video",
    summary: "Keep videos from one site in their tabs while others pop out.",
    description: "You can keep a meeting in view without letting every news clip follow you around. Ardia remembers the exception for that site in the current profile.",
    howTo: [
      "Play a video in a regular Chromium tab on the site you want to change.",
      "Click the sliders in the address bar to open Site Controls.",
      "Choose Automatic Picture in Picture › Off for This Site.",
      "Choose On to allow pop-outs again, or Off Everywhere to stop them across sites."
    ],
    settingsPath: "Site Controls › Automatic Picture in Picture",
    platforms: ["mac", "linux"],
    since: "0.2.51",
    hiddenGem: true,
    docsHref: docsUrl("site-controls#the-site-controls-panel"),
    clip: "/feature-clips/pip-sites.mp4",
    poster: "/feature-clips/pip-sites.webp",
    clipAlt: "Site Controls shows Automatic Picture in Picture turned off for the Form Studio video while the browser-wide setting stays on."
  },
  {
    slug: "pip-captions",
    title: "Floating captions",
    category: "media-video",
    summary: "Keep subtitles readable when a video leaves its tab.",
    description: "YouTube and other supported players carry their captions into Picture in Picture. A live preview lets you try different sizes, weights and backgrounds before you go back to the video.",
    howTo: [
      "Turn on subtitles in the video’s own controls.",
      "In Settings › Tabs, open Picture in Picture captions to see the preview.",
      "Try a larger text size or a darker background, then choose the position and maximum number of lines.",
      "Open Picture in Picture from Site Controls to watch with your new caption style."
    ],
    settingsPath: "Settings › Tabs › Picture in Picture captions",
    shortcuts: [{ label: openSettings.label, mac: openSettings.mac }],
    platforms: ["mac"],
    since: "0.2.52",
    docsHref: floatingVideo,
    clip: "/feature-clips/pip-captions.mp4",
    poster: "/feature-clips/pip-captions.webp",
    clipAlt: "The live caption preview grows larger and bolder, then moves the subtitles from the bottom to the top of the picture."
  },
  {
    slug: "resize-pip",
    title: "Resize a floating video",
    category: "media-video",
    summary: "Resize the player with a pinch or a scroll.",
    description: "Make a diagram easier to read, then shrink the video to make room for your notes. Ardia keeps the picture in proportion and remembers the size next time.",
    howTo: [
      "Start a video and choose Picture in Picture in Site Controls.",
      "Move the pointer over the floating video.",
      "Pinch in or out on the trackpad, or hold Command and scroll with a mouse or trackpad."
    ],
    settingsPath: "Site Controls › Picture in Picture",
    platforms: ["mac"],
    since: "0.2.28",
    hiddenGem: true,
    docsHref: floatingVideo
  },
  {
    slug: "throw-pip",
    title: "Throw a video to a corner",
    category: "media-video",
    summary: "Flick the floating player into a screen corner.",
    description: "Move a video off the paragraph you’re reading in one gesture. The player settles into the corner you swipe toward and keeps playing.",
    howTo: [
      "Open a video in Picture in Picture.",
      "Rest the pointer over the floating video.",
      "Swipe quickly with two fingers on the trackpad toward the corner you want."
    ],
    settingsPath: "Site Controls › Picture in Picture",
    platforms: ["mac"],
    since: "0.2.40",
    hiddenGem: true,
    docsHref: floatingVideo
  },
  {
    slug: "pip-skip",
    title: "Skip ten seconds",
    category: "media-video",
    summary: "Replay a line or jump ahead with a click on the video.",
    description: "The left and right sides of a floating video act as ten-second skip buttons. If you’re working in another app, the first click focuses the player.",
    howTo: [
      "Open a video you can rewind in Picture in Picture.",
      "Click the center of the player to focus it.",
      "Click the left side to go back ten seconds or the right side to jump ahead."
    ],
    settingsPath: "Site Controls › Picture in Picture",
    platforms: ["mac"],
    since: "0.2.47",
    hiddenGem: true,
    docsHref: floatingVideo
  },
  {
    slug: "mini-player",
    title: "Sidebar player",
    category: "media-video",
    summary: "Pause, skip or seek without leaving the page you’re reading.",
    description: "The Playing now card shows what’s playing at the foot of the sidebar. Hover to see the artist and timeline. If several tabs are playing, pick the artwork for the one you want to control.",
    howTo: [
      "Start a track or podcast and switch to another tab.",
      "Hover over Playing now above the Space switcher.",
      "Click Pause or drag the playhead to a new position.",
      "Use the arrows to change tracks or skip 15 seconds, depending on the player."
    ],
    settingsPath: "Sidebar › Playing now",
    shortcuts: [showSidebar],
    platforms: DESKTOP_PLATFORMS,
    since: "0.1.0",
    docsHref: sidebarPlayer,
    clip: "/feature-clips/mini-player.mp4",
    poster: "/feature-clips/mini-player.webp",
    clipAlt: "A listener switches from Liner Notes to Vinyl Index, then pauses and resumes the track in the sidebar."
  },
  {
    slug: "player-volume",
    title: "Volume from the sidebar",
    category: "media-video",
    summary: "Turn down a playing tab without changing your computer’s volume.",
    description: "Hover over the speaker to reveal a volume slider in the sidebar player. You can quiet a podcast while keeping a call in another tab at its usual level.",
    howTo: [
      "Play audio or video, then hover over Playing now in the sidebar.",
      "If several tabs are playing, select the artwork for the one you want.",
      "Rest the pointer on the speaker until the slider opens.",
      "Drag left to lower the volume or right to raise it."
    ],
    settingsPath: "Sidebar › Playing now › Speaker",
    shortcuts: [showSidebar],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.51",
    hiddenGem: true,
    docsHref: sidebarPlayer,
    clip: "/feature-clips/player-volume.mp4",
    poster: "/feature-clips/player-volume.webp",
    clipAlt: "The sidebar speaker expands into a slider. Dragging it left lowers the volume while the Madeira guide stays open."
  },
  {
    slug: "playing-across-profiles",
    title: "Playing Now across Spaces",
    category: "media-video",
    summary: "Keep playback controls in reach as you switch Spaces.",
    description: "Leave a podcast playing in your personal Space and pause it from work. The card follows you between profiles in the same window while the tab stays in its original Space.",
    howTo: [
      "Open Settings › Tabs and find Media.",
      "Turn on Keep Playing now across profiles.",
      "Start playback and click another Space’s dot at the bottom of the sidebar.",
      "Hover over Playing now in the new Space and click Pause."
    ],
    settingsPath: "Settings › Tabs › Media › Keep Playing now across profiles",
    shortcuts: [{ label: "Next profile", mac: ["⌥", "⌘", "→"], pc: ["Ctrl", "Alt", "Right"] }],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.47",
    docsHref: sidebarPlayer,
    clip: "/feature-clips/playing-across-profiles.mp4",
    poster: "/feature-clips/playing-across-profiles.webp",
    clipAlt: "The Playing now card stays in place as Studio switches to Research. The listener pauses the Studio recording from the fern atlas."
  },
  {
    slug: "mute",
    title: "Mute a tab or site",
    category: "media-video",
    summary: "Silence one tab or keep a whole site quiet.",
    description: "Muting a tab leaves other tabs on the same site audible. Mute Site also silences future visits, even after you restart Ardia.",
    howTo: [
      "Find the speaker beside the tab playing sound.",
      "Click the speaker to mute that tab. Click it again to restore sound.",
      "To silence the whole site, right-click the tab and choose Mute Site.",
      "Right-click a tab on that site and choose Unmute Site to allow sound again."
    ],
    settingsPath: "Tab menu › Mute Tab or Mute Site",
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.43",
    docsHref: docsUrl("site-controls#permissions"),
    clip: "/feature-clips/mute.mp4",
    poster: "/feature-clips/mute.webp",
    clipAlt: "The speaker in Playing now mutes the Print Archive tab, then restores its sound without interrupting playback."
  },
  {
    slug: "upscaling",
    title: "Video upscaling",
    category: "media-video",
    summary: "Sharpen low-resolution video when you enlarge it.",
    description: "On Macs with Apple silicon, Ardia can use the GPU to sharpen video at 720p or below. It only works on the tab you’re watching when the picture is larger than its source.",
    howTo: [
      "Open Settings › Tabs on a Mac with Apple silicon.",
      "Under Media, turn on Video upscaling.",
      "Play a video at 720p or lower and enlarge the player beyond the video’s original size."
    ],
    settingsPath: "Settings › Tabs › Media › Video upscaling",
    shortcuts: [{ label: openSettings.label, mac: openSettings.mac }],
    platforms: ["mac"],
    since: "0.2.38",
    docsHref: docsUrl("settings#tabs"),
    clip: "/feature-clips/upscaling.mp4",
    poster: "/feature-clips/upscaling.webp",
    clipAlt: "Tabs settings opens to Media, where Video upscaling turns on for low-resolution video on Apple silicon."
  },
  {
    slug: "protected-video",
    title: "Protected video in WebKit",
    category: "media-video",
    summary: "Try Safari’s engine when a protected stream won’t play.",
    description: "Some streaming services require video protection that Chromium can’t provide on Mac. Ardia can suggest WebKit when playback fails and remember which engine to use for the site.",
    howTo: [
      "In Automatic mode, open Settings › Advanced › Web engine.",
      "Turn on Offer WebKit when a video won't play. If the streaming rule is missing, choose Add Streaming Sites.",
      "When a video fails, accept the WebKit suggestion or choose View › Open Page in WebKit.",
      "Try the stream again. If it works, choose WebKit under Site Controls › Opens in to remember it for that site."
    ],
    settingsPath: "Settings › Advanced › Web engine › Offer WebKit when a video won't play",
    shortcuts: [{ label: openSettings.label, mac: openSettings.mac }],
    platforms: ["mac"],
    since: "0.2.41",
    docsHref: docsUrl("site-controls#video-that-wont-play-mac"),
    clip: "/feature-clips/protected-video.mp4",
    poster: "/feature-clips/protected-video.webp",
    clipAlt: "The Web engine pane opens in Advanced settings. Adding streaming sites creates a WebKit rule for protected video."
  },
  {
    slug: "cast",
    title: "Cast video",
    category: "media-video",
    summary: "Send a video to a compatible TV or receiver.",
    description: "Cast the tab to show its contents on a larger screen. You can keep browsing in other tabs while the receiver shows the one you picked.",
    howTo: [
      "Connect your Mac and receiver to the same network and open the video in a Chromium tab.",
      "Open Site Controls and choose Cast… under More Site Controls if it isn’t among the quick actions.",
      "Choose Cast Tab and select the receiver.",
      "Use the Cast menu to stop casting when you’re done."
    ],
    settingsPath: "Site Controls › More Site Controls › Cast…",
    platforms: ["mac"],
    since: "0.1.0",
    docsHref: docsUrl("site-controls#the-site-controls-panel")
  },
  {
    slug: "screen-share",
    title: "Share a window or screen",
    category: "media-video",
    summary: "Show a single window or your whole display in a call.",
    description: "Share just the slides to keep other windows out of your presentation. Windows and Linux on X11 show previews in the picker. On Mac, you can include system audio when the call supports it.",
    howTo: [
      "Join a call and choose the site’s screen sharing or presentation control.",
      "Pick a window or display and check the preview if one is available.",
      "Choose whether to include audio if offered, then confirm the share.",
      "Use the sharing indicator or the call’s stop button to finish."
    ],
    settingsPath: "Call controls › Share screen",
    platforms: DESKTOP_PLATFORMS,
    since: "0.1.0",
    docsHref: docsUrl("site-controls#permissions")
  },
  {
    slug: "phone-video",
    title: "Full-screen video gestures",
    category: "media-video",
    summary: "Swipe on a full-screen video to adjust brightness, sound or playback.",
    description: "Vertical swipes adjust brightness on one side of the picture and volume on the other. A horizontal swipe lets you find a moment in a video you can rewind.",
    howTo: [
      "Start a video and open the full-screen player.",
      "Swipe up or down on the left side to adjust brightness.",
      "Swipe up or down on the right side to change the volume.",
      "Swipe horizontally to seek, then lift your finger to resume from that point."
    ],
    settingsPath: "Video player › Full screen",
    platforms: MOBILE_PLATFORMS,
    since: "1.0.1",
    docsHref: docsUrl("phone")
  },
  {
    slug: "capture-page",
    title: "Capture a page",
    category: "media-video",
    summary: "Capture a whole page, including the parts below the window.",
    description: "Take one picture of a long article or receipt without stitching screenshots together. On Mac, you can also copy the visible page, draw a rectangle or pick a single element.",
    howTo: [
      "Open the page and wait for its images to load.",
      "Open the Command Bar, type Capture Full Page and choose the matching command.",
      "On Mac, press Shift-Command-1 instead to copy only what’s in view.",
      "For a smaller selection on Mac, press Shift-Command-2 and click an element or drag around an area."
    ],
    settingsPath: "Command Bar › Capture Full Page",
    shortcuts: [
      { label: "Open the Command Bar", mac: ["⌘", "L"], pc: ["Ctrl", "L"] },
      { label: "Capture visible page", mac: ["⇧", "⌘", "1"] },
      { label: "Capture a selection", mac: ["⇧", "⌘", "2"] }
    ],
    platforms: DESKTOP_PLATFORMS,
    since: "0.2.51",
    docsHref: docsUrl("command-bar"),
    clip: "/feature-clips/capture-page.mp4",
    poster: "/feature-clips/capture-page.webp",
    clipAlt: "A selection rectangle frames the fern illustration in the page capture tool, with its dimensions visible before dismissal."
  },
  {
    slug: "downloads",
    title: "Downloads",
    category: "media-video",
    summary: "Check a transfer’s progress or reopen a file you just saved.",
    description: "Downloads keeps active transfers and finished files together. On desktop, you can give each profile its own folder or choose a destination every time.",
    howTo: [
      "Start a download, then open Downloads from the browser’s menu or use the desktop shortcut.",
      "Check the progress of the transfer and select the file once it finishes.",
      "On desktop, open Settings › General › Downloads to change the destination.",
      "Choose Separate folder for each profile or turn on Ask where to save each file."
    ],
    settingsPath: "Settings › General › Downloads",
    shortcuts: [downloads],
    platforms: ALL_PLATFORMS,
    since: "0.1.0",
    docsHref: docsUrl("settings#general"),
    clip: "/feature-clips/downloads.mp4",
    poster: "/feature-clips/downloads.webp",
    clipAlt: "Downloading sourdough notes opens the Downloads panel with the finished file beside the recipe."
  },
  {
    slug: "drag-download",
    title: "Drag the latest download",
    category: "media-video",
    summary: "Drag a finished file straight from Ardia into a message.",
    description: "The Downloads circle doubles as a handle for the latest file. Use it to attach a photo, drop a document into an upload field or move a file into Finder.",
    howTo: [
      "Download a file and wait for its progress circle to finish.",
      "Press and hold the Downloads circle in Ardia.",
      "Drag it over a message, upload field or Finder folder and release."
    ],
    settingsPath: "Downloads › Latest finished file",
    shortcuts: [{ label: downloads.label, mac: downloads.mac }],
    platforms: ["mac"],
    since: "0.2.51",
    hiddenGem: true,
    docsHref: docsUrl("settings#general"),
    clip: "/feature-clips/drag-download.mp4",
    poster: "/feature-clips/drag-download.webp",
    clipAlt: "Dragging the Downloads circle lifts the latest release checklist as a file icon and carries it across the sidebar."
  }
];
