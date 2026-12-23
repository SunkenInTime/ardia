import type { APIRoute } from "astro";
import { bench } from "../data/bench";
import { isoDate, releasePath, releases } from "../data/releaseNotes";
import { PAGES, homeUrl } from "../data/site";

const todayUtc = () => new Date().toISOString().slice(0, 10);
const clampDate = (date: string | undefined, cap: string) => (date && date > cap ? cap : date);

export const GET: APIRoute = async ({ site }) => {
  const home = homeUrl(site);
  const cap = todayUtc();
  const all = await releases();
  const stable = all.filter((r) => !r.nightly);
  const newest = clampDate(stable.map((r) => isoDate(r.date)).sort().at(-1), cap);
  const newestNote = clampDate(all.map((r) => isoDate(r.date)).sort().at(-1), cap);
  const benchDate = clampDate(bench && !bench.sample ? bench.measured : newest, cap);
  const pages: [string, string | undefined][] = [
    [PAGES.home, newest],
    [PAGES.arc, newest],
    [PAGES.cli, newest],
    [PAGES.benchmarks, benchDate],
    [PAGES.agentBench, newest],
    [PAGES.vsDia, benchDate],
    [PAGES.vsHelium, benchDate],
    [PAGES.importFromArc, newest],
    [PAGES.downloads, newest],
    [PAGES.try, newest],
    [PAGES.donate, newest],
    [PAGES.notes, newestNote],
    ...stable.map((r): [string, string] => [releasePath(r.version), clampDate(isoDate(r.date), cap)!]),
    [PAGES.press, newest],
    [PAGES.privacy, undefined],
    [PAGES.terms, undefined],
  ];
  const urls = pages.map(
    ([path, modified]) => `  <url><loc>${new URL(path, home)}</loc>${modified ? `<lastmod>${modified}</lastmod>` : ""}</url>`,
  );
  return new Response(
    `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls.join("\n")}\n</urlset>\n`,
    { headers: { "Content-Type": "application/xml; charset=utf-8" } },
  );
};
