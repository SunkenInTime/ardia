export default async function* workerExits(events) {
  for await (const { type, data } of events) {
    if (type !== "test:fail") continue;
    const error = data.details.error;
    if (error?.signal || error?.exitCode != null) yield `${data.name}: worker ended with ${error.signal ?? `exit ${error.exitCode}`}\n`;
  }
}
