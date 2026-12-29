export function liveCases(specs, taken = []) {
  const ids = new Set(taken);
  return specs.flatMap((spec) => {
    const eq = spec.indexOf("=");
    const url = spec.slice(eq + 1);
    if (eq <= 0 || !/^https?:\/\/[^/\s]+/.test(url)) throw new Error(`invalid --url "${spec}": expected <name>=<http(s) url>`);
    const page = spec.slice(0, eq);
    const cases = ["trackpad", "wheel"].map((src) => ({ id: `${page}/${src}`, page, src, url, noRaf: true }));
    const clash = cases.find((c) => ids.has(c.id) || [...ids].some((id) => id.split("/")[0] === page));
    if (clash) throw new Error(`invalid --url "${spec}": "${page}" is already a case name; pick another`);
    for (const c of cases) ids.add(c.id);
    return cases;
  });
}

export function navigationFailure(url, navigated) {
  if (!navigated) return `${url} didn't start to load`;
  if (navigated.errorText) return `${url} failed to load: ${navigated.errorText}`;
  return null;
}

export function pageLoadFailure(url, loaded) {
  return loaded ? null : `${url} didn't finish loading`;
}

export function liveLoadFailure(url, { loaded, location }) {
  if (!loaded) return pageLoadFailure(url, loaded);
  if (!/^https?:/.test(location ?? "")) return `${url} ended on ${location || "no page"}, not the site`;
  return null;
}
