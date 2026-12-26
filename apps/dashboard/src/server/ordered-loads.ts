export async function* loadInOrder<T, R>(items: readonly T[], width: number, load: (item: T, signal: AbortSignal) => Promise<R>): AsyncGenerator<R> {
  const stop = new AbortController();
  const waiting: Promise<R>[] = [];
  let next = 0;
  const fill = () => {
    while (waiting.length < width && next < items.length) {
      const loading = load(items[next++] as T, stop.signal);
      loading.catch(() => {});
      waiting.push(loading);
    }
  };
  try {
    for (fill(); waiting.length; fill()) yield await waiting.shift()!;
  } finally {
    stop.abort();
  }
}
