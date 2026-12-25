#ifndef ARDIA_DESKTOP_AC_DESKTOP_PAGE_IN_USE_H_
#define ARDIA_DESKTOP_AC_DESKTOP_PAGE_IN_USE_H_

namespace content {
class WebContents;
}

namespace ardia::desktop {

bool PageAnswersForm(content::WebContents* contents);
bool PageRunsDownload(content::WebContents* contents);

}

#endif
