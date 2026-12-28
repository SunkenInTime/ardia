#include "ardia/desktop/ac_desktop_cast.h"

#include <map>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/single_thread_task_runner.h"
#include "base/values.h"
#include "chrome/browser/media/router/media_router_feature.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_observer.h"
#include "chrome/browser/ui/media_router/cast_dialog_controller.h"
#include "chrome/browser/ui/media_router/cast_dialog_model.h"
#include "chrome/browser/ui/media_router/media_cast_mode.h"
#include "chrome/browser/ui/media_router/media_router_ui.h"
#include "chrome/browser/ui/media_router/ui_media_sink.h"
#include "components/media_router/browser/media_router.h"
#include "components/media_router/browser/media_router_dialog_controller.h"
#include "components/media_router/browser/media_router_factory.h"
#include "components/media_router/browser/media_router_metrics.h"
#include "components/media_router/browser/media_routes_observer.h"
#include "components/media_router/common/media_route.h"
#include "content/public/browser/web_contents.h"

extern bool (*g_ardia_wants_cast_dialog)(content::WebContents* initiator);
extern bool (*g_ardia_cast_dialog)(
    content::WebContents* initiator,
    media_router::MediaRouterUI* ui,
    base::ScopedClosureRunner* fullscreen_blocker);

namespace ardia::desktop {

namespace {

struct Host {
  DesktopCastHolder holds;
  DesktopCastDialogDelivery dialog;
  DesktopCastRoutesDelivery routes;
  DesktopCastPreparation prepare;
};

Host& CastHost() {
  static base::NoDestructor<Host> host;
  return *host;
}

std::string KeyOf(content::WebContents* contents) {
  DesktopTabObserver* observer =
      contents ? DesktopTabObserver::FromWebContents(contents) : nullptr;
  return observer ? observer->key() : std::string();
}

const char* SinkState(media_router::UIMediaSinkState state) {
  switch (state) {
    case media_router::UIMediaSinkState::AVAILABLE:
      return "available";
    case media_router::UIMediaSinkState::CONNECTING:
      return "connecting";
    case media_router::UIMediaSinkState::CONNECTED:
      return "connected";
    case media_router::UIMediaSinkState::DISCONNECTING:
      return "disconnecting";
    case media_router::UIMediaSinkState::UNAVAILABLE:
      return "unavailable";
  }
  return "unavailable";
}

class CastDialog;

std::map<int, std::unique_ptr<CastDialog>>& Live() {
  static base::NoDestructor<std::map<int, std::unique_ptr<CastDialog>>> live;
  return *live;
}

class CastDialog : public media_router::CastDialogController::Observer {
 public:
  CastDialog(content::WebContents* initiator,
             media_router::MediaRouterUI* ui,
             base::ScopedClosureRunner fullscreen_blocker)
      : initiator_(initiator->GetWeakPtr()),
        ui_(ui->GetWeakPtr()),
        fullscreen_blocker_(std::move(fullscreen_blocker)) {
    static int last_id = 0;
    id_ = ++last_id;
  }
  CastDialog(const CastDialog&) = delete;
  CastDialog& operator=(const CastDialog&) = delete;
  ~CastDialog() override { Detach(); }

  int id() const { return id_; }

  void Start() {
    if (ui_) {
      ui_->AddObserver(this);
    }
    announced_ = true;
    Notify();
  }

  void StartCasting(const std::string& sink_id, int cast_mode) {
    if (ui_) {
      ui_->StartCasting(sink_id,
                        static_cast<media_router::MediaCastMode>(cast_mode));
    }
  }

  void StopCasting(const std::string& route_id) {
    if (ui_) {
      ui_->StopCasting(route_id);
    }
  }

  void Close() {
    if (!open_) {
      return;
    }
    if (initiator_) {
      media_router::MediaRouterDialogController::GetOrCreateForWebContents(
          initiator_.get())
          ->HideMediaRouterDialog();
    }
    if (open_) {
      Detach();
      Notify();
      Forget();
    }
  }

  void OnModelUpdated(const media_router::CastDialogModel& model) override {
    base::ListValue sinks;
    for (const media_router::UIMediaSink& sink : model.media_sinks()) {
      int modes = 0;
      for (media_router::MediaCastMode mode : sink.cast_modes) {
        modes |= static_cast<int>(mode);
      }
      base::DictValue row;
      row.Set("id", sink.id);
      row.Set("name", base::UTF16ToUTF8(sink.friendly_name));
      row.Set("status", base::UTF16ToUTF8(sink.GetStatusTextForDisplay()));
      row.Set("state", SinkState(sink.state));
      row.Set("icon", static_cast<int>(sink.icon_type));
      row.Set("modes", modes);
      row.Set("routeId",
              sink.route ? sink.route->media_route_id() : std::string());
      row.Set("issue", sink.issue ? sink.issue->info().title : std::string());
      sinks.Append(std::move(row));
    }
    header_ = base::UTF16ToUTF8(model.dialog_header());
    permission_rejected_ = model.is_permission_rejected();
    sinks_ = std::move(sinks);
    Notify();
  }

  void OnCastingStarted() override {
    casting_started_ = true;
    Notify();
  }

  void OnControllerDestroying() override {
    ui_.reset();
    Detach();
    Notify();
    Forget();
  }

 private:
  void Notify() {
    if (!announced_ || !initiator_ || !CastHost().dialog) {
      return;
    }
    base::DictValue dialog;
    dialog.Set("id", id_);
    dialog.Set("open", open_);
    dialog.Set("header", header_);
    dialog.Set("permissionRejected", permission_rejected_);
    dialog.Set("castingStarted", casting_started_);
    dialog.Set("sinks", sinks_.Clone());
    CastHost().dialog.Run(initiator_.get(), std::move(dialog));
  }

  void Detach() {
    if (ui_) {
      ui_->RemoveObserver(this);
      ui_.reset();
    }
    open_ = false;
    fullscreen_blocker_.RunAndReset();
  }

  void Forget() {
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce([](int id) { Live().erase(id); }, id_));
  }

  base::WeakPtr<content::WebContents> initiator_;
  base::WeakPtr<media_router::MediaRouterUI> ui_;
  base::ScopedClosureRunner fullscreen_blocker_;
  int id_ = 0;
  bool open_ = true;
  bool announced_ = false;
  bool casting_started_ = false;
  bool permission_rejected_ = false;
  std::string header_;
  base::ListValue sinks_;
};

CastDialog* Find(int id) {
  auto it = Live().find(id);
  return it == Live().end() ? nullptr : it->second.get();
}

class RoutesWatcher : public media_router::MediaRoutesObserver,
                      public ProfileObserver {
 public:
  RoutesWatcher(media_router::MediaRouter* router, Profile* profile)
      : media_router::MediaRoutesObserver(router), profile_(profile) {
    profile_observation_.Observe(profile);
  }

  void OnRoutesUpdated(
      const std::vector<media_router::MediaRoute>& routes) override {
    if (!CastHost().routes) {
      return;
    }
    base::ListValue list;
    for (const media_router::MediaRoute& route : routes) {
      base::DictValue row;
      row.Set("id", route.media_route_id());
      row.Set("sink", route.media_sink_id());
      row.Set("description", route.description());
      row.Set("source", route.media_source().id());
      list.Append(std::move(row));
    }
    CastHost().routes.Run(profile_, std::move(list));
  }

  void OnProfileWillBeDestroyed(Profile* profile) override;

  media_router::MediaRouter* media_router() const { return router(); }

 private:
  raw_ptr<Profile> profile_;
  base::ScopedObservation<Profile, ProfileObserver> profile_observation_{this};
};

std::map<Profile*, std::unique_ptr<RoutesWatcher>>& Watchers() {
  static base::NoDestructor<std::map<Profile*, std::unique_ptr<RoutesWatcher>>>
      watchers;
  return *watchers;
}

void RoutesWatcher::OnProfileWillBeDestroyed(Profile* profile) {
  profile_observation_.Reset();
  Watchers().erase(profile);
}

bool WantsCastDialog(content::WebContents* initiator) {
  return initiator && CastHost().holds && CastHost().holds.Run(initiator);
}

bool HandleCastDialog(content::WebContents* initiator,
                      media_router::MediaRouterUI* ui,
                      base::ScopedClosureRunner* fullscreen_blocker) {
  if (!ui || !fullscreen_blocker || !WantsCastDialog(initiator)) {
    return false;
  }
  auto dialog = std::make_unique<CastDialog>(initiator, ui,
                                             std::move(*fullscreen_blocker));
  const int id = dialog->id();
  Live()[id] = std::move(dialog);
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(
                     [](int id) {
                       if (CastDialog* dialog = Find(id)) {
                         dialog->Start();
                       }
                     },
                     id));
  WatchDesktopCastRoutes(
      Profile::FromBrowserContext(initiator->GetBrowserContext()));
  return true;
}

}

void InstallDesktopCastHost(DesktopCastHolder holds,
                            DesktopCastDialogDelivery dialog,
                            DesktopCastRoutesDelivery routes,
                            DesktopCastPreparation prepare) {
  CastHost() = {std::move(holds), std::move(dialog), std::move(routes),
                std::move(prepare)};
  g_ardia_wants_cast_dialog = &WantsCastDialog;
  g_ardia_cast_dialog = &HandleCastDialog;
}

void InstallDesktopCast(DesktopBridgeEventEmitter emit,
                        ProfileDisplayNameFn display_name) {
  InstallDesktopCastHost(
      base::BindRepeating([](content::WebContents* contents) {
        return !KeyOf(contents).empty();
      }),
      base::BindRepeating(
          [](const DesktopBridgeEventEmitter& emit,
             content::WebContents* contents, base::DictValue dialog) {
            std::string key = KeyOf(contents);
            if (key.empty()) {
              return;
            }
            base::DictValue event;
            event.Set("event", "castDialog");
            event.Set("key", std::move(key));
            event.Set("dialog", std::move(dialog));
            emit.Run(std::move(event));
          },
          emit),
      base::BindRepeating(
          [](const DesktopBridgeEventEmitter& emit,
             const ProfileDisplayNameFn& display_name, Profile* profile,
             base::ListValue routes) {
            base::DictValue event;
            event.Set("event", "castRoutes");
            event.Set("profile", DesktopNameOfProfile(profile, display_name));
            event.Set("routes", std::move(routes));
            emit.Run(std::move(event));
          },
          emit, std::move(display_name)),
      DesktopCastPreparation());
}

bool ShowDesktopCastDialog(content::WebContents* contents) {
  if (!contents ||
      !media_router::MediaRouterEnabled(contents->GetBrowserContext())) {
    return false;
  }
  WatchDesktopCastRoutes(
      Profile::FromBrowserContext(contents->GetBrowserContext()));
  media_router::MediaRouterDialogController::GetOrCreateForWebContents(contents)
      ->ShowMediaRouterDialog(
          media_router::MediaRouterDialogActivationLocation::TOOLBAR);
  return true;
}

void StartDesktopCasting(int dialog_id,
                         const std::string& sink_id,
                         int cast_mode) {
  if (CastDialog* dialog = Find(dialog_id)) {
    dialog->StartCasting(sink_id, cast_mode);
  }
}

void StopDesktopCasting(int dialog_id, const std::string& route_id) {
  if (CastDialog* dialog = Find(dialog_id)) {
    dialog->StopCasting(route_id);
  }
}

void CloseDesktopCastDialog(int dialog_id) {
  if (CastDialog* dialog = Find(dialog_id)) {
    dialog->Close();
  }
}

void WatchDesktopCastRoutes(Profile* profile) {
  if (profile && CastHost().prepare) {
    CastHost().prepare.Run(profile);
  }
  if (!profile || profile->IsOffTheRecord() ||
      Watchers().contains(profile) ||
      !media_router::MediaRouterEnabled(profile)) {
    return;
  }
  media_router::MediaRouter* router =
      media_router::MediaRouterFactory::GetApiForBrowserContext(profile);
  if (!router) {
    return;
  }
  auto watcher = std::make_unique<RoutesWatcher>(router, profile);
  RoutesWatcher* raw = watcher.get();
  Watchers()[profile] = std::move(watcher);
  raw->OnRoutesUpdated(router->GetCurrentRoutes());
}

void TerminateDesktopCastRoute(const std::string& route_id) {
  for (const auto& [profile, watcher] : Watchers()) {
    for (const media_router::MediaRoute& route :
         watcher->media_router()->GetCurrentRoutes()) {
      if (route.media_route_id() == route_id) {
        watcher->media_router()->TerminateRoute(route_id);
        return;
      }
    }
  }
}

}
