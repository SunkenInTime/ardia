#include "ardia/linux/ac_linux_kept_awake.h"

#include <optional>

#include "ardia/desktop/ac_desktop_page_in_use.h"
#include "base/functional/function_ref.h"
#include "base/memory/weak_ptr.h"
#include "chrome/browser/ardia/ac_cli_visible_tabs.h"
#include "components/performance_manager/public/graph/frame_node.h"
#include "components/performance_manager/public/graph/page_node.h"
#include "components/performance_manager/public/performance_manager.h"
#include "content/public/browser/ardia_live_connection.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"

namespace ardiacore {

namespace {

using performance_manager::FrameNode;
using performance_manager::PerformanceManager;

bool HasLiveConnection(content::WebContents* contents) {
  bool live = false;
  contents->GetPrimaryMainFrame()->ForEachRenderFrameHost(
      [&live](content::RenderFrameHost* frame) {
        live = live || content::ArdiaFrameHasLiveConnection(frame);
      });
  return live;
}

void VisitFrames(const FrameNode* frame,
                 base::FunctionRef<void(const FrameNode*)> visit) {
  visit(frame);
  for (const FrameNode* child : frame->GetChildFrameNodes()) {
    VisitFrames(child, visit);
  }
}

struct PageUse {
  bool used = false;
  bool web_lock = false;
  bool indexed_db_lock = false;
};

std::optional<PageUse> PageUseOf(content::WebContents* contents) {
  if (!PerformanceManager::IsAvailable()) {
    return std::nullopt;
  }
  auto page = PerformanceManager::GetPrimaryPageNodeForWebContents(contents);
  if (!page) {
    return std::nullopt;
  }
  PageUse use;
  for (const FrameNode* main : page->GetMainFrameNodes()) {
    VisitFrames(main, [&use](const FrameNode* frame) {
      use.used = use.used || frame->HadUserActivation();
      use.web_lock = use.web_lock || frame->IsHoldingWebLock();
      use.indexed_db_lock =
          use.indexed_db_lock || frame->IsHoldingBlockingIndexedDBLock();
    });
  }
  return use;
}

bool KeepsPage(const performance_manager::PageNode* page) {
  if (page->UsesWebRTC()) {
    return true;
  }
  base::WeakPtr<content::WebContents> contents = page->GetWebContents();
  return contents && !LinuxTabKeptAwakeCodesNow(contents.get()).empty();
}

}

LinuxTabKeptAwake LinuxTabKeptAwakeNow(content::WebContents* contents) {
  if (!contents || contents->WasDiscarded()) {
    return {};
  }
  const std::optional<PageUse> use = PageUseOf(contents);
  return {
      .posted_document = ardia::desktop::PageAnswersForm(contents),
      .before_unload =
          contents->NeedToFireBeforeUnload() && (!use || use->used),
      .download = ardia::desktop::PageRunsDownload(contents),
      .cli_hold = ardia::HasOwnVisibleCapture(contents),
      .live_connection = HasLiveConnection(contents),
      .web_lock = use && use->web_lock,
      .indexed_db_lock = use && use->indexed_db_lock,
  };
}

std::vector<int> LinuxTabKeptAwakeCodesNow(content::WebContents* contents) {
  return LinuxKeptAwakeCodes(LinuxTabKeptAwakeNow(contents));
}

void AskBeforeLinuxDiscards() {
  performance_manager::policies::g_ardia_keeps_page = &KeepsPage;
  performance_manager::policies::g_ardia_memory_saver_keeps_page = &KeepsPage;
}

}
