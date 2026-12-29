// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_ipc_host.h"

#include <map>

#include "ardia/core/ac_hooks.h"
#include "ardia/core/ac_launch_switches.h"
#include "base/environment.h"
#include "base/files/file.h"
#include "base/functional/bind.h"
#include "base/logging.h"
#include "base/strings/string_number_conversions.h"
#include "base/task/thread_pool.h"
#include "build/build_config.h"
#include "chrome/browser/ardia/ac_ipc_router.h"
#include "chrome/browser/lifetime/termination_notification.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/weak_document_ptr.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_delegate.h"
#include "content/public/browser/web_contents_observer.h"
#include "third_party/blink/public/common/chrome_debug_urls.h"
#include "ui/gfx/geometry/rect.h"

#if BUILDFLAG(IS_WIN)
#include "base/strings/utf_string_conversions.h"
#include "chrome/browser/ardia/ac_ipc_pipe_win.h"
#else
#include "chrome/browser/ardia/ac_ipc_channel.h"
#endif

namespace ardia {

namespace {

constexpr size_t kMaxPendingBytes = 4 * 1024 * 1024;

constexpr base::TaskTraits kChannelTraits = {
    base::MayBlock(), base::TaskPriority::USER_BLOCKING,
    base::TaskShutdownBehavior::CONTINUE_ON_SHUTDOWN};

#if BUILDFLAG(IS_WIN)
base::File ShellChannel(bool output) {
  std::unique_ptr<base::Environment> env = base::Environment::Create();
  const std::optional<std::string> name = env->GetVar("ARDIA_ENGINE_PIPE");
  return base::File(name ? ipc::OpenShellPipe(base::UTF8ToWide(*name), output)
                         : INVALID_HANDLE_VALUE);
}
#else
base::File ShellChannel(bool output) {
  const int socket = ipc::g_shell_socket;
  return base::File(output ? socket : fcntl(socket, F_DUPFD_CLOEXEC, 3));
}
#endif

using FrameOrEnd = std::variant<ipc::Frame, ipc::ReadEnd>;

FrameOrEnd ReadShellFrame(base::File* input) {
  return ipc::ReadFrame([input](base::span<uint8_t> into) {
    return input->ReadAtCurrentPosNoBestEffort(into);
  });
}

bool WriteEngineFrame(base::File* output, const std::string& frame) {
  return output->WriteAtCurrentPosAndCheck(base::as_byte_span(frame));
}

class Tab : public content::WebContentsDelegate,
            public content::WebContentsObserver {
 public:
  using Committed = base::RepeatingCallback<void(const GURL&)>;

  explicit Tab(Committed committed) : committed_(std::move(committed)) {
    content::WebContents::CreateParams params(
        ProfileManager::GetLastUsedProfile());
    params.initially_hidden = true;
    contents_ = content::WebContents::Create(params);
    contents_->SetDelegate(this);
    Observe(contents_.get());
  }

  ~Tab() override {
    Observe(nullptr);
    contents_->SetDelegate(nullptr);
  }

  content::WebContents& contents() { return *contents_; }

 private:
  void DidFinishNavigation(content::NavigationHandle* navigation) override {
    if (navigation->IsInPrimaryMainFrame() && navigation->HasCommitted()) {
      committed_.Run(navigation->GetURL());
    }
  }

  void CanDownload(const GURL&,
                   const std::string&,
                   base::OnceCallback<void(bool)> callback) override {
    std::move(callback).Run(false);
  }

  const Committed committed_;
  std::unique_ptr<content::WebContents> contents_;
};

class IpcHost : public ipc::Router {
 public:
  IpcHost(uint64_t epoch, base::File input, base::File output,
          base::OnceClosure quit)
      : Router(epoch),
        input_(std::move(input)),
        output_(std::move(output)),
        quit_(std::move(quit)) {}

  void Start() {
    terminating_ = browser_shutdown::AddAppTerminatingCallback(
        base::BindOnce(&IpcHost::Stop, base::Unretained(this)));
    Send(encoder().Ready());
    ReadNext();
  }

 private:
  void ReadNext() {
    reader_->PostTaskAndReplyWithResult(
        FROM_HERE, base::BindOnce(&ReadShellFrame, base::Unretained(&input_)),
        base::BindOnce(&IpcHost::OnRead, base::Unretained(this)));
  }

  void OnRead(FrameOrEnd read) {
    if (stopped_) {
      return;
    }
    const auto* frame = std::get_if<ipc::Frame>(&read);
    const ipc::Routed routed = frame ? Route(*frame) : ipc::Routed::kShutdown;
    if (routed == ipc::Routed::kShutdown) {
      LOG_IF(ERROR, !frame && std::get<1>(read) != ipc::ReadEnd::kClosed)
          << "engine ipc: the shell's stream broke inside a frame";
      return Quit();
    }
    if (routed == ipc::Routed::kRefused) {
      LOG(WARNING) << "engine ipc: refused a frame, kind " << +frame->kind;
    }
    ReadNext();
  }

  void OnWritten(size_t size, bool written) {
    pending_bytes_ -= size;
    if (!written) {
      Quit();
    }
  }

  void Quit() {
    if (!stopped_) {
      Stop();
      std::move(quit_).Run();
    }
  }

  void Stop() {
    stopped_ = true;
    tabs_.clear();
  }

  Tab& TabFor(uint64_t id) {
    std::unique_ptr<Tab>& tab = tabs_[id];
    if (!tab) {
      tab = std::make_unique<Tab>(base::BindRepeating(
          &IpcHost::Committed, base::Unretained(this), id));
    }
    return *tab;
  }

  void Committed(uint64_t tab, const GURL& url) {
    std::optional<std::string> frame =
        encoder().NavigationCommitted(tab, url.spec());
    if (frame) {
      return Send(*std::move(frame));
    }
    LOG(WARNING) << "engine ipc: a committed address is over the frame cap";
  }

  void Send(std::string frame) override {
    const size_t size = frame.size();
    pending_bytes_ += size;
    writer_->PostTaskAndReplyWithResult(
        FROM_HERE,
        base::BindOnce(&WriteEngineFrame, base::Unretained(&output_),
                       std::move(frame)),
        base::BindOnce(&IpcHost::OnWritten, base::Unretained(this), size));
    if (pending_bytes_ > kMaxPendingBytes) {
      base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
          FROM_HERE, base::BindOnce(&IpcHost::Quit, base::Unretained(this)));
    }
  }

  bool NavigateTab(uint64_t tab, const std::string& address) override {
    const GURL url(address);
    if (!url.is_valid() || blink::IsRendererDebugURL(url)) {
      return false;
    }
    content::NavigationController::LoadURLParams load(url);
    load.transition_type = ui::PAGE_TRANSITION_TYPED;
    TabFor(tab).contents().GetController().LoadURLWithParams(load);
    return true;
  }

  void ResizeTab(uint64_t tab, int width, int height) override {
    TabFor(tab).contents().Resize(gfx::Rect(width, height));
  }

  void CloseTab(uint64_t tab) override { tabs_.erase(tab); }

  base::File input_;
  base::File output_;
  base::OnceClosure quit_;
  const scoped_refptr<base::SequencedTaskRunner> reader_ =
      base::ThreadPool::CreateSequencedTaskRunner(kChannelTraits);
  const scoped_refptr<base::SequencedTaskRunner> writer_ =
      base::ThreadPool::CreateSequencedTaskRunner(kChannelTraits);
  base::CallbackListSubscription terminating_;
  std::map<uint64_t, std::unique_ptr<Tab>> tabs_;
  size_t pending_bytes_ = 0;
  bool stopped_ = false;
};

}

bool StartIpcHost(base::OnceClosure quit) {
  if (!ardiacore::OutOfProcessEngine()) {
    return false;
  }
  std::unique_ptr<base::Environment> env = base::Environment::Create();
  uint64_t epoch = 0;
  base::File input = ShellChannel(false);
  base::File output = ShellChannel(true);
  const std::string named = env->GetVar("ARDIA_ENGINE_EPOCH").value_or("");
  if (!base::StringToUint64(named, &epoch) || epoch == 0 ||
      !input.IsValid() || !output.IsValid()) {
    LOG(ERROR) << "engine ipc: the shell gave no epoch or no channel";
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(FROM_HERE,
                                                             std::move(quit));
    return true;
  }
  g_ardia_external_protocol_dialog = [](const auto&, auto*, bool, const auto&,
                                        auto, const auto&) { return true; };
  static IpcHost* host = new IpcHost(epoch, std::move(input), std::move(output),
                                     std::move(quit));
  host->Start();
  return true;
}

}
