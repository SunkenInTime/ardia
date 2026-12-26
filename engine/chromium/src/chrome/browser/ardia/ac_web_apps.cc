// Copyright 2026 Ardia. Apache-2.0.

#include <optional>
#include <string>
#include <utility>

#include "base/functional/bind.h"
#include "base/location.h"
#include "base/memory/weak_ptr.h"
#include "base/values.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/web_applications/web_app_command_scheduler.h"
#include "chrome/browser/web_applications/web_app_filter.h"
#include "chrome/browser/web_applications/web_app_provider.h"
#include "chrome/browser/web_applications/web_app_registrar.h"
#include "components/services/app_service/public/cpp/app_launch_util.h"
#include "content/public/browser/browser_thread.h"
#include "content/public/browser/web_contents.h"
#include "url/gurl.h"

namespace {

void Launched(ardia::Reply reply,
              base::WeakPtr<BrowserWindowInterface> window,
              base::WeakPtr<content::WebContents> contents,
              apps::LaunchContainer container) {
  CHECK(content::BrowserThread::CurrentlyOn(content::BrowserThread::UI));
  if (!contents) {
    std::move(reply).Error("the app didn't open");
    return;
  }
  std::move(reply).Send(
      base::DictValue().Set("container", static_cast<int>(container)));
}

void AnswerAppForLink(base::WeakPtr<web_app::WebAppProvider> provider,
                      GURL target,
                      ardia::Reply reply) {
  if (!provider) {
    return std::move(reply).Error("the profile closed");
  }
  const web_app::WebAppRegistrar& registrar = provider->registrar_unsafe();
  const std::optional<webapps::AppId> app_id =
      target.SchemeIsHTTPOrHTTPS()
          ? registrar.FindBestAppWithUrlInScope(
                target, web_app::WebAppFilter::OpensInDedicatedWindow())
          : std::nullopt;
  base::DictValue answer;
  answer.Set("app",
             app_id ? base::Value(base::DictValue()
                                      .Set("id", *app_id)
                                      .Set("name",
                                           registrar.GetAppShortName(*app_id)))
                    : base::Value());
  std::move(reply).Send(std::move(answer));
}

}

AC_PROFILE_CALL(ac_web_apps_launch) {
  const std::string app_id = call.String("appId");
  const std::string url = call.String("url");
  if (app_id.empty() || url.empty()) {
    return call.TakeReply().Error("appId and url required");
  }
  const GURL target(url);
  if (!target.is_valid()) {
    return call.TakeReply().Error("url isn't valid");
  }
  web_app::WebAppProvider* provider =
      web_app::WebAppProvider::GetForWebApps(call.profile());
  if (!provider) {
    return call.TakeReply().Error("web apps aren't ready");
  }
  provider->scheduler().LaunchApp(
      app_id, target,
      base::BindOnce(&Launched, call.TakeReply()),
      apps::LaunchSource::kFromLink);
}

AC_PROFILE_CALL(ac_web_apps_for_link) {
  const GURL target(call.String("url"));
  web_app::WebAppProvider* provider =
      web_app::WebAppProvider::GetForWebApps(call.profile());
  if (!provider) {
    return call.TakeReply().Error("this profile has no web apps");
  }
  if (!provider->is_registry_ready()) {
    provider->on_registry_ready().Post(
        FROM_HERE,
        base::BindOnce(&AnswerAppForLink, provider->AsWeakPtr(), target,
                       call.TakeReply()));
    return;
  }
  AnswerAppForLink(provider->AsWeakPtr(), target, call.TakeReply());
}
