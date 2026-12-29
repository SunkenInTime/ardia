// Copyright 2026 Ardia. Apache-2.0.

#include "ardia/core/ac_desktop_capture.h"

#include "base/functional/callback_helpers.h"
#include "base/logging.h"
#include "base/memory/ref_counted.h"
#include "base/memory/weak_ptr.h"
#include "base/task/bind_post_task.h"
#include "base/time/time.h"
#include "chrome/browser/media/webrtc/desktop_media_picker_controller.h"
#include "chrome/browser/media/webrtc/system_media_capture_permissions_mac.h"
#include "content/public/browser/browser_thread.h"
#include "content/public/browser/desktop_capture.h"
#include "content/public/browser/desktop_media_id.h"
#include "content/public/browser/desktop_streams_registry.h"
#include "content/public/browser/media_stream_request.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/render_process_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_user_data.h"
#include "ardia/core/ac_page_channel.h"
#include "media/base/media_switches.h"
#include "third_party/blink/public/common/mediastream/media_stream_request.h"
#include "url/origin.h"

namespace ardiacore {

namespace {

constexpr base::TimeDelta kGrantLifetime = base::Seconds(15);

bool g_pages_pick_display_media = true;

bool IsNativeDisplayCapture(blink::mojom::MediaStreamType type) {
  return type == blink::mojom::MediaStreamType::DISPLAY_VIDEO_CAPTURE ||
         type == blink::mojom::MediaStreamType::DISPLAY_AUDIO_CAPTURE ||
         type == blink::mojom::MediaStreamType::DISPLAY_VIDEO_CAPTURE_THIS_TAB ||
         type == blink::mojom::MediaStreamType::DISPLAY_VIDEO_CAPTURE_SET;
}

void CloseNativeSessionIfNeeded(const std::string& source) {
  if (source.empty()) {
    return;
  }
  const content::DesktopMediaID media_id = content::DesktopMediaID::Parse(source);
  if (media_id.is_null() ||
      media_id.id_type != content::DesktopMediaID::IdType::kNativePickerSession) {
    return;
  }
  content::GetIOThreadTaskRunner({})->PostTask(
      FROM_HERE,
      base::BindOnce(&content::desktop_capture::CloseNativeScreenCapturePicker, media_id));
}

class DesktopCaptureGrant : public content::WebContentsUserData<DesktopCaptureGrant> {
 public:
  ~DesktopCaptureGrant() override { CloseNativeSessionIfNeeded(source); }

  std::string source;
  std::string frame_id;
  std::string origin;
  std::string audio;
  base::TimeTicks granted_at;

 private:
  friend class content::WebContentsUserData<DesktopCaptureGrant>;
  explicit DesktopCaptureGrant(content::WebContents* contents)
      : content::WebContentsUserData<DesktopCaptureGrant>(*contents) {}
  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(DesktopCaptureGrant);

void ExpireDesktopCaptureGrant(base::WeakPtr<content::WebContents> contents,
                               const std::string& source,
                               base::TimeTicks granted_at) {
  if (!contents) {
    return;
  }
  DesktopCaptureGrant* grant = DesktopCaptureGrant::FromWebContents(contents.get());
  if (!grant || grant->source != source || grant->granted_at != granted_at) {
    return;
  }
  contents->RemoveUserData(DesktopCaptureGrant::UserDataKey());
}

void ShareAudio(content::DesktopMediaID& media_id, const std::string& audio) {
  switch (media_id.type) {
    case content::DesktopMediaID::TYPE_WEB_CONTENTS:
      media_id.audio_share = audio == "tab";
      break;
    case content::DesktopMediaID::TYPE_SCREEN:
      media_id.audio_share = audio == "system" && IsDesktopCaptureSystemAudioSupported();
      break;
    case content::DesktopMediaID::TYPE_WINDOW:
      if (audio == "application" && IsDesktopCaptureApplicationAudioSupported()) {
        media_id.window_audio_type = content::DesktopMediaID::AudioType::kApplication;
      } else if (audio == "system" && IsDesktopCaptureSystemAudioSupported()) {
        media_id.window_audio_type = content::DesktopMediaID::AudioType::kSystem;
      }
      media_id.audio_share =
          media_id.window_audio_type != content::DesktopMediaID::AudioType::kNone;
      break;
    case content::DesktopMediaID::TYPE_NONE:
      break;
  }
}

}

void SetPagesPickDisplayMedia(bool pages_pick) {
  g_pages_pick_display_media = pages_pick;
}

bool PagesPickDisplayMedia() {
  return g_pages_pick_display_media;
}

bool AnswerNativeDisplayCapture(content::WebContents* contents,
                                const content::MediaStreamRequest& request,
                                content::MediaResponseCallback* callback) {
  if (!g_pages_pick_display_media || request.request_type == blink::MEDIA_DEVICE_UPDATE ||
      !(IsNativeDisplayCapture(request.video_type) ||
        IsNativeDisplayCapture(request.audio_type))) {
    return false;
  }
  content::RenderFrameHost* frame =
      content::RenderFrameHost::FromID(request.render_process_id, request.render_frame_id);
  if (frame && frame->HasTransientUserActivation()) {
    return false;
  }
  LOG(WARNING) << "ArdiaCore: refused " << request.security_origin
               << "'s native display capture without a click";
  std::move(*callback).Run(blink::mojom::StreamDevicesSet(),
                           blink::mojom::MediaStreamRequestResult::NO_TRANSIENT_ACTIVATION,
                           nullptr);
  return true;
}

bool IsDesktopCaptureSystemAudioSupported() {
  return DesktopMediaPickerController::IsSystemAudioCaptureSupported(
      DesktopMediaPicker::Params::RequestSource::kExtension);
}

bool IsDesktopCaptureApplicationAudioSupported() {
  return media::IsApplicationLoopbackCaptureSupported();
}

bool IsNativeDisplayPickerAvailable() {
  return !system_media_permissions::ScreenCaptureNeedsSystemLevelPermissions();
}

void PickNativeDisplaySource(bool window, base::OnceCallback<void(std::string)> done) {
  const content::DesktopMediaID::Type type =
      window ? content::DesktopMediaID::TYPE_WINDOW : content::DesktopMediaID::TYPE_SCREEN;
  if (!IsNativeDisplayPickerAvailable()) {
    std::move(done).Run(std::string());
    return;
  }
  auto session = base::MakeRefCounted<base::RefCountedData<content::DesktopMediaID::Id>>(
      content::DesktopMediaID::kNullId);
  auto [picked, unpicked] = base::SplitOnceCallback(std::move(done));
  auto unpicked_once = base::BindOnce(
      [](content::DesktopMediaID::Type type,
         scoped_refptr<base::RefCountedData<content::DesktopMediaID::Id>> session,
         base::OnceCallback<void(std::string)> done) {
        if (session->data != content::DesktopMediaID::kNullId) {
          content::DesktopMediaID media_id(type, session->data);
          media_id.id_type = content::DesktopMediaID::IdType::kNativePickerSession;
          content::GetIOThreadTaskRunner({})->PostTask(
              FROM_HERE,
              base::BindOnce(&content::desktop_capture::CloseNativeScreenCapturePicker, media_id));
        }
        std::move(done).Run(std::string());
      },
      type, session, std::move(unpicked));
  auto [cancelled, failed] = base::SplitOnceCallback(std::move(unpicked_once));
  auto ui = content::GetUIThreadTaskRunner({});
  content::GetIOThreadTaskRunner({})->PostTask(
      FROM_HERE,
      base::BindOnce(
          &content::desktop_capture::OpenNativeScreenCapturePicker, type,
          base::BindPostTask(
              ui, base::BindOnce(
                      [](scoped_refptr<base::RefCountedData<content::DesktopMediaID::Id>> session,
                         content::DesktopMediaID::Id id) { session->data = id; },
                      session)),
          base::BindPostTask(
              ui, base::BindOnce(
                      [](content::DesktopMediaID::Type type,
                         base::OnceCallback<void(std::string)> done,
                         webrtc::DesktopCapturer::Source source) {
                        content::DesktopMediaID picked(type, source.id);
                        picked.id_type = content::DesktopMediaID::IdType::kNativePickerSession;
                        std::move(done).Run(picked.ToString());
                      },
                      type, std::move(picked))),
          base::BindPostTask(ui, std::move(cancelled)),
          base::BindPostTask(ui, std::move(failed))));
}

void CloseNativeDisplaySource(const std::string& source) {
  CloseNativeSessionIfNeeded(source);
}

void AllowDesktopCapture(content::WebContents* contents,
                         const std::string& source,
                         const std::string& frame_id,
                         const std::string& origin,
                         const std::string& audio) {
  if (!contents || source.empty()) {
    return;
  }
  DesktopCaptureGrant::CreateForWebContents(contents);
  DesktopCaptureGrant* grant = DesktopCaptureGrant::FromWebContents(contents);
  if (grant->source != source) {
    CloseNativeSessionIfNeeded(grant->source);
  }
  grant->source = source;
  grant->frame_id = frame_id;
  grant->origin = origin;
  grant->audio = audio;
  grant->granted_at = base::TimeTicks::Now();
  content::GetUIThreadTaskRunner({})->PostDelayedTask(
      FROM_HERE,
      base::BindOnce(&ExpireDesktopCaptureGrant, contents->GetWeakPtr(), source,
                     grant->granted_at),
      kGrantLifetime);
}

void ApplyDesktopCaptureGrant(content::WebContents* contents,
                              content::MediaStreamRequest& request) {
  if (request.video_type != blink::mojom::MediaStreamType::GUM_DESKTOP_VIDEO_CAPTURE ||
      request.request_type == blink::MEDIA_DEVICE_UPDATE ||
      request.requested_video_device_ids.empty() ||
      request.requested_video_device_ids.front().empty()) {
    return;
  }
  DesktopCaptureGrant* found = DesktopCaptureGrant::FromWebContents(contents);
  if (!found) {
    return;
  }
  const std::string source = std::move(found->source);
  const std::string frame_id = std::move(found->frame_id);
  const std::string origin = std::move(found->origin);
  const std::string audio = std::move(found->audio);
  const base::TimeTicks granted_at = found->granted_at;
  found->source.clear();
  contents->RemoveUserData(DesktopCaptureGrant::UserDataKey());

  const std::string& requested = request.requested_video_device_ids.front();
  content::RenderFrameHost* frame =
      content::RenderFrameHost::FromID(request.render_process_id, request.render_frame_id);
  const url::Origin request_origin = url::Origin::Create(request.security_origin);
  const bool allowed =
      frame && content::WebContents::FromRenderFrameHost(frame) == contents &&
      requested == source && base::TimeTicks::Now() - granted_at < kGrantLifetime &&
      (frame_id.empty() || PageChannel::FrameId(frame) == frame_id) &&
      (origin.empty() || request_origin.Serialize() == origin);
  content::DesktopMediaID media_id = content::DesktopMediaID::Parse(source);
  if (!allowed || media_id.is_null()) {
    CloseNativeSessionIfNeeded(source);
    LOG(WARNING) << "ArdiaCore: refused desktop capture of " << requested
                 << " (approved " << source << ")";
    return;
  }
  if (request.audio_type == blink::mojom::MediaStreamType::GUM_DESKTOP_AUDIO_CAPTURE) {
    ShareAudio(media_id, audio);
  }
  content::RenderFrameHost* main_frame = contents->GetPrimaryMainFrame();
  request.requested_video_device_ids = {
      content::DesktopStreamsRegistry::GetInstance()->RegisterStream(
          main_frame->GetProcess()->GetDeprecatedID(), main_frame->GetRoutingID(),
          request_origin, media_id, content::kRegistryStreamTypeDesktop)};
}

}
