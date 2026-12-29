const WAIT_VALUE_FLAGS = new Set(["--regex", "--flags", "--text", "-t", "--fn", "-f", "--url", "-u", "--load", "-l", "--state"]);
const WAIT_OPTIONAL_FLAGS = new Set(["--load", "-l"]);

export function valueLeftOut(next: string | undefined): boolean {
  return next === undefined || (next.startsWith("-") && next.length > 1);
}

export function waitTakesNext(name: string, next: string | undefined): boolean {
  if (!WAIT_VALUE_FLAGS.has(name) || next === undefined) return false;
  return !(WAIT_OPTIONAL_FLAGS.has(name) && valueLeftOut(next));
}
