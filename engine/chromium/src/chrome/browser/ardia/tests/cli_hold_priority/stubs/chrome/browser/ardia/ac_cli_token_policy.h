#pragma once
#include "content/public/browser/web_contents.h"

namespace ardia {
inline content::DevToolsAgentHostClient* g_token_client = nullptr;
inline bool IsTokenClient(content::DevToolsAgentHostClient* client) { return client == g_token_client; }
}
