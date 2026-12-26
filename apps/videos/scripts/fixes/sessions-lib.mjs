import look from "./demo-look.json" with { type: "json" };
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { session } from "../../../../scripts/lib/instance.mjs";

export const out = process.argv[2];
export const FRAME = [80, 60, 1360, 860];
export const PERSONAL = { id: "default", name: "Personal", color: "plum", icon: "🪐" };
export const DEMO_SETTINGS = {
  appearance: "dark",
  addressBar: "sidebar",
  balancedTopApps: true,
  closedTopAppTiles: true,
  newTabButtonPosition: "top",
  tabLayout: "sidebar",
  spacesFollowAppearance: true,
  glassTintWithTheme: true,
  glassTintAmount: 0.14,
  extendWebsiteColor: false,
  adaptTextToColor: true,
  sidebarTextContrast: "auto",
  searchSuggestions: false,
  warnBeforeQuitting: false,
  sidebarWidth: 256,
};

export function writeSession(file, { profiles = [PERSONAL], tabs, groups, active, activeTabIds, frame = FRAME, windows, windowExtra = {}, settings = DEMO_SETTINGS, extra = {} }) {
  const s = session({
    profiles: profiles.map(profile => ({ ...profile, ...look })),
    windows: windows ?? [{ id: "w1", frame, profileId: "default", activeTabIds: activeTabIds ?? { default: active }, ...windowExtra }],
    tabs,
    ...(groups ? { groups } : {}),
  });
  Object.assign(s, extra);
  s.settings = { ...DEMO_SETTINGS, ...settings };
  writeFileSync(join(out, file), JSON.stringify(s, null, 2));
  return s;
}
