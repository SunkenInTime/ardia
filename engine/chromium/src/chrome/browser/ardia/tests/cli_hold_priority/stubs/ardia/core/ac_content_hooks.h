#pragma once
#include "content/public/browser/web_contents.h"

inline void (*g_ardia_devtools_session_attached)(content::DevToolsAgentHostClient*, content::DevToolsAgentHost*, const void*) = nullptr;
inline void (*g_ardia_devtools_session_detached)(const void*) = nullptr;
