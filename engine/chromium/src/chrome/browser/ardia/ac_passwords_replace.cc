// Copyright 2026 Ardia. Apache-2.0.

#include <algorithm>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/memory/raw_ref.h"
#include "base/memory/scoped_refptr.h"
#include "base/memory/weak_ptr.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/sequenced_task_runner.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "base/types/expected.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/ardia/ac_password_login_revision.h"
#include "chrome/browser/ardia/ac_passwords_replace_args.h"
#include "chrome/browser/password_manager/factories/account_password_store_factory.h"
#include "chrome/browser/password_manager/factories/profile_password_store_factory.h"
#include "components/keyed_service/core/service_access_type.h"
#include "components/password_manager/core/browser/password_store/password_store_backend_error.h"
#include "components/password_manager/core/browser/password_store/password_store_built_in_backend.h"
#include "components/password_manager/core/browser/password_store/password_store_consumer.h"
#include "components/password_manager/core/browser/password_store/password_store_interface.h"
#include "components/password_manager/core/browser/password_store/stored_credential.h"
#include "components/password_manager/core/browser/password_string.h"
#include "url/gurl.h"

namespace ardia {
namespace {

using password_manager::PasswordForm;
using password_manager::PasswordStoreBackendError;
using password_manager::PasswordStoreBuiltInBackend;
using password_manager::PasswordStoreInterface;
using password_manager::StoredCredential;
using Credentials = std::vector<StoredCredential>;
using CredentialsOrError = base::expected<Credentials, PasswordStoreBackendError>;

constexpr base::TimeDelta kReplaceTimeout = base::Seconds(30);

void Forget(Credentials& credentials) {
  for (StoredCredential& credential : credentials) {
    credential.password_value.clear();
  }
}

class ReplacesState;

struct Step {
  bool account = false;
  enum class Kind { kUpdate, kAdd, kRemove } kind = Kind::kUpdate;
  Credentials written;
  Credentials previous;
};

class Replace : public password_manager::PasswordStoreConsumer {
 public:
  Replace(ReplacesState& owner,
          Reply reply,
          scoped_refptr<PasswordStoreInterface> profile_store,
          scoped_refptr<PasswordStoreInterface> account_store,
          Login login,
          std::optional<std::u16string> password,
          std::optional<std::u16string> expected,
          PartialRevisions partial_revisions,
          bool report_partial,
          bool replace_receipts)
      : owner_(owner),
        reply_(std::move(reply)),
        profile_store_(std::move(profile_store)),
        account_store_(std::move(account_store)),
        login_(std::move(login)),
        removing_(!password),
        report_partial_(report_partial),
        replace_receipts_(replace_receipts),
        password_(password.value_or(std::u16string())),
        expected_(std::move(expected)),
        partial_revisions_(std::move(partial_revisions)) {
    if (password) {
      Cleanse(*password);
    }
  }

  ~Replace() override {
    Cleanse(password_);
    ForgetExpected();
    ForgetRead();
    ForgetSteps();
    Forget(retained_profile_);
    Forget(retained_account_);
    if (!settled_) {
      ReplyError("closed");
    }
  }

  void Start() {
    timeout_.Start(FROM_HERE, kReplaceTimeout,
                   base::BindOnce(&Replace::Finish, weak_factory_.GetWeakPtr(),
                                  std::string_view("The password store didn't answer")));
    read_at_ = base::Time::Now();
    Read(Stage::kWrite);
  }

  void OnGetPasswordStoreResultsOrErrorFrom(PasswordStoreInterface* from,
                                            CredentialsOrError result) override {
    if (!result.has_value()) {
      return Finish("unreadable");
    }
    (from == profile_store_.get() ? profile_ : account_) = std::move(*result);
    if (!profile_ || !account_) {
      return;
    }
    if (stage_ == Stage::kWrite) {
      Write();
    } else {
      Verify();
    }
    ForgetRead();
  }

 private:
  enum class Stage { kWrite, kVerify };
  enum class LoginView { kLive, kAfterReplacement };

  void Read(Stage stage) {
    stage_ = stage;
    ForgetRead();
    if (!account_store_) {
      account_ = Credentials();
    }
    profile_store_->GetAllLogins(weak_factory_.GetWeakPtr());
    if (account_store_) {
      account_store_->GetAllLogins(weak_factory_.GetWeakPtr());
    }
  }

  void ForgetRead() {
    for (std::optional<Credentials>* read : {&profile_, &account_}) {
      if (*read) {
        Forget(**read);
      }
      read->reset();
    }
  }

  void ForgetExpected() {
    if (expected_) {
      Cleanse(*expected_);
    }
  }

  void ForgetSteps() {
    for (Step& step : steps_) {
      Forget(step.written);
      Forget(step.previous);
    }
  }

  bool IsPartialRevision(const StoredCredential& credential, bool account) const {
    if (partial_revisions_.empty()) {
      return false;
    }
    const auto retained = partial_revisions_.find(PasswordLoginRevision(credential, account));
    return retained != partial_revisions_.end() &&
           credential.password_value == retained->second;
  }

  bool Expected(const StoredCredential& credential) const {
    return Replaceable(credential, login_) && (!expected_ || credential.password_value == *expected_);
  }

  bool Eligible(const StoredCredential& credential, bool account) const {
    const bool covered = IsPartialRevision(credential, account);
    return replace_receipts_ ? covered && Replaceable(credential, login_)
                             : !covered && Expected(credential);
  }

  bool Changes(Credentials& credentials, Step& step) {
    bool found = false;
    for (StoredCredential& credential : credentials) {
      const bool eligible = Eligible(credential, step.account);
      found |= eligible;
      if (!eligible || credential.password_value == password_) {
        if (IsRankedLogin(credential, login_)) {
          (step.account ? retained_account_ : retained_profile_).push_back(std::move(credential));
        }
        continue;
      }
      StoredCredential update;
      update.scheme = credential.scheme;
      update.primary_key = credential.primary_key;
      update.signon_realm = credential.signon_realm;
      update.url = credential.url;
      update.username_element = credential.username_element;
      update.username_value = credential.username_value;
      update.password_element = credential.password_element;
      update.password_value = StoredPassword(password_);
      update.date_password_modified = read_at_;
      written_.push_back(Written::Of(update, step.account));
      step.written.push_back(std::move(update));
      step.previous.push_back(std::move(credential));
    }
    return found;
  }

  bool Backends() const {
    return PasswordStoreBuiltInBackend::FromStore(profile_store_.get()) &&
           (!account_store_ || PasswordStoreBuiltInBackend::FromStore(account_store_.get()));
  }

  void Write() {
    if (!Backends()) {
      return Finish("no password store");
    }
    if (removing_) {
      return WriteRemoval();
    }
    if (expected_) {
      return WriteOver();
    }
    const auto here = [this](const StoredCredential& credential) { return Replaceable(credential, login_); };
    if (std::ranges::any_of(*profile_, here) || std::ranges::any_of(*account_, here)) {
      const auto same = [this](const StoredCredential& credential) {
        return !Replaceable(credential, login_) || credential.password_value == password_;
      };
      return Finish(std::ranges::all_of(*profile_, same) && std::ranges::all_of(*account_, same)
                        ? std::string_view()
                        : std::string_view(kChanged));
    }
    if (std::ranges::any_of(*profile_, [this](const StoredCredential& credential) {
          return HoldsKeyOf(credential, login_);
        })) {
      return Finish("A blocked or federated entry holds this login");
    }
    Step step;
    step.kind = Step::Kind::kAdd;
    step.written.push_back(Added());
    written_.push_back(Written::Of(step.written.front(), false));
    steps_.push_back(std::move(step));
    Next();
  }

  const StoredCredential* NewestLogin(LoginView view = LoginView::kLive) const {
    const StoredCredential* newest = nullptr;
    double newest_modified = 0;
    for (const Credentials* store : {&*profile_, &*account_}) {
      for (const StoredCredential& credential : *store) {
        if (!IsRankedLogin(credential, login_) || IsPartialRevision(credential, store == &*account_)) {
          continue;
        }
        const bool will_replace = view == LoginView::kAfterReplacement &&
                                  Eligible(credential, store == &*account_) && credential.password_value != password_;
        const base::Time edited = will_replace ? read_at_ : PasswordModified(credential);
        const double modified = edited.is_null() ? 0.0 : edited.InMillisecondsFSinceUnixEpoch();
        if (!newest || modified > newest_modified) {
          newest = &credential;
          newest_modified = modified;
        }
      }
    }
    return newest;
  }

  void WriteOver() {
    if (replace_receipts_) {
      for (const Credentials* store : {&*profile_, &*account_}) {
        if (std::ranges::any_of(*store, [&](const StoredCredential& row) {
              return Replaceable(row, login_) && !IsPartialRevision(row, store == &*account_);
            })) {
          return Finish(kChanged);
        }
      }
    } else {
      const StoredCredential* newest = NewestLogin();
      if (!newest || (newest->password_value != *expected_ && newest->password_value != password_)) {
        return Finish(kChanged);
      }
      const StoredCredential* after = NewestLogin(LoginView::kAfterReplacement);
      if (after && !Expected(*after) && after->password_value != password_) {
        return Finish(kChanged);
      }
    }
    Step account;
    account.account = true;
    Step profile;
    const bool in_account = Changes(*account_, account);
    const bool in_profile = Changes(*profile_, profile);
    if (!in_profile && !in_account) {
      return Finish(kChanged);
    }
    for (Step* step : {&account, &profile}) {
      if (!step->written.empty()) {
        steps_.push_back(std::move(*step));
      }
    }
    if (steps_.empty()) {
      return Finish({});
    }
    Next();
  }

  void WriteRemoval() {
    for (bool account : {true, false}) {
      Step step;
      step.account = account;
      step.kind = Step::Kind::kRemove;
      for (StoredCredential& credential : account ? *account_ : *profile_) {
        if (!Replaceable(credential, login_)) {
          continue;
        }
        if (!Expected(credential) && !IsPartialRevision(credential, account)) {
          Forget(step.written);
          ForgetSteps();
          steps_.clear();
          return Finish(kChanged);
        }
        step.written.push_back(std::move(credential));
      }
      if (!step.written.empty()) {
        steps_.push_back(std::move(step));
      }
    }
    if (steps_.empty()) {
      return Finish({});
    }
    Next();
  }

  PasswordStoreBuiltInBackend* BackendOf(const Step& step) const {
    return PasswordStoreBuiltInBackend::FromStore(step.account ? account_store_.get() : profile_store_.get());
  }

  void Next() {
    if (next_ == steps_.size()) {
      return Read(Stage::kVerify);
    }
    Step& step = steps_[next_++];
    PasswordStoreBuiltInBackend* backend = BackendOf(step);
    if (!backend) {
      return Finish("no password store");
    }
    auto applied = base::BindOnce(&Replace::Applied, weak_factory_.GetWeakPtr());
    Credentials written = std::move(step.written);
    step.written.clear();
    switch (step.kind) {
      case Step::Kind::kAdd:
        return backend->AddLoginIfAbsentAsync(std::move(written.front()), std::move(applied));
      case Step::Kind::kRemove:
        return backend->RemoveLoginsIfUnchangedAsync(std::move(written), std::move(applied));
      case Step::Kind::kUpdate:
        return backend->UpdateLoginsIfUnchangedAsync(std::move(written), std::move(step.previous),
                                                      std::move(applied));
    }
  }

  void Applied(bool applied) {
    if (!applied) {
      return Finish(kChanged);
    }
    const Step& completed = steps_[next_ - 1];
    if (completed.kind == Step::Kind::kUpdate) {
      for (const Written& write : written_) {
        if (write.account == completed.account && !write.revision.empty()) {
          committed_revisions_.push_back(write.revision);
        }
      }
    }
    Next();
  }

  void Verify() {
    if (removing_) {
      bool left = false;
      for (const Credentials* read : {&*profile_, &*account_}) {
        left = left || std::ranges::any_of(*read, [this](const StoredCredential& credential) {
                 return Replaceable(credential, login_);
               });
      }
      return Finish(left ? std::string_view(kChanged) : std::string_view());
    }
    const bool landed = std::ranges::all_of(written_, [this](const Written& written) {
      return std::ranges::any_of(written.account ? *account_ : *profile_, [&](const StoredCredential& credential) {
        return written.IsFormOf(credential) && credential.password_value == password_;
      });
    });
    if (expected_ && (!RetainedLoginsAreUnchanged(retained_profile_, *profile_, login_, password_) ||
                      !RetainedLoginsAreUnchanged(retained_account_, *account_, login_, password_))) {
      return Finish(kChanged);
    }
    if (replace_receipts_) {
      bool found = false;
      for (const Credentials* read : {&*profile_, &*account_}) {
        for (const StoredCredential& row : *read) {
          if (!Replaceable(row, login_)) {
            continue;
          }
          if (row.password_value != password_) {
            return Finish(kChanged);
          }
          found = true;
        }
      }
      return Finish(landed && found ? std::string_view() : kChanged);
    }
    bool stale = false;
    for (const Credentials* read : {&*profile_, &*account_}) {
      stale = stale || std::ranges::any_of(*read, [this, read](const StoredCredential& credential) {
                return Expected(credential) && !IsPartialRevision(credential, read == &*account_) &&
                       credential.password_value != password_;
              });
    }
    const StoredCredential* newest = NewestLogin();
    Finish(landed && !stale && newest && newest->password_value == password_
               ? std::string_view()
               : std::string_view(kChanged));
  }

  StoredCredential Added() const {
    StoredCredential added;
    added.scheme = PasswordForm::Scheme::kHtml;
    added.url = login_.url;
    added.signon_realm = login_.realm;
    added.username_value = login_.username;
    added.password_value = StoredPassword(password_);
    added.type = PasswordForm::Type::kManuallyAdded;
    added.date_created = read_at_;
    added.date_password_modified = read_at_;
    added.in_store = PasswordForm::Store::kProfileStore;
    return added;
  }

  void Finish(std::string_view error);

  void ReplyError(std::string_view error) {
    if (report_partial_ && !committed_revisions_.empty()) {
      std::string partial = PartialRevisionsJson(committed_revisions_);
      reply_.SendSecretJSON(partial);
    } else {
      reply_.Error(error);
    }
  }

  static constexpr std::string_view kChanged = "The login changed while it was being saved";

  const raw_ref<ReplacesState> owner_;
  Reply reply_;
  bool settled_ = false;
  std::vector<std::string> committed_revisions_;
  scoped_refptr<PasswordStoreInterface> profile_store_;
  scoped_refptr<PasswordStoreInterface> account_store_;
  const Login login_;
  const bool removing_;
  const bool report_partial_;
  const bool replace_receipts_;
  std::u16string password_;
  std::optional<std::u16string> expected_;
  const PartialRevisions partial_revisions_;
  std::optional<Credentials> profile_;
  std::optional<Credentials> account_;
  Credentials retained_profile_;
  Credentials retained_account_;
  std::vector<Written> written_;
  std::vector<Step> steps_;
  size_t next_ = 0;
  base::Time read_at_;
  Stage stage_ = Stage::kWrite;
  base::OneShotTimer timeout_;
  base::WeakPtrFactory<Replace> weak_factory_{this};
};

class ReplacesState : public ProfileState {
 public:
  explicit ReplacesState(Profile* profile) : ProfileState(profile) {}

  void Start(Reply reply,
             scoped_refptr<PasswordStoreInterface> profile_store,
             scoped_refptr<PasswordStoreInterface> account_store,
             Login login,
             std::optional<std::u16string> password,
             std::optional<std::u16string> expected,
             PartialRevisions partial_revisions,
             bool report_partial = false,
             bool replace_receipts = false) {
    replaces_.push_back(std::make_unique<Replace>(*this, std::move(reply), std::move(profile_store),
                                                  std::move(account_store), std::move(login),
                                                  std::move(password), std::move(expected),
                                                  std::move(partial_revisions), report_partial, replace_receipts));
    replaces_.back()->Start();
  }

  void Done(Replace* replace) {
    auto found = std::ranges::find_if(replaces_, [replace](const auto& owned) { return owned.get() == replace; });
    if (found == replaces_.end()) {
      return;
    }
    base::SequencedTaskRunner::GetCurrentDefault()->DeleteSoon(FROM_HERE, std::move(*found));
    replaces_.erase(found);
  }

 private:
  void Release() override { replaces_.clear(); }

  std::vector<std::unique_ptr<Replace>> replaces_;
};

void Replace::Finish(std::string_view error) {
  if (settled_) {
    return;
  }
  settled_ = true;
  weak_factory_.InvalidateWeakPtrs();
  timeout_.Stop();
  Cleanse(password_);
  ForgetExpected();
  if (error.empty()) {
    reply_.Ok();
  } else {
    ReplyError(error);
  }
  owner_->Done(this);
}

}
}

AC_PROFILE_CALL(ac_passwords_replace, ardia::Sensitive{ardia::kMaxReplaceArgsBytes}) {
  if (ardia::PasswordReadsCanBePartial()) {
    return call.TakeReply().Error("partial password reads");
  }
  std::optional<ardia::Secret> password = call.SecretAt("password");
  std::optional<ardia::Secret> expected = call.SecretAt("expected");
  auto partial_revisions = ardia::ReadPartialRevisions(call);
  if (!password || !expected || !partial_revisions) {
    return call.TakeReply().Error("bad arguments");
  }
  std::optional<ardia::Login> login = ardia::LoginAt(call.String("origin"), call.String("username"));
  if (!login || password->value().empty() || (expected->present() && expected->value().empty())) {
    return call.TakeReply().Error("origin and password required");
  }
  scoped_refptr<password_manager::PasswordStoreInterface> profile_store =
      ProfilePasswordStoreFactory::GetForProfile(call.profile(), ServiceAccessType::EXPLICIT_ACCESS);
  if (!profile_store) {
    return call.TakeReply().Error("no password store");
  }
  scoped_refptr<password_manager::PasswordStoreInterface> account_store =
      AccountPasswordStoreFactory::GetForProfile(call.profile(), ServiceAccessType::EXPLICIT_ACCESS);
  std::u16string password16 = base::UTF8ToUTF16(password->value());
  std::optional<std::u16string> expected16;
  if (expected->present()) {
    expected16 = base::UTF8ToUTF16(expected->value());
  }
  ardia::StateFor<ardia::ReplacesState>(call.profile())
      .Start(call.TakeReply(), std::move(profile_store), std::move(account_store), std::move(*login), password16,
             expected16, std::move(*partial_revisions), call.Bool("reportPartial"),
             expected16.has_value() && call.Bool("replaceReceipts"));
  ardia::Cleanse(password16);
  if (expected16) {
    ardia::Cleanse(*expected16);
  }
}

AC_PROFILE_CALL(ac_passwords_remove_synced, ardia::Sensitive{ardia::kMaxReplaceArgsBytes}) {
  if (ardia::PasswordReadsCanBePartial()) {
    return call.TakeReply().Error("partial password reads");
  }
  std::optional<ardia::Secret> expected = call.SecretAt("expected");
  auto partial_revisions = ardia::ReadPartialRevisions(call);
  if (!expected || !partial_revisions) {
    return call.TakeReply().Error("bad arguments");
  }
  std::optional<ardia::Login> login = ardia::LoginAt(call.String("origin"), call.String("username"));
  if (!login || !expected->present() || expected->value().empty()) {
    return call.TakeReply().Error("origin and password required");
  }
  scoped_refptr<password_manager::PasswordStoreInterface> profile_store =
      ProfilePasswordStoreFactory::GetForProfile(call.profile(), ServiceAccessType::EXPLICIT_ACCESS);
  if (!profile_store) {
    return call.TakeReply().Error("no password store");
  }
  scoped_refptr<password_manager::PasswordStoreInterface> account_store =
      AccountPasswordStoreFactory::GetForProfile(call.profile(), ServiceAccessType::EXPLICIT_ACCESS);
  std::optional<std::u16string> expected16 = base::UTF8ToUTF16(expected->value());
  ardia::StateFor<ardia::ReplacesState>(call.profile())
      .Start(call.TakeReply(), std::move(profile_store), std::move(account_store), std::move(*login), std::nullopt,
             expected16, std::move(*partial_revisions));
  ardia::Cleanse(*expected16);
}
