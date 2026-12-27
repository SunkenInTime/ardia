const line = (failure) => {
  try {
    return JSON.stringify(failure);
  } catch {
    return JSON.stringify({ name: failure.name });
  }
};

export default async function* failures(events) {
  for await (const { type, data } of events) {
    if (type !== "test:fail") continue;
    const error = data.details?.error?.cause ?? data.details?.error ?? {};
    yield `${line({ name: data.name, operator: error.operator, actual: error.actual, expected: error.expected })}\n`;
  }
}
