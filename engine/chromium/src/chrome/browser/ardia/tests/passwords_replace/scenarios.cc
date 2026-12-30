#include <algorithm>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/task/sequenced_task_runner.h"
#include "base/timer/timer.h"
#include "build/build_config.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/ardia/ac_password_login_revision.h"
#include "components/password_manager/core/browser/features/password_features.h"
#include "components/password_manager/core/browser/password_store/password_store_built_in_backend.h"
#include "components/password_manager/core/browser/password_store/password_store_interface.h"

void ac_passwords_replace(ardia::Call& call);
extern const ardia::Sensitive ac_passwords_replace_sensitive;
void ac_passwords_remove_synced(ardia::Call& call);

namespace {

using password_manager::PasswordForm;
using password_manager::PasswordStoreConsumer;
using password_manager::PasswordString;
using password_manager::StoredCredential;

struct Row {
  std::string realm;
  std::u16string username;
  std::u16string password;
  bool blocked = false;
  bool federated = false;
  std::u16string username_element;
  std::string url;
};

StoredCredential Make(const Row& row) {
  StoredCredential credential;
  credential.signon_realm = row.realm;
  credential.url = GURL(row.url.empty() ? row.realm : row.url);
  credential.username_value = row.username;
  credential.password_value = PasswordString(std::u16string(row.password));
  credential.blocked_by_user = row.blocked;
  credential.federation_origin.valid = row.federated;
  credential.username_element = row.username_element;
  credential.in_store = PasswordForm::Store::kProfileStore;
  credential.password_issues[1] = 1;
  return credential;
}

StoredCredential Copy(const StoredCredential& from) {
  StoredCredential to;
  to.primary_key = from.primary_key;
  to.scheme = from.scheme;
  to.signon_realm = from.signon_realm;
  to.url = from.url;
  to.federation_origin = from.federation_origin;
  to.username_element = from.username_element;
  to.password_element = from.password_element;
  to.username_value = from.username_value;
  to.password_value = PasswordString(from.password_value.value());
  to.date_created = from.date_created;
  to.date_password_modified = from.date_password_modified;
  to.blocked_by_user = from.blocked_by_user;
  to.type = from.type;
  to.in_store = from.in_store;
  to.password_issues = from.password_issues;
  return to;
}

bool SameKey(const StoredCredential& a, const StoredCredential& b) {
  return a.signon_realm == b.signon_realm && a.url == b.url && a.username_element == b.username_element &&
         a.username_value == b.username_value && a.password_element == b.password_element;
}

bool SameOriginAndUsername(const StoredCredential& a, const StoredCredential& b) {
  const auto origin = [](std::string_view realm) {
    if (realm.ends_with('/')) {
      realm.remove_suffix(1);
    }
    return realm;
  };
  return origin(a.signon_realm) == origin(b.signon_realm) && a.username_value == b.username_value;
}

base::SequencedTaskRunner& Runner() { return *base::SequencedTaskRunner::GetCurrentDefault(); }

class FakeStore : public password_manager::PasswordStoreInterface,
                  public password_manager::PasswordStoreBuiltInBackend {
 public:
  std::vector<StoredCredential> rows;
  int reads = 0;
  int adds = 0;
  int updates = 0;
  bool answers = true;
  bool fails = false;
  bool drops_writes = false;
  bool has_backend = true;
  int removes = 0;
  std::function<void(FakeStore&)> before_write;

  void Seed(const std::vector<Row>& seeded) {
    for (const Row& row : seeded) {
      Insert(Make(row));
    }
  }

  void GetAllLogins(base::WeakPtr<PasswordStoreConsumer> consumer) override {
    ++reads;
    if (!answers) return;
    Runner().PostTask(FROM_HERE, base::OnceClosure([this, consumer]() {
      PasswordStoreConsumer* target = consumer.get();
      if (!target) return;
      if (fails) {
        return target->OnGetPasswordStoreResultsOrErrorFrom(
            this, base::unexpected<password_manager::PasswordStoreBackendError>{{}});
      }
      std::vector<StoredCredential> snapshot;
      for (const StoredCredential& row : rows) snapshot.push_back(Copy(row));
      target->OnGetPasswordStoreResultsOrErrorFrom(this, std::move(snapshot));
    }));
  }

  void AddLogin(StoredCredential form, base::OnceClosure completion) override {
    ++adds;
    Write(OnceWrite([this, form = std::move(form)]() mutable {
      for (StoredCredential& row : rows) {
        if (SameKey(row, form)) {
          row = std::move(form);
          return;
        }
      }
      Insert(std::move(form));
    }), std::move(completion));
  }

  void UpdateLogins(std::vector<StoredCredential> forms, base::OnceClosure completion) override {
    ++updates;
    Write(OnceWrite([this, forms = std::move(forms)]() mutable {
      for (StoredCredential& form : forms) {
        for (StoredCredential& row : rows) {
          if (SameKey(row, form)) row = std::move(form);
        }
      }
    }), std::move(completion));
  }

  void UpdateLoginsIfUnchangedAsync(std::vector<StoredCredential> forms,
                                    std::vector<StoredCredential> previous,
                                    base::OnceCallback<void(bool)> completion) override {
    ++updates;
    Checked(base::OnceCallback<bool()>([this, forms = std::move(forms), previous = std::move(previous)]() mutable {
      if (forms.size() != previous.size()) {
        return false;
      }
      for (const StoredCredential& original : previous) {
        if (!std::ranges::any_of(rows, [&](const StoredCredential& row) {
              return SameKey(row, original) && row.primary_key == original.primary_key &&
                     row.date_password_modified == original.date_password_modified &&
                     row.password_value == original.password_value;
            })) {
          return false;
        }
      }
      for (const StoredCredential& form : forms) {
        for (StoredCredential& row : rows) {
          if (SameKey(row, form)) {
            row.password_value = form.password_value;
            row.date_password_modified = form.date_password_modified;
            row.password_issues = form.password_issues;
          }
        }
      }
      return true;
    }), std::move(completion));
  }

  void AddLoginIfAbsentAsync(StoredCredential form, base::OnceCallback<void(bool)> completion) override {
    ++adds;
    Checked(base::OnceCallback<bool()>([this, form = std::move(form)]() mutable {
      if (std::ranges::any_of(rows, [&](const StoredCredential& row) {
            return SameKey(row, form) || (!row.blocked_by_user && !row.federation_origin.IsValid() &&
                                          SameOriginAndUsername(row, form));
          })) {
        return false;
      }
      Insert(std::move(form));
      return true;
    }), std::move(completion));
  }

  void RemoveLoginsIfUnchangedAsync(std::vector<StoredCredential> forms,
                                     base::OnceCallback<void(bool)> completion) override {
    ++removes;
    Checked(base::OnceCallback<bool()>([this, forms = std::move(forms)]() mutable {
      const auto matches = [&](const StoredCredential& row) {
        return !row.blocked_by_user && !row.federation_origin.IsValid() &&
               SameOriginAndUsername(row, forms.front());
      };
      if (std::ranges::count_if(rows, matches) != static_cast<std::ptrdiff_t>(forms.size()) ||
          !std::ranges::all_of(forms, [&](const StoredCredential& form) {
            return std::ranges::any_of(rows, [&](const StoredCredential& row) {
              return matches(row) && SameKey(row, form) &&
                     row.primary_key == form.primary_key &&
                     row.date_password_modified == form.date_password_modified &&
                     row.password_value == form.password_value;
            });
          })) {
        return false;
      }
      std::erase_if(rows, matches);
      return true;
    }), std::move(completion));
  }

 private:
  void Insert(StoredCredential row) {
    row.primary_key = StoredCredential::PrimaryKey{next_primary_key_++};
    rows.push_back(std::move(row));
  }

  int next_primary_key_ = 1;

  using OnceWrite = base::OnceClosure;

  void Checked(base::OnceCallback<bool()> write, base::OnceCallback<void(bool)> completion) {
    Runner().PostTask(FROM_HERE, base::OnceClosure([this, write = std::move(write),
                                                    completion = std::move(completion)]() mutable {
      if (before_write) std::exchange(before_write, nullptr)(*this);
      const bool applied = drops_writes || std::move(write).Run();
      std::move(completion).Run(applied);
    }));
  }

  void Write(OnceWrite write, base::OnceClosure completion) {
    Runner().PostTask(FROM_HERE, base::OnceClosure([this, write = std::move(write),
                                                    completion = std::move(completion)]() mutable {
      if (before_write) std::exchange(before_write, nullptr)(*this);
      if (!drops_writes) std::move(write).Run();
      std::move(completion).Run();
    }));
  }
};

}

namespace password_manager {
PasswordStoreBuiltInBackend* PasswordStoreBuiltInBackend::FromStore(PasswordStoreInterface* store) {
  auto* fake = static_cast<FakeStore*>(store);
  return fake && fake->has_backend ? fake : nullptr;
}
}

namespace {

struct World {
  Profile profile;
  std::shared_ptr<FakeStore> profile_store = std::make_shared<FakeStore>();
  std::shared_ptr<FakeStore> account_store = std::make_shared<FakeStore>();
  World() {
    profile.profile_store = profile_store;
    profile.account_store = account_store;
  }
  ~World() {
    for (auto& [key, state] : profile.states) state->WillBeDestroyed();
    profile.states.clear();
    Runner().RunAll();
    base::OneShotTimer::running.clear();
  }
};

ardia::Outcome Replace(World& world, const std::string& origin, const std::string& username,
                       std::optional<std::string> password, std::optional<std::string> expected = std::nullopt,
                       bool run = true, bool report_partial = false,
                       std::map<std::string, std::string> revisions = {}, bool replace_receipts = false) {
  ardia::Outcome outcome;
  ardia::Call call(&world.profile, {{"origin", origin}, {"username", username},
                                    {"reportPartial", report_partial ? "true" : "false"},
                                    {"replaceReceipts", replace_receipts ? "true" : "false"}}, std::move(password), &outcome,
                   std::move(expected), std::move(revisions));
  ac_passwords_replace(call);
  if (run) Runner().RunAll();
  return outcome;
}

const StoredCredential* Find(const FakeStore& store, const std::string& realm, const std::u16string& username,
                             const std::u16string& element = u"") {
  const StoredCredential* found = nullptr;
  for (const StoredCredential& row : store.rows) {
    if (row.signon_realm == realm && row.username_value == username && row.username_element == element) {
      assert(!found);
      found = &row;
    }
  }
  return found;
}

std::u16string PasswordOf(const FakeStore& store, const std::string& realm, const std::u16string& username,
                          const std::u16string& element = u"") {
  const StoredCredential* row = Find(store, realm, username, element);
  assert(row);
  return row->password_value.value();
}

void Ok(const ardia::Outcome& outcome) {
  if (outcome.replies != 1 || !outcome.ok) {
    std::fprintf(stderr, "expected ok, got %d replies: %s\n", outcome.replies, outcome.error.c_str());
  }
  assert(outcome.replies == 1 && outcome.ok);
}

void Failed(const ardia::Outcome& outcome, const std::string& error) {
  assert(outcome.replies == 1 && !outcome.ok);
  if (outcome.error != error) std::fprintf(stderr, "expected %s, got %s\n", error.c_str(), outcome.error.c_str());
  assert(outcome.error == error);
}

void GroupedRealmsKeepTheirOwnPasswords() {
  World world;
  world.profile_store->Seed({{"https://a.example.com/", u"me", u"shared"}, {"https://b.example.com/", u"me", u"shared"}});
  Ok(Replace(world, "https://a.example.com", "me", "fresh-a", "shared"));
  assert(world.profile_store->rows.size() == 2);
  assert(PasswordOf(*world.profile_store, "https://a.example.com/", u"me") == u"fresh-a");
  assert(PasswordOf(*world.profile_store, "https://b.example.com/", u"me") == u"shared");
  const StoredCredential* a = Find(*world.profile_store, "https://a.example.com/", u"me");
  assert(a->password_issues.empty() && !a->date_password_modified.is_null());
  assert(!Find(*world.profile_store, "https://b.example.com/", u"me")->password_issues.empty());
  Ok(Replace(world, "https://b.example.com", "me", "fresh-b", "shared"));
  assert(world.profile_store->rows.size() == 2);
  assert(world.profile_store->adds == 0);
  assert(PasswordOf(*world.profile_store, "https://a.example.com/", u"me") == u"fresh-a");
  assert(PasswordOf(*world.profile_store, "https://b.example.com/", u"me") == u"fresh-b");
}

void EveryFormOfTheLoginChanges() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old", false, false, u"", "https://a.test/login"},
                             {"https://a.test/", u"me", u"old", false, false, u"email", "https://a.test/signin"},
                             {"https://a.test/", u"you", u"other"}});
  Ok(Replace(world, "https://a.test", "me", "new", "old"));
  assert(world.profile_store->rows.size() == 3);
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"new");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me", u"email") == u"new");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"you") == u"other");
}

void MissingLoginIsAddedToTheProfileStore() {
  World world;
  world.profile_store->Seed({{"https://b.test/", u"me", u"kept"}});
  Ok(Replace(world, "https://a.test", "me", "added"));
  assert(world.profile_store->adds == 1 && world.profile_store->rows.size() == 2);
  const StoredCredential* added = Find(*world.profile_store, "https://a.test/", u"me");
  assert(added && added->password_value.value() == u"added");
  assert(added->url == GURL("https://a.test/"));
  assert(added->type == PasswordForm::Type::kManuallyAdded);
  assert(added->in_store == PasswordForm::Store::kProfileStore);
  assert(added->scheme == PasswordForm::Scheme::kHtml);
  assert(!added->date_created.is_null() && added->date_created == added->date_password_modified);
  assert(PasswordOf(*world.profile_store, "https://b.test/", u"me") == u"kept");
}

void NonAsciiLoginsKeepTheirText() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"jöse", u"old"}});
  Ok(Replace(world, "https://a.test", "jöse", "pässwörd 日本 🔑", "old"));
  assert(world.profile_store->rows.size() == 1);
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"jöse") == u"pässwörd 日本 🔑");
}

void NonCanonicalOriginsAreRefused() {
  World world;
  for (const char* origin : {"https://A.test", "https://a.test?x=1", "https://a.test/"}) {
    Failed(Replace(world, origin, "me", "new"), "origin and password required");
  }
  assert(world.profile_store->reads == 0);
}

void SamePasswordWritesNothing() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"same"}});
  Ok(Replace(world, "https://a.test", "me", "same", "same"));
  assert(world.profile_store->adds == 0 && world.profile_store->updates == 0);
  assert(!Find(*world.profile_store, "https://a.test/", u"me")->password_issues.empty());
}

void BlockedAndFederatedEntriesAreLeftAlone() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"", u"", true}, {"https://a.test/", u"fed", u"", false, true}});
  Ok(Replace(world, "https://a.test", "me", "pw"));
  assert(world.profile_store->rows.size() == 3);
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"pw");
  Failed(Replace(world, "https://a.test", "", "pw"), "A blocked or federated entry holds this login");
  Failed(Replace(world, "https://a.test", "fed", "pw"), "A blocked or federated entry holds this login");
  assert(world.profile_store->rows.size() == 3);
  assert(Find(*world.profile_store, "https://a.test/", u"")->blocked_by_user);
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"") == u"");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"fed") == u"");
  assert(Find(*world.profile_store, "https://a.test/", u"fed")->federation_origin.IsValid());
}

void BlockedEntryWithAnotherKeyDoesNotStopTheAdd() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"", u"", true, false, u"user", "https://a.test/form"}});
  Ok(Replace(world, "https://a.test", "", "pw"));
  assert(world.profile_store->rows.size() == 2);
  assert(Find(*world.profile_store, "https://a.test/", u"", u"user")->blocked_by_user);
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"") == u"pw");
}

void AccountOnlyLoginChangesWhereItLives() {
  World world;
  world.account_store->Seed({{"https://a.test/", u"me", u"account"}});
  Ok(Replace(world, "https://a.test", "me", "synced", "account"));
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"synced");
  assert(world.account_store->rows.size() == 1 && world.account_store->updates == 1);
  assert(!Find(*world.profile_store, "https://a.test/", u"me"));
  assert(world.profile_store->adds == 0 && world.profile_store->updates == 0);
}

void SameLoginInBothStoresChangesInBoth() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"shared"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"shared"},
                             {"https://a.test/", u"me", u"shared", false, false, u"email", "https://a.test/in"}});
  Ok(Replace(world, "https://a.test", "me", "again", "shared"));
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"again");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"again");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me", u"email") == u"again");
  assert(world.profile_store->adds == 0 && world.account_store->adds == 0);
  assert(world.profile_store->updates == 1 && world.account_store->updates == 1);
}

void DivergentPasswordsKeepTheOneThatWasNotSynced() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"profile"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"account"},
                             {"https://a.test/", u"me", u"profile", false, false, u"email", "https://a.test/in"}});
  Ok(Replace(world, "https://a.test", "me", "synced", "profile"));
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"synced");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me", u"email") == u"synced");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"account");
  assert(world.account_store->rows.size() == 2 && world.account_store->adds == 0);
}

void NewerCopyEditedAfterTheReadRemainsNewest() {
  for (bool account_edited : {false, true}) {
    World world;
    world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
    world.account_store->Seed({{"https://a.test/", u"me", u"old"}});
    FakeStore& edited = account_edited ? *world.account_store : *world.profile_store;
    FakeStore& expected = account_edited ? *world.profile_store : *world.account_store;
    expected.rows.front().date_password_modified = base::Time::Now();
    edited.rows.front().password_value = PasswordString(std::u16string(u"user edit"));
    edited.rows.front().date_password_modified = base::Time::Now();

    Failed(Replace(world, "https://a.test", "me", "synced", "old"), "The login changed while it was being saved");
    assert(PasswordOf(edited, "https://a.test/", u"me") == u"user edit");
    assert(PasswordOf(expected, "https://a.test/", u"me") == u"old");
  }
}

void TiedCopiesKeepTheProfileStoreFirst() {
  for (bool profile_edited : {true, false}) {
    World world;
    world.profile_store->Seed({{"https://a.test/", u"me", profile_edited ? u"edited" : u"old"}});
    world.account_store->Seed({{"https://a.test/", u"me", profile_edited ? u"old" : u"edited"}});
    const base::Time tied = base::Time::Now();
    world.profile_store->rows.front().date_password_modified = tied;
    world.account_store->rows.front().date_password_modified = tied;

    auto reply = Replace(world, "https://a.test", "me", "synced", "old");
    if (profile_edited) {
      Failed(reply, "The login changed while it was being saved");
      assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"edited");
      assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"old");
    } else {
      Ok(reply);
      assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"synced");
      assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"edited");
    }
  }
}

void ANewerEmptyPasswordDoesNotBlockAReplacement() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u""}});
  world.profile_store->rows.front().date_created = base::Time::Now();
  world.account_store->rows.front().date_created = base::Time::Now();

  Ok(Replace(world, "https://a.test", "me", "synced", "old"));
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"synced");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me").empty());
}

void SlashlessRealmEditRefusesAStaleReplacement() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test", u"me", u"edited"}});
  world.profile_store->rows.front().date_created = base::Time::Now();
  world.account_store->rows.front().date_created = base::Time::Now();

  Failed(Replace(world, "https://a.test", "me", "synced", "old"), "The login changed while it was being saved");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"old");
  Ok(Replace(world, "https://a.test", "me", "synced", "edited"));
  assert(PasswordOf(*world.account_store, "https://a.test", u"me") == u"synced");
}

void SkippedAccountRowChangesReturnTheCommittedProfileRevision() {
  for (bool recreated : {false, true}) {
    World world;
    world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
    world.account_store->Seed({{"https://a.test/", u"me", u"new"}});
    const auto now = base::Time::now;
    base::Time::now = now + 10;
    world.account_store->rows.front().date_password_modified = base::Time::Now();
    world.profile_store->rows.front().date_password_modified = base::Time::Now();
    auto account = world.account_store;
    world.profile_store->before_write = [account, now, recreated](FakeStore&) {
      if (recreated) {
        account->rows.front().primary_key = StoredCredential::PrimaryKey{900};
      } else {
        base::Time::now = now;
        account->rows.front().password_value = PasswordString(std::u16string(u"local"));
        account->rows.front().date_password_modified = base::Time::Now();
      }
    };

    const auto outcome = Replace(world, "https://a.test", "me", "new", "old", true, true);
    Ok(outcome);
    assert(outcome.json.starts_with("{\"partial\":[\"p:1:"));
    assert(PasswordOf(*account, "https://a.test/", u"me") == (recreated ? u"new" : u"local"));
    assert(account->updates == 0);
    assert(world.profile_store->updates == 1);
    base::Time::now = now + 30;
  }
}

void SkippedAccountRowWithTheRequestedPasswordNeedsNoWrite() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"new"}});
  world.account_store->rows.front().date_password_modified = base::Time::Now();
  world.profile_store->rows.front().date_password_modified = base::Time::Now();

  const auto outcome = Replace(world, "https://a.test", "me", "new", "old", true, true);
  Ok(outcome);
  assert(outcome.json.empty());
  assert(world.account_store->updates == 0);
  assert(world.profile_store->updates == 1);
}

void FakeStoreDoesNotReuseAnExistingRowId() {
  FakeStore store;
  store.Seed({{"https://a.test/", u"first", u"old"},
              {"https://a.test/", u"second", u"old"}});
  store.rows.erase(store.rows.begin());
  const auto existing = store.rows.front().primary_key;
  store.Seed({{"https://a.test/", u"third", u"old"}});
  assert(existing && store.rows.back().primary_key &&
         existing != store.rows.back().primary_key);
}

void ClockRollbackDoesNotBuryAReplacement() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"older"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"old"}});
  const auto before = base::Time::now;
  world.profile_store->rows.front().date_created = base::Time::Now();
  const auto newest = base::Time::Now();
  world.account_store->rows.front().date_created = newest;
  base::Time::now = before - 10;

  Failed(Replace(world, "https://a.test", "me", "synced", "old"), "The login changed while it was being saved");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"old");
  base::Time::now = before + 10;
  Ok(Replace(world, "https://a.test", "me", "synced", "old"));
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"synced");
  assert(world.account_store->rows.front().date_password_modified >= newest);
}

void ClockRollbackLeavesConcurrentProfileEditAheadOfPartialWrite() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"old"}});
  const auto before = base::Time::now;
  world.profile_store->rows.front().date_password_modified = base::Time::Now();
  world.account_store->rows.front().date_password_modified = base::Time::Now();
  base::Time::now = before - 10;
  world.profile_store->before_write = [](FakeStore& store) {
    store.rows.front().password_value = PasswordString(std::u16string(u"local"));
    store.rows.front().date_password_modified = base::Time::Now();
  };

  const auto outcome = Replace(world, "https://a.test", "me", "synced", "old", true, true);
  Ok(outcome);
  assert(outcome.json.starts_with("{\"partial\":[\"a:1:"));
  assert(outcome.json.find("p:") == std::string::npos);
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"synced");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"local");
  assert(world.profile_store->rows.front().date_password_modified >
         world.account_store->rows.front().date_password_modified);
  base::Time::now = before + 10;
}

void LoginThatNoLongerHoldsTheExpectedPasswordIsLeftAlone() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"edited"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"account"}});
  Failed(Replace(world, "https://a.test", "me", "synced", "profile"), "The login changed while it was being saved");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"edited");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"account");
  assert(world.profile_store->updates == 0 && world.account_store->updates == 0);
  assert(world.profile_store->adds == 0 && world.account_store->adds == 0);
}

void NewLoginThatIsAlreadyHereIsLeftAlone() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"profile"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"account"}});
  Failed(Replace(world, "https://a.test", "me", "again"), "The login changed while it was being saved");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"profile");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"account");
  assert(world.profile_store->adds == 0 && world.account_store->adds == 0);
  assert(world.profile_store->updates == 0 && world.account_store->updates == 0);
}

void NewLoginAlreadyHereWithTheSamePasswordWritesNothing() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"same"}});
  Ok(Replace(world, "https://a.test", "me", "same"));
  assert(world.profile_store->adds == 0 && world.profile_store->updates == 0);
}

void LoginDeletedBeforeTheReplaceIsNotAddedBack() {
  World world;
  world.profile_store->Seed({{"https://b.test/", u"me", u"kept"}});
  Failed(Replace(world, "https://a.test", "me", "synced", "old"), "The login changed while it was being saved");
  assert(world.profile_store->adds == 0 && world.profile_store->rows.size() == 1);
  assert(!Find(*world.profile_store, "https://a.test/", u"me"));
}

void ProfileLoginLeavesTheAccountStoreAlone() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"profile"}});
  world.account_store->Seed({{"https://a.test/", u"you", u"theirs"}});
  Ok(Replace(world, "https://a.test", "me", "fresh", "profile"));
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"fresh");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"you") == u"theirs");
  assert(world.account_store->adds == 0 && world.account_store->updates == 0);
}

void AccountStoreThatDropsTheChangeFails() {
  World world;
  world.account_store->Seed({{"https://a.test/", u"me", u"account"}});
  world.account_store->drops_writes = true;
  Failed(Replace(world, "https://a.test", "me", "new", "account"), "The login changed while it was being saved");
  assert(!Find(*world.profile_store, "https://a.test/", u"me"));
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"account");
}

void MissingAccountStoreUsesTheProfileStore() {
  World world;
  world.profile.account_store = nullptr;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  Ok(Replace(world, "https://a.test", "me", "new", "old"));
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"new");
  Ok(Replace(world, "https://b.test", "me", "added"));
  assert(PasswordOf(*world.profile_store, "https://b.test/", u"me") == u"added");
}

void LoginDeletedDuringTheWriteStaysDeleted() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.profile_store->before_write = [](FakeStore& store) { store.rows.clear(); };
  Failed(Replace(world, "https://a.test", "me", "new", "old"), "The login changed while it was being saved");
  assert(world.profile_store->updates == 1 && world.profile_store->adds == 0);
  assert(world.profile_store->rows.empty());
}

void CopyInTheOtherStoreDoesNotStandInForTheOneWritten() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"remote"}});
  world.profile_store->before_write = [](FakeStore& store) { store.rows.clear(); };
  Failed(Replace(world, "https://a.test", "me", "remote", "old"), "The login changed while it was being saved");
  assert(world.profile_store->rows.empty() && world.profile_store->adds == 0);
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"remote");
}

void EditToTheSameFormDuringTheWriteIsKept() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.profile_store->before_write = [](FakeStore& store) {
    store.rows.front().password_value = PasswordString(std::u16string(u"edited"));
  };
  Failed(Replace(world, "https://a.test", "me", "new", "old"), "The login changed while it was being saved");
  assert(world.profile_store->rows.size() == 1);
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"edited");
}

void LoginAddedHereDuringTheAddIsKept() {
  World world;
  world.profile_store->before_write = [](FakeStore& store) { store.Seed({{"https://a.test/", u"me", u"local"}}); };
  Failed(Replace(world, "https://a.test", "me", "synced"), "The login changed while it was being saved");
  assert(world.profile_store->rows.size() == 1);
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"local");
}

void NeverSaveEntryAddedDuringTheAddIsKept() {
  World world;
  world.profile_store->before_write = [](FakeStore& store) { store.Seed({{"https://a.test/", u"", u"", true}}); };
  Failed(Replace(world, "https://a.test", "", "synced"), "The login changed while it was being saved");
  assert(world.profile_store->rows.size() == 1);
  assert(Find(*world.profile_store, "https://a.test/", u"")->blocked_by_user);
}

void MetadataEditedDuringTheWriteIsKept() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.profile_store->before_write = [](FakeStore& store) {
    store.rows.front().type = PasswordForm::Type::kManuallyAdded;
  };
  Ok(Replace(world, "https://a.test", "me", "new", "old"));
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"new");
  assert(Find(*world.profile_store, "https://a.test/", u"me")->type == PasswordForm::Type::kManuallyAdded);
}

void AccountEditDuringTheWriteStopsBeforeTheProfileStore() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->before_write = [](FakeStore& store) {
    store.rows.front().password_value = PasswordString(std::u16string(u"edited"));
  };
  Failed(Replace(world, "https://a.test", "me", "new", "old"), "The login changed while it was being saved");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"edited");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"old");
  assert(world.profile_store->updates == 0);
}

void ProfileRefusalLeavesTheLocalEditNewest() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.profile_store->before_write = [](FakeStore& store) {
    store.rows.front().password_value = PasswordString(std::u16string(u"edited"));
    store.rows.front().date_password_modified = base::Time::Now();
  };
  Failed(Replace(world, "https://a.test", "me", "new", "old"), "The login changed while it was being saved");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"edited");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"new");
  const StoredCredential* account = Find(*world.account_store, "https://a.test/", u"me");
  const StoredCredential* profile = Find(*world.profile_store, "https://a.test/", u"me");
  assert(account->date_password_modified < profile->date_password_modified);
  assert(world.account_store->removes == 0 && world.account_store->updates == 1);
}

void EditsMadeDuringTheWriteStay() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"old"}});
  FakeStore* account = world.account_store.get();
  world.profile_store->before_write = [account](FakeStore& store) {
    store.rows.front().password_value = PasswordString(std::u16string(u"edited"));
    account->rows.front().password_value = PasswordString(std::u16string(u"also edited"));
  };
  Failed(Replace(world, "https://a.test", "me", "new", "old"), "The login changed while it was being saved");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"also edited");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"edited");
}

void LoginAddedToTheAccountStoreDuringTheAddIsReported() {
  World world;
  FakeStore* account = world.account_store.get();
  world.profile_store->before_write = [account](FakeStore&) { account->Seed({{"https://a.test/", u"me", u"local"}}); };
  Failed(Replace(world, "https://a.test", "me", "synced"), "The login changed while it was being saved");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"local");
  assert(world.profile_store->removes == 0);
}

ardia::Outcome RemoveSynced(World& world, const std::string& origin, const std::string& username,
                            std::optional<std::string> expected,
                            std::map<std::string, std::string> revisions = {}) {
  ardia::Outcome outcome;
  ardia::Call call(&world.profile, {{"origin", origin}, {"username", username}}, std::nullopt, &outcome,
                   std::move(expected), std::move(revisions));
  ac_passwords_remove_synced(call);
  Runner().RunAll();
  return outcome;
}

void ANewDownloadCanReplaceOnlyTheConfirmedRemainingRow() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.profile_store->before_write = [](FakeStore& store) { store.rows.clear(); };
  const auto outcome = Replace(world, "https://a.test", "me", "partial", "old", true, true);
  Ok(outcome);
  const std::string revision = ardia::PasswordLoginRevision(world.account_store->rows.front(), true);
  assert(outcome.json.find(revision) != std::string::npos);
  const std::map<std::string, std::string> revisions{{revision, "partial"}};

  Failed(Replace(world, "https://a.test", "me", "new", "old", true, false, revisions),
         "The login changed while it was being saved");
  world.account_store->before_write = [](FakeStore& store) {
    store.rows.front().primary_key = StoredCredential::PrimaryKey{2};
  };
  Failed(Replace(world, "https://a.test", "me", "new", "old", true, false, revisions, true),
         "The login changed while it was being saved");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"partial");

  world.account_store->rows.front().primary_key = StoredCredential::PrimaryKey{1};
  Ok(Replace(world, "https://a.test", "me", "new", "old", true, true, revisions, true));
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"new");
  assert(world.profile_store->rows.empty());
}

void LaterDownloadsUseOnlyTheReceivedPartialRevision() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"old"}});
  const auto before = base::Time::now;
  world.profile_store->before_write = [before](FakeStore& store) {
    base::Time::now = before - 100;
    store.rows.front().password_value = PasswordString(std::u16string(u"edited"));
    store.rows.front().date_password_modified = base::Time::Now();
  };
  const auto outcome = Replace(world, "https://a.test", "me", "partial", "old", true, true);
  Ok(outcome);
  assert(outcome.json.starts_with("{\"partial\":[\"a:1:"));
  const std::string revision = ardia::PasswordLoginRevision(world.account_store->rows.front(), true);
  assert(outcome.json.find(revision) != std::string::npos);
  const std::map<std::string, std::string> revisions{{revision, "partial"}};
  Failed(Replace(world, "https://a.test", "me", "new", "edited"),
         "The login changed while it was being saved");
  Ok(Replace(world, "https://a.test", "me", "new", "edited", true, true, revisions));
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"new");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"partial");

  world.account_store->before_write = [](FakeStore& store) {
    store.rows.front().primary_key = StoredCredential::PrimaryKey{2};
  };
  Failed(RemoveSynced(world, "https://a.test", "me", "new", revisions),
         "The login changed while it was being saved");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"new");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"partial");
  world.account_store->rows.front().primary_key = StoredCredential::PrimaryKey{1};
  Ok(RemoveSynced(world, "https://a.test", "me", "new", revisions));
  assert(world.profile_store->rows.empty());
  assert(world.account_store->rows.empty());
  base::Time::now = before + 10;
}

void SyncedDeletionRemovesEveryCopyHoldingTheSyncedPassword() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"synced"}, {"https://a.test/", u"you", u"other"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"synced"},
                             {"https://a.test/", u"me", u"synced", false, false, u"email", "https://a.test/in"}});
  Ok(RemoveSynced(world, "https://a.test", "me", "synced"));
  assert(!Find(*world.profile_store, "https://a.test/", u"me"));
  assert(world.account_store->rows.empty());
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"you") == u"other");
}

void SyncedDeletionLeavesALocalEdit() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"synced"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"edited"}});
  Failed(RemoveSynced(world, "https://a.test", "me", "synced"), "The login changed while it was being saved");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"synced");
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"edited");
  assert(world.profile_store->removes == 0 && world.account_store->removes == 0);
}

void SyncedDeletionUsesOneBatchForBothRealmSpellings() {
  World world;
  world.account_store->Seed({{"https://a.test/", u"me", u"old"},
                             {"https://a.test", u"me", u"old"}});
  world.profile_store->Seed({{"https://a.test", u"me", u"old"}});
  Ok(RemoveSynced(world, "https://a.test", "me", "old"));
  assert(world.account_store->removes == 1 && world.account_store->rows.empty());
  assert(world.profile_store->removes == 1 && world.profile_store->rows.empty());
}

void SyncedDeletionRacedByAnEditKeepsTheEdit() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"synced"}});
  world.profile_store->before_write = [](FakeStore& store) {
    store.rows.front().password_value = PasswordString(std::u16string(u"edited"));
  };
  Failed(RemoveSynced(world, "https://a.test", "me", "synced"), "The login changed while it was being saved");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"edited");
}

void SyncedDeletionLeavesEveryFormWhenOneChanges() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"synced"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"synced"},
                             {"https://a.test/", u"me", u"synced", false, false, u"email", "https://a.test/in"}});
  world.account_store->before_write = [](FakeStore& store) {
    store.rows.back().password_value = PasswordString(std::u16string(u"edited"));
  };
  Failed(RemoveSynced(world, "https://a.test", "me", "synced"), "The login changed while it was being saved");
  assert(world.account_store->rows.size() == 2);
  assert(world.account_store->rows.front().password_value == u"synced");
  assert(world.account_store->rows.back().password_value == u"edited");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"synced");
}

void SyncedDeletionOfAMissingLoginIsDone() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"", u"", true}});
  Ok(RemoveSynced(world, "https://a.test", "me", "synced"));
  assert(world.profile_store->rows.size() == 1 && world.profile_store->removes == 0);
  Failed(RemoveSynced(world, "https://a.test", "me", std::nullopt), "origin and password required");
}

void MissingProfileBackendFailsBeforeAnyWrite() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.account_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.profile_store->has_backend = false;
  Failed(Replace(world, "https://a.test", "me", "new", "old"), "no password store");
  assert(world.account_store->updates == 0 && world.profile_store->updates == 0);
  assert(PasswordOf(*world.account_store, "https://a.test/", u"me") == u"old");
}

void StoreWithoutItsBackendFails() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.profile_store->has_backend = false;
  Failed(Replace(world, "https://a.test", "me", "new", "old"), "no password store");
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"old");
}

void ConcurrentChangeIsKept() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.profile_store->before_write = [](FakeStore& store) {
    store.rows.clear();
    store.Seed({{"https://a.test/", u"me", u"racing", false, false, u"", "https://a.test/other"}});
  };
  Failed(Replace(world, "https://a.test", "me", "new", "old"), "The login changed while it was being saved");
  assert(world.profile_store->rows.size() == 1);
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"racing");
}

void StoreThatNeverTakesTheChangeFails() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  world.profile_store->drops_writes = true;
  const int delayed = Runner().delayed();
  Failed(Replace(world, "https://a.test", "me", "new", "old"), "The login changed while it was being saved");
  assert(Runner().delayed() == delayed);
  assert(PasswordOf(*world.profile_store, "https://a.test/", u"me") == u"old");
}

void UnreadableAndSilentStoresFail() {
  for (bool profile_fails : {false, true}) {
    for (bool account_fails : {false, true}) {
      if (!profile_fails && !account_fails) continue;
      World world;
      world.profile_store->fails = profile_fails;
      world.account_store->fails = account_fails;
      Failed(Replace(world, "https://a.test", "me", "new"), "unreadable");
      Failed(RemoveSynced(world, "https://a.test", "me", "old"), "unreadable");
      for (const auto& store : {world.profile_store, world.account_store}) {
        store->Seed({{"https://a.test/", u"me", u"old"}});
      }
      Failed(Replace(world, "https://a.test", "me", "new", "old"), "unreadable");
      Failed(RemoveSynced(world, "https://a.test", "me", "old"), "unreadable");
      for (const auto& store : {world.profile_store, world.account_store}) {
        assert(store->adds == 0 && store->updates == 0 && store->removes == 0);
      }
    }
  }
  {
    World world;
    world.profile_store->answers = false;
    ardia::Outcome outcome = Replace(world, "https://a.test", "me", "new");
    assert(outcome.replies == 0);
    assert(base::OneShotTimer::running.size() == 1);
    base::OneShotTimer::FireAll();
    Runner().RunAll();
    Failed(outcome, "The password store didn't answer");
  }
}

void ProfileTeardownAnswersOnce() {
  World world;
  world.profile_store->Seed({{"https://a.test/", u"me", u"old"}});
  ardia::Outcome outcome = Replace(world, "https://a.test", "me", "new", "old", false);
  assert(outcome.replies == 0);
  for (auto& [key, state] : world.profile.states) state->WillBeDestroyed();
  Failed(outcome, "closed");
  assert(base::OneShotTimer::running.empty());
  Runner().RunAll();
  assert(outcome.replies == 1);
  assert(world.profile_store->updates == 0);
}

void BadRequestsAreRefused() {
  World world;
  Failed(Replace(world, "https://a.test", "me", std::nullopt), "bad arguments");
  Failed(Replace(world, "https://a.test", "me", ""), "origin and password required");
  Failed(Replace(world, "https://a.test", "me", "pw", ""), "origin and password required");
  Failed(Replace(world, "", "me", "pw"), "origin and password required");
  Failed(Replace(world, "https://a.test/", "me", "pw"), "origin and password required");
  Failed(Replace(world, "https://a.test/path", "me", "pw"), "origin and password required");
  Failed(Replace(world, "HTTPS://A.test", "me", "pw"), "origin and password required");
#if !BUILDFLAG(IS_WIN)
  password_manager::features::kSkipUndecryptablePasswords.enabled = true;
  Failed(Replace(world, "https://a.test", "me", "pw"), "partial password reads");
  Failed(RemoveSynced(world, "https://a.test", "me", "pw"), "partial password reads");
  password_manager::features::kSkipUndecryptablePasswords.enabled = false;
#endif
  world.profile.profile_store = nullptr;
  Failed(Replace(world, "https://a.test", "me", "pw"), "no password store");
  assert(world.profile_store->reads == 0);
}

}

int main(int argc, char** argv) {
  assert(ac_passwords_replace_sensitive.max_bytes >= 2 * (4096 + 65536) + 2 * 2048 + 2 * 1024 + 256);
  password_manager::features::kSkipUndecryptablePasswords.enabled = BUILDFLAG(IS_WIN);
  const std::pair<const char*, void (*)()> scenarios[] = {
      {"GroupedRealmsKeepTheirOwnPasswords", &GroupedRealmsKeepTheirOwnPasswords},
      {"EveryFormOfTheLoginChanges", &EveryFormOfTheLoginChanges},
      {"MissingLoginIsAddedToTheProfileStore", &MissingLoginIsAddedToTheProfileStore},
      {"NonAsciiLoginsKeepTheirText", &NonAsciiLoginsKeepTheirText},
      {"NonCanonicalOriginsAreRefused", &NonCanonicalOriginsAreRefused},
      {"SamePasswordWritesNothing", &SamePasswordWritesNothing},
      {"BlockedAndFederatedEntriesAreLeftAlone", &BlockedAndFederatedEntriesAreLeftAlone},
      {"BlockedEntryWithAnotherKeyDoesNotStopTheAdd", &BlockedEntryWithAnotherKeyDoesNotStopTheAdd},
      {"AccountOnlyLoginChangesWhereItLives", &AccountOnlyLoginChangesWhereItLives},
      {"SameLoginInBothStoresChangesInBoth", &SameLoginInBothStoresChangesInBoth},
      {"DivergentPasswordsKeepTheOneThatWasNotSynced", &DivergentPasswordsKeepTheOneThatWasNotSynced},
      {"NewerCopyEditedAfterTheReadRemainsNewest", &NewerCopyEditedAfterTheReadRemainsNewest},
      {"TiedCopiesKeepTheProfileStoreFirst", &TiedCopiesKeepTheProfileStoreFirst},
      {"ANewerEmptyPasswordDoesNotBlockAReplacement", &ANewerEmptyPasswordDoesNotBlockAReplacement},
      {"SlashlessRealmEditRefusesAStaleReplacement", &SlashlessRealmEditRefusesAStaleReplacement},
      {"SkippedAccountRowChangesReturnTheCommittedProfileRevision", &SkippedAccountRowChangesReturnTheCommittedProfileRevision},
      {"SkippedAccountRowWithTheRequestedPasswordNeedsNoWrite", &SkippedAccountRowWithTheRequestedPasswordNeedsNoWrite},
      {"FakeStoreDoesNotReuseAnExistingRowId", &FakeStoreDoesNotReuseAnExistingRowId},
      {"ClockRollbackDoesNotBuryAReplacement", &ClockRollbackDoesNotBuryAReplacement},
      {"ClockRollbackLeavesConcurrentProfileEditAheadOfPartialWrite", &ClockRollbackLeavesConcurrentProfileEditAheadOfPartialWrite},
      {"LoginThatNoLongerHoldsTheExpectedPasswordIsLeftAlone", &LoginThatNoLongerHoldsTheExpectedPasswordIsLeftAlone},
      {"NewLoginThatIsAlreadyHereIsLeftAlone", &NewLoginThatIsAlreadyHereIsLeftAlone},
      {"NewLoginAlreadyHereWithTheSamePasswordWritesNothing", &NewLoginAlreadyHereWithTheSamePasswordWritesNothing},
      {"LoginDeletedBeforeTheReplaceIsNotAddedBack", &LoginDeletedBeforeTheReplaceIsNotAddedBack},
      {"ProfileLoginLeavesTheAccountStoreAlone", &ProfileLoginLeavesTheAccountStoreAlone},
      {"AccountStoreThatDropsTheChangeFails", &AccountStoreThatDropsTheChangeFails},
      {"MissingAccountStoreUsesTheProfileStore", &MissingAccountStoreUsesTheProfileStore},
      {"LoginDeletedDuringTheWriteStaysDeleted", &LoginDeletedDuringTheWriteStaysDeleted},
      {"CopyInTheOtherStoreDoesNotStandInForTheOneWritten", &CopyInTheOtherStoreDoesNotStandInForTheOneWritten},
      {"EditToTheSameFormDuringTheWriteIsKept", &EditToTheSameFormDuringTheWriteIsKept},
      {"LoginAddedHereDuringTheAddIsKept", &LoginAddedHereDuringTheAddIsKept},
      {"NeverSaveEntryAddedDuringTheAddIsKept", &NeverSaveEntryAddedDuringTheAddIsKept},
      {"MetadataEditedDuringTheWriteIsKept", &MetadataEditedDuringTheWriteIsKept},
      {"AccountEditDuringTheWriteStopsBeforeTheProfileStore", &AccountEditDuringTheWriteStopsBeforeTheProfileStore},
      {"ProfileRefusalLeavesTheLocalEditNewest", &ProfileRefusalLeavesTheLocalEditNewest},
      {"EditsMadeDuringTheWriteStay", &EditsMadeDuringTheWriteStay},
      {"LoginAddedToTheAccountStoreDuringTheAddIsReported", &LoginAddedToTheAccountStoreDuringTheAddIsReported},
      {"ANewDownloadCanReplaceOnlyTheConfirmedRemainingRow", &ANewDownloadCanReplaceOnlyTheConfirmedRemainingRow},
      {"LaterDownloadsUseOnlyTheReceivedPartialRevision", &LaterDownloadsUseOnlyTheReceivedPartialRevision},
      {"SyncedDeletionRemovesEveryCopyHoldingTheSyncedPassword", &SyncedDeletionRemovesEveryCopyHoldingTheSyncedPassword},
      {"SyncedDeletionLeavesALocalEdit", &SyncedDeletionLeavesALocalEdit},
      {"SyncedDeletionUsesOneBatchForBothRealmSpellings", &SyncedDeletionUsesOneBatchForBothRealmSpellings},
      {"SyncedDeletionRacedByAnEditKeepsTheEdit", &SyncedDeletionRacedByAnEditKeepsTheEdit},
      {"SyncedDeletionLeavesEveryFormWhenOneChanges", &SyncedDeletionLeavesEveryFormWhenOneChanges},
      {"SyncedDeletionOfAMissingLoginIsDone", &SyncedDeletionOfAMissingLoginIsDone},
      {"MissingProfileBackendFailsBeforeAnyWrite", &MissingProfileBackendFailsBeforeAnyWrite},
      {"StoreWithoutItsBackendFails", &StoreWithoutItsBackendFails},
      {"ConcurrentChangeIsKept", &ConcurrentChangeIsKept},
      {"StoreThatNeverTakesTheChangeFails", &StoreThatNeverTakesTheChangeFails},
      {"UnreadableAndSilentStoresFail", &UnreadableAndSilentStoresFail},
      {"ProfileTeardownAnswersOnce", &ProfileTeardownAnswersOnce},
      {"BadRequestsAreRefused", &BadRequestsAreRefused},
  };
  int ran = 0;
  for (const auto& [name, scenario] : scenarios) {
    if (argc > 1 && std::strcmp(argv[1], name) != 0) continue;
    scenario();
    ++ran;
  }
  if (ran == 0) {
    std::fprintf(stderr, "no scenario named %s\n", argv[1]);
    return 1;
  }
  std::puts("passwords replace scenarios passed");
}
