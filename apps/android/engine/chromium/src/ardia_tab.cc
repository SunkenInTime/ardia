#include "ardia/android/ardia_tab.h"

#include <utility>

#include "ardia/android/ardia_browser_context.h"
#include "ardia/android/ardia_content_browser_client.h"
#include "base/android/jni_android.h"
#include "base/android/scoped_java_ref.h"
#include "base/check.h"
#include "base/time/time.h"
#include "content/public/browser/host_zoom_map.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/spare_render_process_host_manager.h"
#include "content/public/browser/web_contents.h"
#include "third_party/blink/public/common/page/page_zoom.h"
#include "ui/base/window_open_disposition.h"

#include "ardia/android/ardia_jni_headers/ArdiaTabManager_jni.h"

namespace ardia {

ArdiaTab::ArdiaTab(std::unique_ptr<content::WebContents> web_contents)
    : web_contents_(std::move(web_contents)) {
  web_contents_->SetDelegate(this);
}

ArdiaTab::~ArdiaTab() {
  if (web_contents_) {
    web_contents_->SetDelegate(nullptr);
    web_contents_.reset();
  }
}

content::WebContents* ArdiaTab::AddNewContents(
    content::WebContents* source,
    std::unique_ptr<content::WebContents> new_contents,
    const GURL& target_url,
    WindowOpenDisposition disposition,
    const blink::mojom::WindowFeatures& window_features,
    bool user_gesture,
    bool* was_blocked) {
  if (was_blocked) {
    *was_blocked = true;
  }
  return nullptr;
}

content::WebContents* ArdiaTab::OpenURLFromTab(
    content::WebContents* source,
    const content::OpenURLParams& params,
    base::OnceCallback<void(content::NavigationHandle&)>
        navigation_handle_callback) {
  if (params.disposition != ui::mojom::WindowOpenDisposition::kCurrentTab) {
    return nullptr;
  }
  base::WeakPtr<content::NavigationHandle> handle =
      source->GetController().LoadURLWithParams(
          content::NavigationController::LoadURLParams(params));
  if (navigation_handle_callback && handle) {
    std::move(navigation_handle_callback).Run(*handle);
  }
  return source;
}

static jlong JNI_ArdiaTabManager_CreateTab(JNIEnv* env, jboolean is_private) {
  auto* client = ArdiaContentBrowserClient::Get();
  auto* context = is_private ? client->GetOrCreateOffTheRecordBrowserContext()
                             : client->browser_context();
  CHECK(context);
  auto contents = content::WebContents::Create(
      content::WebContents::CreateParams(context));
  if (!is_private) {
    content::SpareRenderProcessHostManager::Get().WarmupSpare(context);
  }
  return reinterpret_cast<jlong>(new ArdiaTab(std::move(contents)));
}

static base::android::ScopedJavaLocalRef<jobject>
JNI_ArdiaTabManager_GetWebContents(JNIEnv* env, jlong native_tab) {
  auto* tab = reinterpret_cast<ArdiaTab*>(native_tab);
  return tab->web_contents()->GetJavaWebContents();
}

static void JNI_ArdiaTabManager_SetZoomFactor(JNIEnv* env,
                                              jlong native_tab,
                                              jdouble zoom_factor) {
  auto* tab = reinterpret_cast<ArdiaTab*>(native_tab);
  if (tab && tab->web_contents()) {
    content::HostZoomMap::SetZoomLevel(
        tab->web_contents(), blink::ZoomFactorToZoomLevel(zoom_factor));
  }
}

static void JNI_ArdiaTabManager_CloseTab(JNIEnv* env, jlong native_tab) {
  delete reinterpret_cast<ArdiaTab*>(native_tab);
}

static void JNI_ArdiaTabManager_ResetPrivateSession(JNIEnv* env) {
  if (auto* client = ArdiaContentBrowserClient::Get()) {
    client->ResetOffTheRecordBrowserContext();
  }
}

}

DEFINE_JNI(ArdiaTabManager)
