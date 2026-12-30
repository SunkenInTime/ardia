#include "chrome/browser/ardia/ac_memory_mac.h"

#include "ardia/core/mojom/ardiacore.mojom.h"
#include "base/process/process.h"
#include "content/public/browser/render_process_host.h"
#include "ipc/ipc_channel_proxy.h"
#include "mojo/public/cpp/bindings/associated_remote.h"

namespace ardia {

void ReleaseUnusedMacRendererMemory() {
  for (auto it = content::RenderProcessHost::AllHostsIterator(); !it.IsAtEnd();
       it.Advance()) {
    auto* host = it.GetCurrentValue();
    if (!host->IsInitializedAndNotDead() || host->VisibleClientCount() ||
        host->GetPriority() != base::Process::Priority::kBestEffort) {
      continue;
    }
    if (IPC::ChannelProxy* channel = host->GetChannel()) {
      mojo::AssociatedRemote<ardiacore::mojom::ACRendererConfig> config;
      channel->GetRemoteAssociatedInterface(&config);
      config->ReleaseFreeDiscardableMemory();
    }
  }
}

}
