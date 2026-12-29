// Copyright 2026 Ardia. Apache-2.0.

#include <algorithm>
#include <string>
#include <utility>

#include "base/strings/string_util.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/net/secure_dns_config.h"
#include "chrome/browser/net/secure_dns_util.h"
#include "chrome/browser/net/stub_resolver_config_reader.h"
#include "chrome/browser/net/system_network_context_manager.h"
#include "chrome/common/pref_names.h"
#include "components/country_codes/country_codes.h"
#include "components/prefs/pref_service.h"
#include "net/dns/public/dns_over_https_config.h"
#include "net/dns/public/doh_provider_entry.h"
#include "url/gurl.h"

namespace {

bool Managed(PrefService& state, SecureDnsConfig& config) {
  return config.management_mode() !=
             SecureDnsConfig::ManagementMode::kNoOverride ||
         !state.IsUserModifiablePreference(prefs::kDnsOverHttpsMode) ||
         !state.IsUserModifiablePreference(prefs::kDnsOverHttpsTemplates);
}

bool ValidAddress(const std::string& address) {
  if (address.size() > 4096 ||
      !base::StartsWith(address, "https://",
                        base::CompareCase::INSENSITIVE_ASCII) ||
      address.find_first_of("\\#") != std::string::npos ||
      std::ranges::any_of(
          address, [](unsigned char c) { return c <= 32 || c == 127; })) {
    return false;
  }
  GURL url(address);
  return url.is_valid() && url.SchemeIs("https") && !url.has_username() &&
         !url.has_password() &&
         net::DnsOverHttpsConfig::FromString(address).has_value();
}

}

AC_ARGS_CALL(ac_secure_dns) {
  auto out = call.TakeReply();
  auto* state = g_browser_process ? g_browser_process->local_state() : nullptr;
  if (!state) {
    return out.Error("no local state");
  }
  auto* reader = SystemNetworkContextManager::GetStubResolverConfigReader();
  auto config = reader->GetSecureDnsConfiguration(true);
  namespace dns = chrome_browser_net::secure_dns;
  base::ListValue providers;
  const auto* address = call.args().FindString("address");
  bool preset = false;
  for (const net::DohProviderEntry* entry : dns::SelectEnabledProviders(
           dns::ProvidersForCountry(net::DohProviderEntry::GetList(),
                                    country_codes::GetCurrentCountryID()))) {
    std::string value =
        net::DnsOverHttpsConfig({entry->doh_server_config}).ToString();
    preset = preset || (address && value == *address);
    providers.Append(
        base::DictValue().Set("name", entry->ui_name).Set("value", value));
  }
  bool invalid = false;
  if (const auto* mode = call.args().FindString("mode");
      mode && !Managed(*state, config)) {
    if (*mode == SecureDnsConfig::kModeSecure) {
      if (address && (preset || ValidAddress(*address))) {
        state->SetString(prefs::kDnsOverHttpsTemplates, *address);
        state->SetString(prefs::kDnsOverHttpsMode, *mode);
      } else {
        invalid = true;
      }
    } else if (*mode == SecureDnsConfig::kModeAutomatic ||
               *mode == SecureDnsConfig::kModeOff) {
      state->SetString(prefs::kDnsOverHttpsMode, *mode);
      state->SetString(prefs::kDnsOverHttpsTemplates, "");
    } else {
      return out.Error("invalid DNS mode");
    }
    config = reader->GetSecureDnsConfiguration(true);
  }
  out.Send(base::DictValue()
               .Set("mode", SecureDnsConfig::ModeToString(config.mode()))
               .Set("address", config.doh_servers().ToString())
               .Set("managed", Managed(*state, config))
               .Set("invalid", invalid)
               .Set("providers", std::move(providers)));
}
