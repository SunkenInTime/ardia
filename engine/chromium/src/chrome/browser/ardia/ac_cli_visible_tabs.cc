// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_cli_visible_tabs.h"

#include <cstdint>
#include <string>
#include <unordered_map>
#include <utility>

#include "ardia/core/ac_content_hooks.h"
#include "ardia/core/ac_launch_switches.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/location.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "chrome/browser/ardia/ac_cli_hold_priority.h"
#include "chrome/browser/ardia/ac_cli_kept_frames.h"
#include "chrome/browser/ardia/ac_cli_token_policy.h"
#include "content/public/browser/browser_task_traits.h"
#include "content/public/browser/browser_thread.h"
#include "content/public/browser/devtools_agent_host.h"
#include "content/public/browser/devtools_agent_host_client.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_user_data.h"
#include "ui/gfx/geometry/size.h"

namespace ardia {

namespace {

constexpr char kRemoteDebuggerClient[] = "RemoteDebugger";
constexpr char kPortClientsKeepTabsVisible[] = "cdpTabsVisible";
constexpr bool kStayHidden = false;
constexpr bool kStayAwake = false;
constexpr bool kIsActivity = false;

class OwnVisibleHolds : public content::WebContentsUserData<OwnVisibleHolds> {
 public:
  OwnVisibleHolds(const OwnVisibleHolds&) = delete;
  OwnVisibleHolds& operator=(const OwnVisibleHolds&) = delete;
  ~OwnVisibleHolds() override = default;

  int count() const { return count_; }
  bool Add() { return ++count_ == 1; }
  bool Drop() {
    if (count_ == 0) {
      return false;
    }
    return --count_ == 0;
  }

 private:
  friend class content::WebContentsUserData<OwnVisibleHolds>;
  explicit OwnVisibleHolds(content::WebContents* contents)
      : content::WebContentsUserData<OwnVisibleHolds>(*contents) {}

  int count_ = 0;
  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(OwnVisibleHolds);

void (*g_hold_observer)(content::WebContents* contents, bool held) = nullptr;

void DropOwnHold(base::WeakPtr<content::WebContents> contents,
                 base::ScopedClosureRunner capture) {
  OwnVisibleHolds* holds =
      contents ? OwnVisibleHolds::FromWebContents(contents.get()) : nullptr;
  const bool released = holds && holds->Drop();
  if (released) {
    KeepHeldTabFrames(contents.get(), false);
    SetHeldTabPriority(contents.get(), false);
  }
  capture.RunAndReset();
  if (released && g_hold_observer && contents && !contents.get()->IsBeingDestroyed()) {
    g_hold_observer(contents.get(), false);
  }
}

int OwnVisibleCaptureCount(content::WebContents* contents) {
  OwnVisibleHolds* holds =
      contents ? OwnVisibleHolds::FromWebContents(contents) : nullptr;
  return holds ? holds->count() : 0;
}

struct VisibleHold {
  uint64_t id = 0;
  base::WeakPtr<content::WebContents> contents;
  base::ScopedClosureRunner capture;
};

std::unordered_map<const void*, VisibleHold>& Holds() {
  static base::NoDestructor<std::unordered_map<const void*, VisibleHold>> holds;
  return *holds;
}

std::unordered_map<uint64_t, const void*>& HoldSessions() {
  static base::NoDestructor<std::unordered_map<uint64_t, const void*>> sessions;
  return *sessions;
}

uint64_t NextHoldId() {
  static uint64_t last = 0;
  return ++last;
}

bool KeepsTabsVisible(content::DevToolsAgentHostClient* root_client) {
  if (!root_client ||
      root_client->GetTypeForMetrics() != kRemoteDebuggerClient) {
    return false;
  }
  return IsTokenClient(root_client) ||
         ardiacore::TestFlag(kPortClientsKeepTabsVisible);
}

bool IsTabTarget(content::DevToolsAgentHost* host) {
  const std::string type = host->GetType();
  return type == content::DevToolsAgentHost::kTypePage ||
         type == content::DevToolsAgentHost::kTypeFrame ||
         type == content::DevToolsAgentHost::kTypeTab;
}

void StartHold(uint64_t id) {
  auto id_it = HoldSessions().find(id);
  if (id_it == HoldSessions().end()) {
    return;
  }
  const void* session = id_it->second;
  HoldSessions().erase(id_it);
  auto it = Holds().find(session);
  if (it == Holds().end() || it->second.id != id) {
    return;
  }
  content::WebContents* contents = it->second.contents.get();
  if (!contents || contents->IsBeingDestroyed()) {
    Holds().erase(it);
    return;
  }
  base::ScopedClosureRunner capture = KeepTabVisible(contents);
  it = Holds().find(session);
  if (it != Holds().end() && it->second.id == id) {
    it->second.capture = std::move(capture);
  }
}

void SessionAttached(content::DevToolsAgentHostClient* root_client,
                     content::DevToolsAgentHost* host,
                     const void* session) {
  if (!session || !host || !IsTabTarget(host) ||
      !KeepsTabsVisible(root_client)) {
    return;
  }
  content::WebContents* contents = host->GetWebContents();
  if (!contents || contents->IsBeingDestroyed()) {
    return;
  }
  if (auto existing = Holds().find(session); existing != Holds().end()) {
    HoldSessions().erase(existing->second.id);
  }
  const uint64_t id = NextHoldId();
  Holds().insert_or_assign(
      session, VisibleHold{id, contents->GetWeakPtr(), {}});
  HoldSessions().insert_or_assign(id, session);
  content::GetUIThreadTaskRunner({})->PostTask(
      FROM_HERE, base::BindOnce(&StartHold, id));
}

void SessionDetached(const void* session) {
  auto node = Holds().extract(session);
  if (node.empty()) {
    return;
  }
  HoldSessions().erase(node.mapped().id);
  if (!node.mapped().capture) {
    return;
  }
  content::GetUIThreadTaskRunner({})->PostTask(
      FROM_HERE,
      base::DoNothingWithBoundArgs(std::move(node.mapped().capture)));
}

}

base::ScopedClosureRunner KeepTabVisible(content::WebContents* contents) {
  if (!contents) {
    return {};
  }
  OwnVisibleHolds::CreateForWebContents(contents);
  const bool acquired = OwnVisibleHolds::FromWebContents(contents)->Add();
  if (acquired) {
    KeepHeldTabFrames(contents, true);
    SetHeldTabPriority(contents, true);
  }
  base::WeakPtr<content::WebContents> weak = contents->GetWeakPtr();
  base::ScopedClosureRunner capture = contents->IncrementCapturerCount(
      gfx::Size(), kStayHidden, kStayAwake, kIsActivity);
  if (acquired && g_hold_observer && weak && !weak.get()->IsBeingDestroyed()) {
    g_hold_observer(weak.get(), true);
  }
  return base::ScopedClosureRunner(
      base::BindOnce(&DropOwnHold, std::move(weak), std::move(capture)));
}

bool HasOwnVisibleCapture(content::WebContents* contents) {
  return OwnVisibleCaptureCount(contents) > 0;
}

void SetCliVisibleHoldObserver(
    void (*observer)(content::WebContents* contents, bool held)) {
  g_hold_observer = observer;
}

void InstallCliVisibleTabs() {
  g_ardia_devtools_session_attached = &SessionAttached;
  g_ardia_devtools_session_detached = &SessionDetached;
  content::g_ardia_own_visible_capture_count = &OwnVisibleCaptureCount;
}

}
