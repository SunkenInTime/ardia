#!/usr/bin/env node
import { clickhouse } from "./telemetry-env.mjs";

const days = Math.max(1, Math.min(365, Number(process.argv[2] ?? 30) || 30));

const SITE =
  "source IN ('ardia-site', 'netnyahoo-site', 'posthog-cloud') AND lib IN ('web', 'ardia-web', 'netnyahoo-web') AND host IN ('ardia.dev', 'www.ardia.dev', 'netnyahoo.com', 'www.netnyahoo.com')";

const queries = [
  {
    title: `Channels & conversion (last ${days}d)`,
    headers: ["Channel", "Visitors", "Downloads", "Conv %"],
    sql: `
SELECT
  multiIf(
    position(lower(properties['$current_url']), 'utm_source=chatgpt') > 0 OR lower(referring_domain) LIKE '%chatgpt%' OR lower(referring_domain) LIKE '%openai%', 'ChatGPT',
    lower(referring_domain) LIKE '%perplexity%' OR position(lower(properties['$current_url']), 'utm_source=perplexity') > 0, 'Perplexity',
    lower(referring_domain) LIKE '%claude%', 'Claude',
    lower(referring_domain) LIKE '%gemini%', 'Gemini',
    lower(referring_domain) LIKE '%google%', 'Google',
    lower(referring_domain) LIKE '%duckduckgo%', 'DuckDuckGo',
    lower(referring_domain) LIKE '%brave%', 'Brave Search',
    lower(referring_domain) LIKE '%bing%', 'Bing',
    lower(referring_domain) LIKE '%kagi%', 'Kagi',
    lower(referring_domain) LIKE '%byearc%' OR lower(referring_domain) LIKE '%arclikes%' OR lower(referring_domain) LIKE '%alternativeto%' OR lower(referring_domain) LIKE '%opensourcealternatives%', 'Directories',
    lower(referring_domain) LIKE '%t.co%' OR lower(referring_domain) LIKE '%reddit%', 'Social',
    'Direct / Other'
  ) AS channel,
  uniqExactIf(distinct_id, event = '$pageview') AS visitors,
  uniqExactIf(distinct_id, event = 'download_clicked') AS downloads,
  round(100.0 * downloads / greatest(visitors, 1), 1) AS conv_pct
FROM telemetry.events
WHERE event IN ('$pageview', 'download_clicked') AND ${SITE} AND timestamp > now() - INTERVAL ${days} DAY
GROUP BY channel
ORDER BY visitors DESC`,
  },
  {
    title: `Key AEO landing pages (last ${days}d)`,
    headers: ["Path", "Visitors", "Search", "AI", "Downloads", "Conv %"],
    sql: `
SELECT
  pathname,
  uniqExactIf(distinct_id, event = '$pageview') AS visitors,
  uniqExactIf(distinct_id, event = '$pageview' AND (lower(referring_domain) LIKE '%google%' OR lower(referring_domain) LIKE '%duckduckgo%' OR lower(referring_domain) LIKE '%bing%' OR lower(referring_domain) LIKE '%brave%' OR lower(referring_domain) LIKE '%kagi%')) AS from_search,
  uniqExactIf(distinct_id, event = '$pageview' AND (position(lower(properties['$current_url']), 'utm_source=chatgpt') > 0 OR lower(referring_domain) LIKE '%chatgpt%' OR lower(referring_domain) LIKE '%perplexity%' OR lower(referring_domain) LIKE '%claude%' OR lower(referring_domain) LIKE '%gemini%')) AS from_ai,
  uniqExactIf(distinct_id, event = 'download_clicked') AS downloads,
  round(100.0 * downloads / greatest(visitors, 1), 1) AS conv_pct
FROM telemetry.events
WHERE event IN ('$pageview', 'download_clicked') AND ${SITE} AND timestamp > now() - INTERVAL ${days} DAY
  AND pathname IN ('/', '/arc/', '/cli/', '/benchmarks/', '/downloads/', '/vs/dia/', '/vs/helium/', '/guides/import-from-arc/', '/try/', '/press/')
GROUP BY pathname
ORDER BY visitors DESC`,
  },
  {
    title: `AI & search crawler hits (last ${days}d)`,
    headers: ["Bot", "Path", "Hits"],
    sql: `
SELECT properties['bot'] AS bot, pathname, count() AS hits
FROM telemetry.events
WHERE event = 'bot_crawl' AND timestamp > now() - INTERVAL ${days} DAY
GROUP BY bot, pathname
ORDER BY hits DESC
LIMIT 25`,
  },
];

const results = await Promise.all(queries.map((q) => clickhouse(q.sql)));
results.forEach((rows, i) => {
  console.log(`\n== ${queries[i].title}`);
  console.log(queries[i].headers.join("\t"));
  if (!rows.length) {
    console.log("(none yet)");
    return;
  }
  for (const row of rows) console.log(row.join("\t"));
});
