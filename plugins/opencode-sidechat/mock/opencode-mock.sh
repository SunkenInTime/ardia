#!/bin/sh
tail -f /dev/null &
echo "$$" > "$(dirname "$0")/mock.pid"
printf '%s\n' '{"type":"step_start","part":{"type":"step-start"}}'
printf '%s\n' '{"type":"text","part":{"type":"text","text":"Hello from "}}'
printf '%s\n' '{"type":"tool_use","part":{"type":"tool","tool":"read","state":{"status":"completed","title":"README.md"}}}'
printf '%s\n' '{"type":"text","part":{"type":"text","text":"the **mock** runner."}}'
printf '%s\n' '{"type":"step_finish","part":{"type":"step-finish"}}'
wait
