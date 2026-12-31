export type CategoryId =
  | "spaces-sidebar"
  | "tabs-folders"
  | "command-bar"
  | "split-peek-little"
  | "media-video"
  | "look-feel"
  | "privacy-speed"
  | "automation-cli"
  | "sync-phone";

export type PlatformId = "mac" | "windows" | "linux" | "iphone" | "android";

export interface FeatureCategory {
  id: CategoryId;
  label: string;
  description: string;
}

export interface ShortcutGroup {
  label?: string;
  mac: string[];
  pc?: string[];
}

export interface FeatureItem {
  slug: string;
  title: string;
  category: CategoryId;
  summary: string;
  description: string;
  howTo: string[];
  settingsPath?: string;
  shortcuts?: ShortcutGroup[];
  platforms: PlatformId[];
  since?: string;
  hiddenGem?: boolean;
  startHereOrder?: 1 | 2 | 3 | 4 | 5;
  docsHref?: string;
  clip?: string;
  poster?: string;
  clipAlt?: string;
}

export const FEATURE_CATEGORIES: readonly FeatureCategory[] = [
  {
    "id": "spaces-sidebar",
    "label": "Spaces & Sidebar",
    "description": "Separate projects, switch accounts and keep your everyday sites in reach."
  },
  {
    "id": "tabs-folders",
    "label": "Tabs & Folders",
    "description": "Group related pages, tidy a busy window and bring closed tabs back."
  },
  {
    "id": "command-bar",
    "label": "Command Bar",
    "description": "Find a page, search a favorite site or run a command from the keyboard."
  },
  {
    "id": "split-peek-little",
    "label": "Split, Peek & Little",
    "description": "Compare pages or follow a link without losing your place."
  },
  {
    "id": "media-video",
    "label": "Media & Video",
    "description": "Control playback, float a video and share what’s on screen."
  },
  {
    "id": "look-feel",
    "label": "Look & Feel",
    "description": "Choose the colors, controls and layout of your window."
  },
  {
    "id": "privacy-speed",
    "label": "Privacy & Speed",
    "description": "Choose what sites can do and which tabs stay awake."
  },
  {
    "id": "automation-cli",
    "label": "Automation & CLI",
    "description": "Route links, connect services and control Ardia from scripts."
  },
  {
    "id": "sync-phone",
    "label": "Sync & Phone",
    "description": "Carry tabs between devices and browse one-handed on your phone."
  }
];

export const DESKTOP_PLATFORMS: PlatformId[] = ["mac", "windows", "linux"];
export const MOBILE_PLATFORMS: PlatformId[] = ["iphone", "android"];
export const ALL_PLATFORMS: PlatformId[] = [...DESKTOP_PLATFORMS, ...MOBILE_PLATFORMS];
export const docsUrl = (slug: string) => "https://ardia.dev/docs/" + slug;
