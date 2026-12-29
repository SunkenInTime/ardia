const GRACE_MS = 5_000;
let ending = false;

export function endSoon(code, grace = GRACE_MS) {
  if (ending) return false;
  ending = true;
  process.exitCode = code;
  process.once("exit", () => {
    process.exitCode = code;
  });
  setTimeout(() => process.exit(code), grace).unref();
  return true;
}
