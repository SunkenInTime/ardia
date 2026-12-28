import assert from "node:assert/strict";
import { test } from "node:test";
import { read, withoutComments } from "../lib/gpui-source.mjs";

test("Chromium's Secure DNS provider list supports wrapped pointers", () => {
  const source = withoutComments(read("engine/chromium/src/chrome/browser/ardia/ac_secure_dns.cc"));
  assert.match(source, /\bSelectEnabledProviders\s*\(/);
  assert.doesNotMatch(
    source,
    /for\s*\(\s*(?:const\s+)?auto\s*\*[^:;]*:\s*(?:\w+::)*(?:SelectEnabledProviders|ProvidersForCountry|DohProviderEntry::GetList)\s*\(/,
    "auto* cannot deduce a pointer from a raw_ptr element in DohProviderEntry::List",
  );
});

test("Secure DNS writes go through the local policy and Chromium template checks in safe order", () => {
  const source = withoutComments(read("engine/chromium/src/chrome/browser/ardia/ac_secure_dns.cc"));
  const policy = source.slice(source.indexOf("bool Managed("), source.indexOf("bool ValidAddress("));
  assert.match(policy, /management_mode\(\)\s*!=\s*SecureDnsConfig::ManagementMode::kNoOverride/);
  for (const pref of ["Mode", "Templates"]) {
    assert.ok(policy.includes(`!state.IsUserModifiablePreference(prefs::kDnsOverHttps${pref})`));
  }
  const validate = source.slice(source.indexOf("bool ValidAddress("), source.indexOf("AC_ARGS_CALL("));
  assert.match(validate, /url\.SchemeIs\("https"\)/);
  assert.match(validate, /net::DnsOverHttpsConfig::FromString\(address\)\.has_value\(\)/);
  const writes = (body) => [...body.matchAll(/state->SetString\(prefs::kDnsOverHttps(\w+), ([^)]*)\)/g)].map(([, pref, value]) => [pref, value]);
  const guarded = source.indexOf("mode && !Managed(*state, config)");
  const checked = source.indexOf("preset || ValidAddress(*address)", guarded);
  assert.ok(guarded > 0 && checked > guarded);
  assert.deepEqual(writes(source.slice(0, checked)), []);
  assert.deepEqual(writes(source.slice(checked)), [
    ["Templates", "*address"], ["Mode", "*mode"], ["Mode", "*mode"], ["Templates", '""'],
  ]);
});
