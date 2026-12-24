#ifndef ARDIA_WIN_PAGE_KEYBOARD_H_
#define ARDIA_WIN_PAGE_KEYBOARD_H_

namespace content {
class WebContents;
}

namespace ardia_win {

bool GivePageFocusNothingHas(content::WebContents* contents);
bool TellPageItHasTheKeyboard(content::WebContents* contents);

}

#endif
