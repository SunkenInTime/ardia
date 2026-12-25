import { getCollection } from "astro:content";
import { compareVersions, newestReleaseFirst } from "./versions";

export type NoteSection = {
  name: string;
  slug: string;
  items: string[];
  html: string;
};

export type Notes = {
  intro: string;
  sections: NoteSection[];
};

export type Release = {
  version: string;
  date: Date;
  headline: string;
  nightly: boolean;
  notes: Notes;
  description: string;
  video?: string;
};

const DESCRIPTION_LIMIT = 158;

const scrollTables = (html: string) =>
  html.replace(/<table\b/g, '<div class="table-scroll"><table').replace(/<\/table>/g, "</table></div>");

const sectionName = (raw: string) => raw.replace(/<[^>]+>/g, "").trim();
const sectionSlug = (name: string) => name.toLowerCase().replace(/[^a-z]+/g, "-").replace(/^-|-$/g, "");

const NAMED_ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " " };
const plainText = (html: string) =>
  html
    .replace(/<[^>]+>/g, "")
    .replace(/&#x([0-9a-f]+);/gi, (_, hex: string) => String.fromCodePoint(parseInt(hex, 16)))
    .replace(/&#(\d+);/g, (_, dec: string) => String.fromCodePoint(Number(dec)))
    .replace(/&(\w+);/g, (whole, name: string) => NAMED_ENTITIES[name] ?? whole)
    .replace(/\s+/g, " ")
    .trim();

const fit = (text: string, limit = DESCRIPTION_LIMIT) => {
  if (text.length <= limit) return text;
  const cut = text.slice(0, limit - 1);
  const sentence = cut.lastIndexOf(". ");
  if (sentence > limit * 0.55) return cut.slice(0, sentence + 1);
  return `${cut.slice(0, cut.lastIndexOf(" ")).replace(/[,;:]$/, "")}…`;
};

const wordsOf = (text: string) => new Set(text.toLowerCase().replace(/[’']/g, "").match(/[a-z0-9]+/g) ?? []);
function echoes(a: string, b: string) {
  const [x, y] = [wordsOf(a), wordsOf(b)];
  const shared = [...x].filter((w) => y.has(w)).length;
  return shared / Math.min(x.size, y.size) >= 0.6;
}

function describe(headline: string, html: string) {
  const intro = html.match(/^\s*<p>([\s\S]*?)<\/p>/)?.[1];
  if (intro) return fit(plainText(intro));
  const leads = [...html.matchAll(/<li>\s*<strong>([\s\S]*?)<\/strong>/g)].map((m) => plainText(m[1]!));
  const items = leads.length ? leads : [...html.matchAll(/<li>([\s\S]*?)<\/li>/g)].map((m) => plainText(m[1]!));
  let text = headline;
  for (const item of items.filter((item) => !echoes(item, headline))) {
    const next = `${text} ${/[.!?…]$/.test(item) ? item : `${item}.`}`;
    if (next.length > DESCRIPTION_LIMIT) return text === headline ? fit(next) : text;
    text = next;
  }
  return text;
}

function firstList(html: string) {
  const items: string[] = [];
  let depth = 0;
  let start = 0;
  for (const tag of html.matchAll(/<(\/?)(?:ul|ol|li)\b[^>]*>/g)) {
    if (tag[1]) {
      depth--;
      if (depth === 1) items.push(html.slice(start, tag.index));
      if (depth === 0) return { items, after: html.slice(tag.index + tag[0].length).trim() };
    } else {
      depth++;
      if (depth === 2) start = tag.index + tag[0].length;
    }
  }
  return null;
}

export function notesFrom(html: string): Notes {
  const start = html.search(/<h2\b/);
  const intro = start < 0 ? html : html.slice(0, start);
  const chunks = start < 0 ? [] : html.slice(start).split(/(?=<h2\b)/);
  const sections = chunks.map((chunk) => {
    const end = chunk.indexOf("</h2>");
    const name = sectionName(chunk.slice(0, end));
    const body = chunk.slice(end + 5).trim();
    const list = body.startsWith("<ul>") ? firstList(body) : null;
    return {
      name,
      slug: sectionSlug(name),
      items: list?.items ?? [],
      html: scrollTables(list ? list.after : body),
    };
  });
  return { intro: intro.trim(), sections };
}

export async function releases(): Promise<Release[]> {
  const notes = await getCollection("releaseNotes");
  return notes.map((n) => {
    const raw = n.rendered?.html ?? "";
    return {
      version: n.id,
      date: n.data.date,
      headline: n.data.headline,
      nightly: /-nightly\.\d+$/.test(n.id),
      notes: notesFrom(raw),
      description: describe(n.data.headline, raw),
      video: n.data.video,
    };
  }).sort(newestReleaseFirst);
}

export const isoDate = (d: Date) => d.toISOString().slice(0, 10);
export const releasePath = (version: string) => `release-notes/${version}/`;

export type PhonePlatform = "iphone" | "android";
export type PhoneRelease = {
  id: string;
  platform: PhonePlatform;
  version: string;
  build?: number;
  date: Date;
  headline: string;
  notes: Notes;
};

export async function phoneReleases(platform: PhonePlatform): Promise<PhoneRelease[]> {
  const notes = await getCollection("phoneNotes", ({ data }) => data.platform === platform);
  return notes
    .map(({ id, data, rendered }) => ({ id, ...data, notes: notesFrom(rendered?.html ?? "") }))
    .sort((a, b) => b.date.getTime() - a.date.getTime() || compareVersions(b.version, a.version) || (b.build ?? 0) - (a.build ?? 0));
}
