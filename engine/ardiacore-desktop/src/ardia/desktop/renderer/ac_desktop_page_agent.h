#ifndef ARDIA_DESKTOP_RENDERER_AC_DESKTOP_PAGE_AGENT_H_
#define ARDIA_DESKTOP_RENDERER_AC_DESKTOP_PAGE_AGENT_H_

namespace blink {
class WebLocalFrame;
}

namespace content {
class RenderFrame;
}

namespace ardia {

bool HasDesktopPageScript();
void CreateDesktopPageAgent(content::RenderFrame* frame,
                            void (*configure_world)());
void RunDesktopPageAgentAtDocumentStart(content::RenderFrame* frame);
void WakeDesktopPageAgent(blink::WebLocalFrame* subframe);

}

#endif
