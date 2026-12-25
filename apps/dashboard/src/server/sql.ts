import {
  APP_LIBS,
  APP_SOURCES,
  DAILY_LIB,
  HISTORY_SOURCE,
  PRODUCTION_HOSTS,
  SITE_EVENTS,
  SITE_LIBS,
  SITE_SOURCES,
  visitorOnSql,
  type SiteEvent,
} from "../../../site/src/data/telemetry.ts";
import type { Window } from "../lib/range";

const TYPED_COLUMNS: Record<string, string> = {
  $lib: "lib",
  $host: "host",
  $os: "os",
  $device_type: "device_type",
  $browser: "browser",
  $app_version: "app_version",
  version: "version",
  $pathname: "pathname",
  $referring_domain: "referring_domain",
  $geoip_country_code: "country",
};

const OTEL_TYPED_COLUMNS: Record<string, string> = {
  $lib: "Lib",
  $host: "Host",
  $os: "Os",
  $device_type: "DeviceType",
  $browser: "Browser",
  $app_version: "AppVersion",
  version: "Version",
  $pathname: "Pathname",
  $referring_domain: "ReferringDomain",
  $geoip_country_code: "Country",
};

export const POSTHOG_CUTOFF_MS = Date.UTC(2026, 9, 1);

export const prop = (key: string) => TYPED_COLUMNS[key] ?? `properties['${key}']`;
export const otelProp = (key: string) => OTEL_TYPED_COLUMNS[key] ?? `LogAttributes['${key}']`;

const sqlList = (values: readonly string[]) => values.map((v) => `'${v}'`).join(", ");

export const SITE = `(source IN (${sqlList([...SITE_SOURCES, HISTORY_SOURCE])}) AND ${prop("$lib")} IN (${sqlList(SITE_LIBS)}) AND ${prop("$host")} IN (${sqlList(PRODUCTION_HOSTS)}))`;
export const APP_SOURCE = `(source IN (${sqlList([...APP_SOURCES, HISTORY_SOURCE])}) AND ${prop("$lib")} IN (${sqlList(APP_LIBS)}))`;
export const OTEL_VALID = `(Event != '' AND ServiceName NOT IN ('ardia-selftest', 'netnyahoo-selftest') AND ServiceVersion != '0.0.0-selftest')`;
export const OTEL_SITE = `(ServiceName IN (${sqlList([...SITE_SOURCES, HISTORY_SOURCE])}) AND Lib IN (${sqlList(SITE_LIBS)}) AND Host IN (${sqlList(PRODUCTION_HOSTS)}) AND ServiceVersion != '0.0.0-selftest')`;
export const OTEL_APP_SOURCE = `(ServiceName IN (${sqlList([...APP_SOURCES, HISTORY_SOURCE])}) AND Lib IN (${sqlList(APP_LIBS)}) AND ServiceVersion != '0.0.0-selftest')`;
export const OTEL_MAC = `(${visitorOnSql("mac", otelProp)})`;
export const OTEL_PHONE = `(${visitorOnSql("phone", otelProp)})`;

export const APP_EVENTS = [
  "app_launched",
  "app_session_ended",
  "app_updated",
  "autofill_toggle_kept",
  "calendar_connect",
  "command_bar_opened",
  "extension_installed",
  "page_process_gone",
  "perf_journeys",
  "perf_launch",
  "perf_memory",
  "perf_omnibox",
  "profile_switched",
  "settings_section_opened",
  "sharing_turned_on",
  "split_view_opened",
  "suggestion_chosen",
  "sync_toggled",
  "tab_presses",
  "translate_finished",
  "translate_used",
  "usage_counts",
];
export const APP_EVENTS_SQL = sqlList(APP_EVENTS);
export const APP = `(event IN (${APP_EVENTS_SQL}) AND ${APP_SOURCE})`;
export const OTEL_APP = `(Event IN (${APP_EVENTS_SQL}) AND ${OTEL_APP_SOURCE})`;
export const PHONE_APP_SOURCES = ["ardia-phone"];
export const PHONE_APP_LIBS = ["ardia-phone-telemetry"];
export const PHONE_APP_SOURCE = `(source IN (${sqlList(PHONE_APP_SOURCES)}) AND ${prop("$lib")} IN (${sqlList(PHONE_APP_LIBS)}))`;
export const MAC = `(${visitorOnSql("mac", prop)})`;
export const PHONE = `(${visitorOnSql("phone", prop)})`;
export const ARDIA_VERSION = `match(${prop("version")}, '^0\\\\.[0-9]+\\\\.[0-9]+(-nightly\\\\.[0-9]+)?$')`;
export const OTEL_ARDIA_VERSION = `match(Version, '^0\\\\.[0-9]+\\\\.[0-9]+(-nightly\\\\.[0-9]+)?$')`;
export const NIGHTLY = `position(${prop("version")}, '-nightly') > 0`;
export const FIRST = `properties['first'] = 'true'`;
export const OTEL_FIRST = `LogAttributes['first'] = 'true'`;

export const at = (ms: number) => `toDateTime64(${(ms / 1000).toFixed(3)}, 3, 'UTC')`;

export const since = (ms: number) => `(timestamp >= ${at(ms)} AND timestamp <= now() + INTERVAL 5 MINUTE)`;

const OTEL_LOG_COLUMNS =
  "Timestamp, Event, Uuid, DistinctId, SessionId, ServiceName, ServiceVersion, LogAttributes, Lib, Host, Os, DeviceType, Browser, AppVersion, Version, Pathname, ReferringDomain, Country";

const POSTHOG_AS_OTEL_LOGS = `CAST(timestamp, 'DateTime64(9)') AS Timestamp, event AS Event, uuid AS Uuid, distinct_id AS DistinctId, session_id AS SessionId, CAST('${HISTORY_SOURCE}', 'LowCardinality(String)') AS ServiceName, CAST('', 'LowCardinality(String)') AS ServiceVersion, CAST(properties, 'Map(LowCardinality(String), String)') AS LogAttributes, lib AS Lib, host AS Host, os AS Os, device_type AS DeviceType, browser AS Browser, app_version AS AppVersion, version AS Version, pathname AS Pathname, referring_domain AS ReferringDomain, country AS Country`;

export const otelLogs = (startMs: number, options: { final?: boolean; alias?: string } = {}) => {
  const final = options.final === false ? "" : " FINAL";
  const aliased = options.alias ? ` AS ${options.alias}` : "";
  if (startMs >= POSTHOG_CUTOFF_MS) return `telemetry.otel_logs${aliased}${final}`;
  return `(SELECT ${OTEL_LOG_COLUMNS} FROM telemetry.otel_logs${final} UNION ALL SELECT ${POSTHOG_AS_OTEL_LOGS} FROM telemetry.posthog_events)${aliased}`;
};

export const otelDateSpan = (startMs: number) => {
  const isoDay = new Date(startMs).toISOString().slice(0, 10);
  return `(toDate(Timestamp) >= toDate('${isoDay}') AND toDate(Timestamp) <= today() AND Timestamp >= ${at(startMs)} AND Timestamp <= now() + INTERVAL 5 MINUTE)`;
};

export const otelRecentDays = (days: number) =>
  `(toDate(Timestamp) >= today() - ${Math.max(1, Math.floor(days))} AND toDate(Timestamp) <= today() AND Timestamp >= now() - INTERVAL ${Math.max(1, Math.floor(days))} DAY AND Timestamp <= now() + INTERVAL 5 MINUTE)`;

export const fastEventsFrom = (startMs: number) => {
  if (startMs < POSTHOG_CUTOFF_MS) return "telemetry.events";
  const isoDay = new Date(startMs).toISOString().slice(0, 10);
  return `(SELECT Uuid AS uuid, Event AS event, DistinctId AS distinct_id, SessionId AS session_id, Timestamp AS timestamp, LogAttributes AS properties, toString(ServiceName) AS source, toString(ServiceVersion) AS source_version, Lib AS lib, Host AS host, Os AS os, DeviceType AS device_type, Browser AS browser, AppVersion AS app_version, Version AS version, Pathname AS pathname, ReferringDomain AS referring_domain, Country AS country FROM telemetry.otel_logs FINAL WHERE ${OTEL_VALID} AND toDate(Timestamp) >= toDate('${isoDay}') AND toDate(Timestamp) <= today() AND Timestamp <= now() + INTERVAL 5 MINUTE)`;
};

export const compareStart = (w: Window) => w.prevStart ?? w.start;
export const isCurrent = (w: Window) => `(timestamp >= ${at(w.start)})`;
export const otelIsCurrent = (w: Window) => `(Timestamp >= ${at(w.start)})`;
export const isPrevious = (w: Window) =>
  w.prevStart === null ? "0" : `(timestamp >= ${at(w.prevStart)} AND timestamp < ${at(w.start)})`;
export const otelIsPrevious = (w: Window) =>
  w.prevStart === null ? "0" : `(Timestamp >= ${at(w.prevStart)} AND Timestamp < ${at(w.start)})`;

export const bucket = (w: Pick<Window, "step" | "zone">) =>
  `toUnixTimestamp(${w.step === "hour" ? "toStartOfHour" : "toStartOfDay"}(timestamp, '${w.zone}')) * 1000`;

export const otelBucket = (w: Pick<Window, "step" | "zone">) =>
  `toUnixTimestamp(${w.step === "hour" ? "toStartOfHour" : "toStartOfDay"}(Timestamp, '${w.zone}')) * 1000`;

export const otelDayBucket = "toUnixTimestamp(toStartOfDay(Timestamp, 'UTC')) * 1000";

export const DAILY = `(event = 'daily_active' AND source = '${APP_SOURCES[0]}' AND ${prop("$lib")} = '${DAILY_LIB}' AND properties['$environment'] = 'production')`;
export const OTEL_DAILY = `(Event = 'daily_active' AND ServiceName = '${APP_SOURCES[0]}' AND Lib = '${DAILY_LIB}' AND LogAttributes['$environment'] = 'production' AND ServiceVersion != '0.0.0-selftest')`;
export const ACTIVITY_EVENTS = "'app_launched', 'perf_memory', 'usage_counts'";

const NOT_A_CLICK: readonly SiteEvent[] = ["section_viewed", "mac_link_visit", "non_mac_visit"];
export const CLICK_SITE_EVENTS = sqlList(SITE_EVENTS.filter((e) => !NOT_A_CLICK.includes(e)));
