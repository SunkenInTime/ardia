#ifndef ARDIA_ANDROID_ARDIA_TAB_H_
#define ARDIA_ANDROID_ARDIA_TAB_H_

#include <memory>

#include "content/public/browser/web_contents_delegate.h"

namespace content {
class WebContents;
}

namespace ardia {

class ArdiaTab : public content::WebContentsDelegate {
 public:
  explicit ArdiaTab(std::unique_ptr<content::WebContents> web_contents);
  ArdiaTab(const ArdiaTab&) = delete;
  ArdiaTab& operator=(const ArdiaTab&) = delete;
  ~ArdiaTab() override;

  content::WebContents* web_contents() { return web_contents_.get(); }

  content::WebContents* AddNewContents(
      content::WebContents* source,
      std::unique_ptr<content::WebContents> new_contents,
      const GURL& target_url,
      WindowOpenDisposition disposition,
      const blink::mojom::WindowFeatures& window_features,
      bool user_gesture,
      bool* was_blocked) override;
  content::WebContents* OpenURLFromTab(
      content::WebContents* source,
      const content::OpenURLParams& params,
      base::OnceCallback<void(content::NavigationHandle&)>
          navigation_handle_callback) override;

 private:
  std::unique_ptr<content::WebContents> web_contents_;
};

}

#endif
