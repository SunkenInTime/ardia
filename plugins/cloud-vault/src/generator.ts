export const LOWER = "abcdefghijkmnopqrstuvwxyz";
export const UPPER = "ABCDEFGHJKLMNPQRSTUVWXYZ";
export const DIGITS = "23456789";
export const SYMBOLS = "!#$%&*+-=?@^_~";
export const MIN_LENGTH = 12;
export const MAX_LENGTH = 128;
export const DEFAULT_LENGTH = 20;

export type GeneratorOptions = { length?: number; upper?: boolean; digits?: boolean; symbols?: boolean };

export type RandomSource = (count: number) => Promise<Uint8Array>;

export async function uniformIndex(random: RandomSource, size: number): Promise<number> {
  if (!Number.isInteger(size) || size < 1 || size > 256) throw new Error("the alphabet must hold 1 to 256 characters");
  const limit = 256 - (256 % size);
  for (;;) {
    const batch = await random(16);
    for (const byte of batch) if (byte < limit) return byte % size;
  }
}

export async function generatePassword(random: RandomSource, options: GeneratorOptions = {}): Promise<string> {
  const length = options.length ?? DEFAULT_LENGTH;
  if (!Number.isInteger(length) || length < MIN_LENGTH || length > MAX_LENGTH) {
    throw new Error(`passwords are ${MIN_LENGTH} to ${MAX_LENGTH} characters`);
  }
  const classes = [LOWER];
  if (options.upper !== false) classes.push(UPPER);
  if (options.digits !== false) classes.push(DIGITS);
  if (options.symbols !== false) classes.push(SYMBOLS);
  const alphabet = classes.join("");
  const chars: string[] = [];
  for (const group of classes) chars.push(group[await uniformIndex(random, group.length)]);
  while (chars.length < length) chars.push(alphabet[await uniformIndex(random, alphabet.length)]);
  for (let index = chars.length - 1; index > 0; index--) {
    const swap = await uniformIndex(random, index + 1);
    [chars[index], chars[swap]] = [chars[swap], chars[index]];
  }
  return chars.join("");
}

export function strength(password: string): "weak" | "fair" | "strong" {
  let pool = 0;
  if (/[a-z]/.test(password)) pool += 26;
  if (/[A-Z]/.test(password)) pool += 26;
  if (/\d/.test(password)) pool += 10;
  if (/[^a-zA-Z\d]/.test(password)) pool += 32;
  const bits = password.length * Math.log2(Math.max(pool, 1));
  return bits >= 80 ? "strong" : bits >= 50 ? "fair" : "weak";
}
