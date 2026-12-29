#include "ardia/linux/ac_linux_main_world_evaluation.h"

#include <map>
#include <utility>

#include "ardia/linux/ac_linux_main_world_evaluation_script.h"
#include "base/containers/span.h"
#include "base/functional/bind.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/location.h"
#include "base/memory/scoped_refptr.h"
#include "base/memory/weak_ptr.h"
#include "base/task/single_thread_task_runner.h"
#include "base/values.h"
#include "content/public/browser/devtools_agent_host.h"
#include "content/public/browser/devtools_agent_host_client.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_user_data.h"

namespace ardiacore {

namespace {

namespace script = linux_app::main_world_evaluation;

void Answer(MainWorldEvaluated done, std::optional<std::string> json) {
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(std::move(done), std::move(json)));
}

std::optional<std::string> PostedJson(const base::DictValue& reply) {
  const base::DictValue* result = reply.FindDict("result");
  if (!result || result->FindDict("exceptionDetails")) {
    return std::nullopt;
  }
  const base::DictValue* value = result->FindDict("result");
  const std::string* json = value ? value->FindString("value") : nullptr;
  if (!json || !script::KeepsResult(json->size())) {
    return std::nullopt;
  }
  return *json;
}

class MainWorldEvaluator
    : public content::DevToolsAgentHostClient,
      public content::WebContentsUserData<MainWorldEvaluator> {
 public:
  ~MainWorldEvaluator() override {
    if (host_) {
      scoped_refptr<content::DevToolsAgentHost> host = std::move(host_);
      host->DetachClient(this);
    }
    FailAll();
  }

  void Evaluate(const std::string& code, MainWorldEvaluated done) {
    if (!host_) {
      host_ = content::DevToolsAgentHost::GetOrCreateFor(&GetWebContents());
      if (!host_ || !host_->AttachClient(this)) {
        host_ = nullptr;
        Answer(std::move(done), std::nullopt);
        return;
      }
    }
    const int id = next_id_++;
    base::DictValue params;
    params.Set("expression", script::Expression(code));
    params.Set("awaitPromise", true);
    params.Set("returnByValue", true);
    base::DictValue message;
    message.Set("id", id);
    message.Set("method", "Runtime.evaluate");
    message.Set("params", std::move(params));
    std::optional<std::string> json = base::WriteJson(message);
    if (!json) {
      Answer(std::move(done), std::nullopt);
      DetachSoonIfIdle();
      return;
    }
    pending_[id] = std::move(done);
    ++generation_;
    scoped_refptr<content::DevToolsAgentHost> host = host_;
    host->DispatchProtocolMessage(this, base::as_byte_span(*json));
  }

  void DispatchProtocolMessage(content::DevToolsAgentHost* agent_host,
                               base::span<const uint8_t> message) override {
    std::optional<base::DictValue> parsed = base::JSONReader::ReadDict(
        base::as_string_view(message), base::JSON_PARSE_CHROMIUM_EXTENSIONS);
    if (!parsed) {
      return;
    }
    std::optional<int> id = parsed->FindInt("id");
    if (!id) {
      return;
    }
    auto it = pending_.find(*id);
    if (it == pending_.end()) {
      return;
    }
    MainWorldEvaluated done = std::move(it->second);
    pending_.erase(it);
    DetachSoonIfIdle();
    Answer(std::move(done), PostedJson(*parsed));
  }

  void AgentHostClosed(content::DevToolsAgentHost* agent_host) override {
    host_ = nullptr;
    FailAll();
  }

  bool MayReadLocalFiles() override { return false; }
  bool MayWriteLocalFiles() override { return false; }

 private:
  friend class content::WebContentsUserData<MainWorldEvaluator>;

  explicit MainWorldEvaluator(content::WebContents* contents)
      : content::WebContentsUserData<MainWorldEvaluator>(*contents) {}

  void DetachSoonIfIdle() {
    if (!pending_.empty()) {
      return;
    }
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&MainWorldEvaluator::DetachIfIdle,
                                  weak_factory_.GetWeakPtr(), generation_));
  }

  void DetachIfIdle(int generation) {
    if (generation != generation_ || !pending_.empty() || !host_) {
      return;
    }
    scoped_refptr<content::DevToolsAgentHost> host = std::move(host_);
    host->DetachClient(this);
  }

  void FailAll() {
    std::map<int, MainWorldEvaluated> pending = std::move(pending_);
    pending_.clear();
    for (auto& [id, done] : pending) {
      Answer(std::move(done), std::nullopt);
    }
  }

  scoped_refptr<content::DevToolsAgentHost> host_;
  int next_id_ = 1;
  int generation_ = 0;
  std::map<int, MainWorldEvaluated> pending_;
  base::WeakPtrFactory<MainWorldEvaluator> weak_factory_{this};
  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(MainWorldEvaluator);

}

void EvaluateInMainWorld(content::WebContents* contents,
                         const std::string& code,
                         MainWorldEvaluated done) {
  if (!contents || contents->IsBeingDestroyed()) {
    Answer(std::move(done), std::nullopt);
    return;
  }
  MainWorldEvaluator::CreateForWebContents(contents);
  MainWorldEvaluator::FromWebContents(contents)->Evaluate(code,
                                                          std::move(done));
}

}
