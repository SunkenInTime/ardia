#include "fake_chromium.h"

AC_PROFILE_CALL(ac_component_extension_storage_read);

namespace {

using ardia::Answers;
using Result = extensions::StorageFrontend::GetResult;

int failures = 0;

void Expect(bool ok, const char* what) {
  if (!ok) {
    std::printf("FAIL %s\n", what);
    ++failures;
  }
}

struct World {
  World() {
    profile.enabled.by_id["blocker"] = {extensions::Location::kComponent};
    profile.enabled.by_id["installed"] = {extensions::Location::kInternal};
    profile.storage = &storage;
  }
  void Read(const std::string& id) {
    ardia::Call call(&profile, &answers, id);
    ac_component_extension_storage_read(call);
  }
  void Answer(Result result) {
    auto waiting = std::move(*storage.waiting);
    storage.waiting.reset();
    std::move(waiting).Run(std::move(result));
  }
  Answers answers;
  extensions::StorageFrontend storage;
  Profile profile;
};

void AStoredValueIsAnsweredLater() {
  World world;
  world.Read("blocker");
  Expect(world.answers.empty(), "the read waits for the storage sequence");
  Expect(world.storage.asked == std::vector<std::string>{"netWhitelist"}, "only the named key is read");
  world.Answer({{true}, base::DictValue().Set("netWhitelist", base::Value("[off]"))});
  Expect(world.answers == Answers{"value=[off]"}, "the stored value is answered as it is");
}

void AMissingKeyAnswersNull() {
  World world;
  world.Read("blocker");
  world.Answer({{true}, base::DictValue()});
  Expect(world.answers == Answers{"value=null"}, "a missing key answers null");
}

void AFailedReadAnswersAnError() {
  World world;
  world.Read("blocker");
  world.Answer({{false}, std::nullopt});
  Expect(world.answers == Answers{"error=the extension's storage could not be read"}, "a failed read is an error");
}

void AProfileClosedBeforeTheReadEndsAnswersAnError() {
  World world;
  world.Read("blocker");
  world.storage.waiting.reset();
  Expect(world.answers == Answers{"error=no reply"}, "a dropped read is answered once, as an error");
}

void OnlyAnEnabledComponentExtensionIsRead() {
  for (const char* id : {"installed", "unknown", ""}) {
    World world;
    world.Read(id);
    Expect(world.answers == Answers{"error=no such component extension"} && !world.storage.waiting,
           "storage of any other extension is refused");
  }
}

void AProfileWithoutStorageAnswersAnError() {
  World world;
  world.profile.storage = nullptr;
  world.Read("blocker");
  Expect(world.answers == Answers{"error=no extension storage in this profile"}, "no storage is an error");
}

}

int main() {
  AStoredValueIsAnsweredLater();
  AMissingKeyAnswersNull();
  AFailedReadAnswersAnError();
  AProfileClosedBeforeTheReadEndsAnswersAnError();
  OnlyAnEnabledComponentExtensionIsRead();
  AProfileWithoutStorageAnswersAnError();
  if (failures) {
    return 1;
  }
  std::printf("component extension storage scenarios passed\n");
  return 0;
}
