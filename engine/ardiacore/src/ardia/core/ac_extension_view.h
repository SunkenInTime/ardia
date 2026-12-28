#ifndef ARDIA_CORE_AC_EXTENSION_VIEW_H_
#define ARDIA_CORE_AC_EXTENSION_VIEW_H_

class Browser;
class GURL;

namespace content {
class WebContents;
}

namespace gfx {
class Size;
}

namespace ardiacore {

enum class ExtensionViewKind { kPopup, kSidePanel };

content::WebContents* OpenExtensionView(Browser* browser,
                                        const GURL& url,
                                        ExtensionViewKind kind,
                                        int request);

bool CloseExtensionView(content::WebContents* contents);

void CloseAllExtensionViews();

gfx::Size ExtensionPopupPreferredSize(content::WebContents* contents);

void SetExtensionPopupMaxHeight(content::WebContents* contents, int height);

void InstallActionPopupHook();

}

#endif
