(async (wanted) => {
  const ask = (message) => chrome.runtime.sendMessage(message);
  const until = async (check) => {
    for (let tries = 0; tries < 100; tries++) {
      try {
        if (await check()) return true;
      } catch {}
      await new Promise((done) => setTimeout(done, 50));
    }
    return false;
  };
  if (!(await until(() => ask({ what: "getFilteringModeDetails" })))) return "asleep";
  const same = (a, b) => a.length === b.length && a.every((value) => b.includes(value));
  const lists = await ask({ what: "getEnabledRulesets" });
  if (!same(lists, wanted.lists)) await ask({ what: "applyRulesets", enabledRulesets: wanted.lists });
  await ask({
    what: "setFilteringModeDetails",
    modes: { none: wanted.allowed, basic: [], optimal: ["all-urls"], complete: [] },
  });
  for (const [host] of (await ask({ what: "getAllCustomFilters" })) ?? [])
    if (!(host in wanted.hide)) await ask({ what: "removeAllCustomFilters", hostname: host });
  for (const [host, selectors] of Object.entries(wanted.hide)) {
    await ask({ what: "removeAllCustomFilters", hostname: host });
    await ask({ what: "addCustomFilters", hostname: host, selectors });
  }
  const text = (await ask({ what: "getSandboxFilters" })) ?? "";
  if (text.trim() !== wanted.text.trim()) await ask({ what: "setSandboxFilters", text: wanted.text });
  return "ready";
})
