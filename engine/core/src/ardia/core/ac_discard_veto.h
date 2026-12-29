#ifndef ARDIA_CORE_AC_DISCARD_VETO_H_
#define ARDIA_CORE_AC_DISCARD_VETO_H_

#include <vector>

#include "base/time/time.h"

namespace content {
class NavigationHandle;
class WebContents;
}

namespace performance_manager {
class PageNode;
}

namespace ardiacore {

enum class DiscardVeto {
  kPostedDocument = 100,
  kBeforeUnload = 101,
  kDownload = 102,
  kCliHold = 103,
  kLiveWebRTC = 104,
  kLiveConnection = 106,
  kWebLock = 107,
  kIndexedDBLock = 108,
};

inline constexpr int kSleptPastSoftKeeps = 200;

std::vector<DiscardVeto> DiscardVetoesFor(
    content::WebContents* contents,
    const performance_manager::PageNode* page);

void NotePostedDocument(content::NavigationHandle* handle);

struct CliHold {
  content::WebContents* contents = nullptr;
  base::Time until;
  bool live = false;
};

std::vector<bool> SetCliHeldTabs(const std::vector<CliHold>& held);

int TakeCliHoldVetoes();

void InstallDiscardVeto();

class ScopedDiscardVetoBypass {
 public:
  ScopedDiscardVetoBypass();
  ScopedDiscardVetoBypass(const ScopedDiscardVetoBypass&) = delete;
  ScopedDiscardVetoBypass& operator=(const ScopedDiscardVetoBypass&) = delete;
  ~ScopedDiscardVetoBypass();

 private:
  bool was_bypassed_;
};

}

#endif
