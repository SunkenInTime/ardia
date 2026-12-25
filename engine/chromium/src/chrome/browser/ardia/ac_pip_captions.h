#ifndef CHROME_BROWSER_ARDIA_AC_PIP_CAPTIONS_H_
#define CHROME_BROWSER_ARDIA_AC_PIP_CAPTIONS_H_

#include <memory>
#include <string>

#include "chrome/browser/ardia/ac_pip_caption_layout.h"

namespace content {
class WebContents;
}

namespace gfx {
class Size;
}

namespace views {
class View;
}

namespace ardia_pip_captions {

void SetStyle(const Style& style);
void SetText(content::WebContents* contents, const std::u16string& text);

}

std::unique_ptr<views::View> NewArdiaPipCaptions(
    content::WebContents* contents);
void PlaceArdiaPipCaptions(views::View* captions,
                           const gfx::Size& window,
                           bool controls_visible);

#endif
