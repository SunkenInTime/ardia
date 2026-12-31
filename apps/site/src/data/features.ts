export type {
  CategoryId,
  FeatureCategory,
  FeatureItem,
  PlatformId,
  ShortcutGroup,
} from "./features/schema.ts";
export { FEATURE_CATEGORIES } from "./features/schema.ts";
import type { CategoryId, FeatureItem } from "./features/schema.ts";
import { FEATURE_CATEGORIES } from "./features/schema.ts";
import { spacesSidebarFeatures } from "./features/spaces-sidebar.ts";
import { tabsFoldersFeatures } from "./features/tabs-folders.ts";
import { commandBarFeatures } from "./features/command-bar.ts";
import { splitPeekLittleFeatures } from "./features/split-peek-little.ts";
import { mediaVideoFeatures } from "./features/media-video.ts";
import { lookFeelFeatures } from "./features/look-feel.ts";
import { privacySpeedFeatures } from "./features/privacy-speed.ts";
import { automationCliFeatures } from "./features/automation-cli.ts";
import { syncPhoneFeatures } from "./features/sync-phone.ts";

const rawFeatures: readonly FeatureItem[] = [
  ...spacesSidebarFeatures,
  ...tabsFoldersFeatures,
  ...commandBarFeatures,
  ...splitPeekLittleFeatures,
  ...mediaVideoFeatures,
  ...lookFeelFeatures,
  ...privacySpeedFeatures,
  ...automationCliFeatures,
  ...syncPhoneFeatures,
];

const priorityOrder = new Map<string, number>([
  ["spaces", 0],
  ["split-view", 1],
  ["peek", 2],
  ["command-bar", 3],
  ["little-ardia", 4],
]);

export const FEATURES: readonly FeatureItem[] = [...rawFeatures].sort((a, b) => {
  const pa = priorityOrder.get(a.slug);
  const pb = priorityOrder.get(b.slug);
  if (pa !== undefined && pb !== undefined) return pa - pb;
  if (pa !== undefined) return -1;
  if (pb !== undefined) return 1;
  return 0;
});

export const START_HERE_FEATURES: readonly FeatureItem[] = FEATURES
  .filter((item): item is FeatureItem & { startHereOrder: NonNullable<FeatureItem["startHereOrder"]> } => item.startHereOrder !== undefined)
  .sort((a, b) => a.startHereOrder - b.startHereOrder);

const byCategory = Object.fromEntries(
  FEATURE_CATEGORIES.map((category) => [category.id, 0]),
) as Record<CategoryId, number>;

for (const feature of FEATURES) byCategory[feature.category] += 1;

export const FEATURE_STATS = {
  total: FEATURES.length,
  clips: FEATURES.filter((feature) => Boolean(feature.clip)).length,
  hiddenGems: FEATURES.filter((feature) => Boolean(feature.hiddenGem)).length,
  byCategory,
};
