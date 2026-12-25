#ifndef ARDIA_DESKTOP_AC_DESKTOP_PIP_CAPTIONS_H_
#define ARDIA_DESKTOP_AC_DESKTOP_PIP_CAPTIONS_H_

#include <string>

#include "base/values.h"
#include "content/public/browser/web_contents_user_data.h"

namespace content {
class WebContents;
}

namespace ardia::desktop {

inline constexpr char kPipCaptionsMessage[] = "pipCaptions";

class DesktopPipCaptions
    : public content::WebContentsUserData<DesktopPipCaptions> {
 public:
  ~DesktopPipCaptions() override;

  static void Follow(content::WebContents* contents, bool in_picture);
  static void Receive(content::WebContents* contents,
                      const std::string& frame,
                      const std::string& json);
  static bool SetStyle(const base::DictValue& args);

 private:
  friend class content::WebContentsUserData<DesktopPipCaptions>;
  explicit DesktopPipCaptions(content::WebContents* contents);

  void Watch();
  void Stop();
  void Ask(const char* action);

  std::string session_;
  std::string frame_;
  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

}

#endif
