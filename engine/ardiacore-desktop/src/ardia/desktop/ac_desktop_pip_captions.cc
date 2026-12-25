#include "ardia/desktop/ac_desktop_pip_captions.h"

#include <optional>
#include <utility>

#include "ardia/desktop/ac_desktop_page_channel.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/strings/utf_string_conversions.h"
#include "base/unguessable_token.h"
#include "chrome/browser/ardia/ac_pip_captions.h"
#include "content/public/browser/web_contents.h"

namespace ardia::desktop {

namespace {

constexpr size_t kMaxMessageBytes = 8 * 1024;
constexpr size_t kMaxTextUnits = 1024;

std::optional<ardia_pip_captions::Weight> WeightNamed(
    const std::string* name) {
  using ardia_pip_captions::Weight;
  if (!name) {
    return std::nullopt;
  }
  if (*name == "regular") {
    return Weight::kRegular;
  }
  if (*name == "medium") {
    return Weight::kMedium;
  }
  if (*name == "bold") {
    return Weight::kBold;
  }
  return std::nullopt;
}

}

DesktopPipCaptions::DesktopPipCaptions(content::WebContents* contents)
    : content::WebContentsUserData<DesktopPipCaptions>(*contents) {}

DesktopPipCaptions::~DesktopPipCaptions() = default;

void DesktopPipCaptions::Follow(content::WebContents* contents,
                                bool in_picture) {
  if (in_picture && !contents->HasPictureInPictureDocument()) {
    CreateForWebContents(contents);
    FromWebContents(contents)->Watch();
  } else if (DesktopPipCaptions* captions = FromWebContents(contents)) {
    captions->Stop();
  }
}

void DesktopPipCaptions::Watch() {
  if (session_.empty()) {
    session_ = base::UnguessableToken::Create().ToString();
    Ask("watchPictureInPictureCaptions");
  }
}

void DesktopPipCaptions::Stop() {
  if (session_.empty()) {
    return;
  }
  Ask("stopPictureInPictureCaptions");
  session_.clear();
  frame_.clear();
  ardia_pip_captions::SetText(&GetWebContents(), std::u16string());
}

void DesktopPipCaptions::Ask(const char* action) {
  auto* channel = DesktopPageChannel::FromWebContents(&GetWebContents());
  const std::optional<std::string> json = base::WriteJson(
      base::DictValue().Set("action", action).Set("session", session_));
  if (channel && json) {
    channel->CallEveryFrame("media", *json);
  }
}

void DesktopPipCaptions::Receive(content::WebContents* contents,
                                 const std::string& frame,
                                 const std::string& json) {
  DesktopPipCaptions* captions = FromWebContents(contents);
  if (!captions || captions->session_.empty() ||
      json.size() > kMaxMessageBytes ||
      (!captions->frame_.empty() && captions->frame_ != frame)) {
    return;
  }
  const std::optional<base::DictValue> message =
      base::JSONReader::ReadDict(json, base::JSON_PARSE_RFC);
  const std::string* session = message ? message->FindString("session") : nullptr;
  const std::string* text = message ? message->FindString("text") : nullptr;
  if (!session || !text || *session != captions->session_) {
    return;
  }
  const std::u16string shown = base::UTF8ToUTF16(*text);
  if (shown.size() > kMaxTextUnits) {
    return;
  }
  captions->frame_ = shown.empty() ? std::string() : frame;
  ardia_pip_captions::SetText(contents, shown);
}

bool DesktopPipCaptions::SetStyle(const base::DictValue& args) {
  const std::optional<int> size = args.FindInt("size");
  const std::optional<int> opacity = args.FindInt("opacity");
  const std::optional<int> lines = args.FindInt("lines");
  const std::optional<ardia_pip_captions::Weight> weight =
      WeightNamed(args.FindString("weight"));
  const std::string* position = args.FindString("position");
  if (!size || !opacity || !lines || !weight || !position ||
      (*position != "top" && *position != "bottom")) {
    return false;
  }
  const ardia_pip_captions::Style style = {.size = *size,
                                           .opacity = *opacity,
                                           .weight = *weight,
                                           .top = *position == "top",
                                           .lines = *lines};
  if (!ardia_pip_captions::Allowed(style)) {
    return false;
  }
  ardia_pip_captions::SetStyle(style);
  return true;
}

WEB_CONTENTS_USER_DATA_KEY_IMPL(DesktopPipCaptions);

}
