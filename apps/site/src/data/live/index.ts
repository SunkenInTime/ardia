import type { Notes } from "../releaseNotes";
import { compareVersions } from "../versions";
import { nightly6 } from "./0.2.53-nightly.6";
import { nightly7 } from "./0.2.53-nightly.7";
import type { Point, Scene, Stop } from "./types";

export const FIRST_LIVE_RELEASE = "0.2.53-nightly.6";
export const hasLiveNotes = (version: string) => compareVersions(version, FIRST_LIVE_RELEASE) >= 0;
export const liveNotesPath = (version: string) => `release-notes/live/${version}/`;

const SCENES: Record<string, Scene[]> = {
  "0.2.53-nightly.6": nightly6,
  "0.2.53-nightly.7": nightly7,
};

const REST_AT_ONCE = 6;
const OPEN = "Not yet";

const plain = (html: string) =>
  html
    .replace(/<[^>]+>/g, "")
    .replace(/[‘’]/g, "'")
    .replace(/[“”]/g, '"')
    .toLowerCase();
const withoutThanks = (html: string) => html.replace(/\s*Thanks(?:,| to)\s.*$/s, "").trim();

function pointsOf(notes: Notes): Point[] {
  return notes.sections.flatMap(({ name, items }) =>
    items.map((item) => {
      const bold = item.match(/^\s*<strong>([\s\S]*?)<\/strong>([\s\S]*)$/);
      return bold ? { section: name, lead: bold[1]!, html: bold[2]!.trim() } : { section: name, lead: withoutThanks(item), html: "" };
    }),
  );
}

export function liveStops(version: string, notes: Notes): Stop[] {
  const left = new Set(pointsOf(notes));
  const take = (key: string) => {
    const found = [...left].find(({ lead }) => plain(lead).includes(key.toLowerCase()));
    if (found) left.delete(found);
    else console.warn(`live notes ${version}: no unused point matches "${key}", so it falls back to the list at the end`);
    return found;
  };

  const stops: Stop[] = (SCENES[version] ?? []).flatMap((scene) => {
    const points = (scene.points ?? []).map(take).filter((point) => point !== undefined);
    if (!points.length) return [];
    const [only] = points;
    const single = points.length === 1 && !scene.title;
    return {
      scene,
      label: only!.section,
      title: scene.title ?? only!.lead,
      html: single ? only!.html : (scene.text ?? ""),
      list: single ? [] : points.map(({ lead }) => lead),
      count: points.length,
    };
  });

  const rest = [...left];
  for (const section of new Set(rest.map((point) => point.section))) {
    const points = rest.filter((point) => point.section === section);
    for (let from = 0; from < points.length; from += REST_AT_ONCE) {
      const some = points.slice(from, from + REST_AT_ONCE);
      const single = some.length === 1;
      stops.push({
        scene: {},
        label: section,
        title: single ? some[0]!.lead : section === OPEN ? "Still on the list." : "Also in this release.",
        html: single ? some[0]!.html : "",
        list: single ? [] : some.map(({ lead }) => lead),
        count: some.length,
      });
    }
  }
  return stops;
}
