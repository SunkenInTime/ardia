#ifndef ARDIA_DESKTOP_AC_DESKTOP_PAGE_CHANNEL_H_
#define ARDIA_DESKTOP_AC_DESKTOP_PAGE_CHANNEL_H_

#include <cstdint>
#include <string>
#include <string_view>

#include "ardia/desktop/ac_desktop_page_policy.h"
#include "ardia/desktop/mojom/page.mojom.h"
#include "content/public/browser/document_user_data.h"
#include "content/public/browser/render_frame_host_receiver_set.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"
#include "mojo/public/cpp/bindings/pending_associated_receiver.h"

namespace blink {
class AssociatedInterfaceRegistry;
}

namespace ardia::desktop {

class DesktopPageDocument
    : public content::DocumentUserData<DesktopPageDocument> {
 public:
  ~DesktopPageDocument() override;

  desktop_page::MessageBudget budget;
  const std::string id;

 private:
  explicit DesktopPageDocument(content::RenderFrameHost* frame);
  friend class content::DocumentUserData<DesktopPageDocument>;
  DOCUMENT_USER_DATA_KEY_DECL();
};

class DesktopPageChannel
    : public content::WebContentsObserver,
      public content::WebContentsUserData<DesktopPageChannel>,
      public desktop_page::mojom::PageHost {
 public:
  ~DesktopPageChannel() override;

  static void RegisterBinder(content::RenderFrameHost& frame,
                             blink::AssociatedInterfaceRegistry& registry);
  static bool SetPageScript(std::string_view script);
  static std::string FrameId(content::RenderFrameHost* frame);

  bool CallPage(const std::string& kind, const std::string& json);
  bool CallFrame(std::string_view frame_id,
                 const std::string& kind,
                 const std::string& json);
  void CallEveryFrame(const std::string& kind, const std::string& json);
  bool GrantUserActivation(std::string_view frame_id);
  void DeliverHeld();

  void Post(const std::string& kind, const std::string& json) override;
  void NotePageScript(const blink::DocumentToken& document,
                      int32_t script_id) override;

  void ReadyToCommitNavigation(content::NavigationHandle* navigation) override;
  void ForgetDocument(std::string_view frame_id);

 private:
  friend class content::WebContentsUserData<DesktopPageChannel>;
  explicit DesktopPageChannel(content::WebContents* contents);

  static void Bind(
      content::RenderFrameHost* frame,
      mojo::PendingAssociatedReceiver<desktop_page::mojom::PageHost> receiver);

  desktop_page::FrameFacts FactsOf(content::RenderFrameHost* frame);
  content::RenderFrameHost* FindFrame(std::string_view frame_id);
  bool Call(content::RenderFrameHost* frame,
            const std::string& kind,
            const std::string& json);
  bool Deliver(content::RenderFrameHost& frame,
               const std::string& kind,
               const std::string& json);

  content::RenderFrameHostReceiverSet<desktop_page::mojom::PageHost>
      receivers_;
  desktop_page::HeldMessages held_;
  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

}

#endif
