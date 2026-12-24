// Copyright 2026 Ardia. Apache-2.0.

#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/memory/scoped_refptr.h"
#include "base/values.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/profiles/profile.h"
#include "extensions/browser/api/storage/storage_area_namespace.h"
#include "extensions/browser/api/storage/storage_frontend.h"
#include "extensions/browser/extension_registry.h"
#include "extensions/common/extension.h"
#include "extensions/common/manifest.h"

namespace ardia {
namespace {

void SendStored(Reply reply,
                std::string key,
                extensions::StorageFrontend::GetResult result) {
  if (!result.status.success || !result.data) {
    return reply.Error("the extension's storage could not be read");
  }
  std::optional<base::Value> value = result.data->Extract(key);
  reply.Send(base::DictValue().Set(
      "value", value ? std::move(*value) : base::Value()));
}

}
}

AC_PROFILE_CALL(ac_component_extension_storage_read) {
  extensions::ExtensionRegistry* registry =
      extensions::ExtensionRegistry::Get(call.profile());
  const extensions::Extension* extension =
      registry ? registry->enabled_extensions().GetByID(call.String("id"))
               : nullptr;
  if (!extension ||
      !extensions::Manifest::IsComponentLocation(extension->location())) {
    return call.TakeReply().Error("no such component extension");
  }
  extensions::StorageFrontend* storage =
      extensions::StorageFrontend::Get(call.profile());
  if (!storage) {
    return call.TakeReply().Error("no extension storage in this profile");
  }
  std::string key = call.String("key");
  std::vector<std::string> keys = {key};
  storage->GetValues(base::WrapRefCounted(extension),
                     extensions::StorageAreaNamespace::kLocal, std::move(keys),
                     base::BindOnce(&ardia::SendStored, call.TakeReply(),
                                    std::move(key)));
}
