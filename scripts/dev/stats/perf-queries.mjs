import { RELEASE_VERSION } from "./queries.mjs";

export const NEW_SIGNAL = "resource|footprint|rss|culprit|pacing|hitch|compressed|swapped|wakeups|transaction|_mb$|_burst$|(^|_)hang";
export const NEW_SIGNAL_HOURS = 24;
const CAUSES = 3;
const CONTEXT = "^[$]|^(distinct_id|event|uuid|ingest_key|arch|watch_report)$";
const NONE = "CAST(NULL, 'Nullable(Float64)')";

const same = (name, value) => [name, value, value, value];
const STALLS = `(LogAttributes['main_stall_250_500ms'] + LogAttributes['main_stall_500ms_1s'] + LogAttributes['main_stall_1_2s']
  + LogAttributes['main_stall_2_5s'] + LogAttributes['main_stall_5_10s'] + LogAttributes['main_stall_over_10s'])`;
const HOURS = "(nullIf(LogAttributes['interval_s'], 0) / 3600)";
const MISSED = "LogAttributes['frame_main_missed_refreshes']";
const REFRESHES = "(LogAttributes['frame_main_fps_intervals'] + LogAttributes['frame_main_missed_refreshes'])";
const HZ = "LogAttributes['frame_main_target_hz']";
const DRAWN = "LogAttributes['frame_main_frames']";
const DROPPED = "LogAttributes['frame_main_dropped']";
const missed = (name, low, high) => {
  const at = (value) => `if(${HZ} >= ${low} AND ${HZ} < ${high}, ${value}, NULL)`;
  const share = at(`if(${REFRESHES} >= 600, 100 * ${MISSED} / ${REFRESHES}, NULL)`);
  return [name, share, share, share, at(`100 * ${MISSED}`), at(REFRESHES)];
};

export const EVENTS = {
  perf_gpui: [
    [...same("stalls", `${STALLS} / ${HOURS}`), STALLS, HOURS],
    same("longest_stall", "LogAttributes['main_stall_longest_ms']"),
    missed("missed_120", 100, 130),
    missed("missed_60", 50, 70),
    [...same("dropped", `if(${DRAWN} >= 600, 100 * ${DROPPED} / (${DRAWN} + ${DROPPED}), NULL)`), `100 * ${DROPPED}`, `${DRAWN} + ${DROPPED}`],
    ["input_to_frame", "LogAttributes['frame_main_input_to_frame_p50_ms']", "LogAttributes['frame_main_input_to_frame_p95_ms']", "LogAttributes['frame_main_input_to_frame_p99_ms']"],
    ["session_save", "LogAttributes['session_save_p50_ms']", "LogAttributes['session_save_p95_ms']", "LogAttributes['session_save_p99_ms']"],
    ["engine_reply", "LogAttributes['engine_reply_p50_ms']", "LogAttributes['engine_reply_p95_ms']", "LogAttributes['engine_reply_p99_ms']"],
  ],
  perf_memory: [
    same("total_mb", "LogAttributes['total_mb']"),
    same("browser_mb", "LogAttributes['browser_mb']"),
    same("gpu_mb", "LogAttributes['gpu_mb']"),
    same("renderers", "LogAttributes['renderer_processes']"),
    same("browser_cpu", "LogAttributes['browser_cpu_pct']"),
    same("wakeups", "LogAttributes['browser_wakeups_per_s']"),
  ],
  perf_launch: [same("launch_usable", "LogAttributes['usable_ms']")],
  perf_journeys: [
    ["navigation", "LogAttributes['j4_fcp_p50']", "LogAttributes['j4_fcp_p95']", "LogAttributes['j4_fcp_p95']"],
    ["tab_switch", "LogAttributes['j3_frame_p50']", "LogAttributes['j3_frame_p95']", "LogAttributes['j3_frame_p95']"],
  ],
};

const list = (values) => values.map((v) => `'${v}'`).join(", ");
const numbers = (sql) => sql.replace(/LogAttributes\['[^']+'\]/g, "toFloat64OrNull($&)");
const READ = [...JSON.stringify(EVENTS).matchAll(/LogAttributes\['([^']+)'\]/g)].map((m) => m[1]);

const scope = (sinceSec, versions) => {
  const bad = versions?.find((v) => !/^[\w.-]+$/.test(v));
  if (bad) throw new Error(`not a version: ${bad}`);
  return `ServiceName = 'ardia-app' AND Lib = 'ardia-telemetry' AND Timestamp >= toDateTime(${sinceSec}, 'UTC') AND Timestamp <= now()
  AND ${versions ? `AppVersion IN (${list(versions)})` : `match(AppVersion, '${RELEASE_VERSION}')`}`;
};

export const versionsQuery = (sinceSec) => `SELECT AppVersion, uniqExact(DistinctId) FROM telemetry.otel_logs
WHERE Event = 'perf_memory' AND ${scope(sinceSec)} GROUP BY AppVersion`;

export function metricsQuery(event, sinceSec, versions) {
  const tuples = EVENTS[event].map(([name, p50, p95, p99, top = NONE, bottom = NONE]) =>
    `('${name}', ${[p50, p95, p99, top, bottom].map((v) => `toFloat64(${numbers(v)})`).join(", ")})`);
  return `SELECT AppVersion, Os, m.1, uniqExactIf(DistinctId, isNotNull(m.3)), quantileExact(0.5)(m.2), quantileExact(0.95)(m.3), quantileExact(0.99)(m.4), sum(m.5) / sum(m.6)
FROM telemetry.otel_logs FINAL ARRAY JOIN [${tuples.join(",\n")}] AS m
WHERE Event = '${event}' AND ${scope(sinceSec, versions)} AND (isNotNull(m.3) OR isNotNull(m.5)) GROUP BY 1, 2, 3`;
}

export const causesQuery = (sinceSec, versions) => `SELECT AppVersion, Os,
  if(LogAttributes['cause'] != '', LogAttributes['cause'], if(LogAttributes['activity'] != '', LogAttributes['activity'], 'unknown')) AS cause,
  LogAttributes['wait'] AS waiting, count() AS freezes, round(100 * freezes / sum(freezes) OVER (PARTITION BY AppVersion, Os)) AS share
FROM telemetry.otel_logs FINAL WHERE Event = 'app_freeze' AND ${scope(sinceSec, versions)}
GROUP BY AppVersion, Os, cause, waiting ORDER BY freezes DESC LIMIT ${CAUSES} BY AppVersion, Os`;

export const newSignalsQuery = (sinceSec, versions) => `SELECT AppVersion, Os, concat(Event, '.', kv.1) AS signal,
  if(countIf(isNotNull(toFloat64OrNull(kv.2))) > 0, uniqExactIf(DistinctId, isNotNull(toFloat64OrNull(kv.2))), uniqExact(DistinctId)),
  quantileExact(0.5)(toFloat64OrNull(kv.2)), quantileExact(0.95)(toFloat64OrNull(kv.2)), quantileExact(0.99)(toFloat64OrNull(kv.2)), NULL
FROM telemetry.otel_logs FINAL ARRAY JOIN arrayFilter(x -> NOT match(x.1, '${CONTEXT}') AND x.1 NOT IN (${list(READ)})
  AND (match(Event, '${NEW_SIGNAL}') OR match(x.1, '${NEW_SIGNAL}')), CAST(LogAttributes, 'Array(Tuple(String, String))')) AS kv
WHERE (startsWith(Event, 'perf_') OR Event = 'app_freeze' OR match(Event, '${NEW_SIGNAL}')) AND ${scope(sinceSec, versions)} GROUP BY 1, 2, 3`;
