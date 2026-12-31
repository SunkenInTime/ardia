SELECT
  app_version AS version,
  os,
  properties['display_refresh'] AS display_refresh,
  properties['interface_style'] AS interface_style,
  uniqExact(distinct_id) AS people,
  round(sum(toFloat64OrZero(properties['interval_s'])) / 3600) AS hours,
  sum(toFloat64OrZero(properties['frame_main_profile_swipe_fps_intervals'])) AS swipe_intervals,
  sum(toFloat64OrZero(properties['frame_main_profile_swipe_missed_refreshes'])) AS swipe_missed,
  round(100 * swipe_missed / nullIf(swipe_intervals + swipe_missed, 0), 2) AS swipe_miss_pct,
  sum(toFloat64OrNull(properties['idle_presents_with_transaction_stuck'])) AS idle_transactions_stuck,
  sum(toFloat64OrNull(properties['focus_change_burst'])) AS focus_change_bursts,
  round(quantileIf(0.5)(toFloat64OrZero(properties['session_save_p95_ms']), properties['session_save_p95_ms'] != ''), 1) AS session_save_p95_ms,
  max(toFloat64OrZero(properties['session_save_max_ms'])) AS session_save_max_ms,
  round(quantileIf(0.5)(toFloat64OrZero(properties['engine_reply_p95_ms']), properties['engine_reply_p95_ms'] != ''), 1) AS engine_reply_p95_ms,
  max(toFloat64OrZero(properties['engine_reply_max_ms'])) AS engine_reply_max_ms,
  round(60 * sum(toFloat64OrZero(properties['control_handler_count'])) / nullIf(sum(toFloat64OrZero(properties['interval_s'])), 0), 1) AS control_calls_per_minute,
  sum(toFloat64OrNull(properties['stall_culprit_focus_change_burst'])) AS stalls_focus_change_burst,
  sum(toFloat64OrNull(properties['stall_culprit_frame_present'])) AS stalls_frame_present,
  sum(toFloat64OrNull(properties['stall_culprit_session_save'])) AS stalls_session_save,
  sum(toFloat64OrNull(properties['stall_culprit_engine_reply'])) AS stalls_engine_reply,
  sum(toFloat64OrNull(properties['stall_culprit_control_handler'])) AS stalls_control_handler,
  sum(toFloat64OrNull(properties['stall_culprit_ipc_wait'])) AS stalls_ipc_wait,
  sum(toFloat64OrNull(properties['stall_culprit_os_event_loop'])) AS stalls_os_event_loop,
  sum(toFloat64OrNull(properties['stall_culprit_other_work'])) AS stalls_other_work
FROM telemetry.events
WHERE event = 'perf_gpui' AND timestamp >= now() - INTERVAL 7 DAY
GROUP BY version, os, display_refresh, interface_style
ORDER BY people DESC
