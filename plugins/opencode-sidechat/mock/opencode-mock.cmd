@echo off
echo {"type":"text","part":{"type":"text","text":"Hello from "}}
echo {"type":"tool_use","part":{"type":"tool","tool":"read","state":{"status":"completed","title":"README.md"}}}
echo {"type":"text","part":{"type":"text","text":"the **mock** runner."}}
echo {"type":"step_finish","part":{"type":"step-finish"}}
ping -n 60 127.0.0.1 > NUL
