import { compareVersions } from "./versions.ts";

const OWN_PROCESS_PER_TAB = "0.2.53";
const COUNTS_TAB_PROCESSES = /^(memory-|idle-(cpu|wakeups)-20(-|$))/;

export const isOutdatedByTabProcesses = (row: string, measuredVersion: string | null | undefined) =>
  COUNTS_TAB_PROCESSES.test(row) && (!measuredVersion || compareVersions(measuredVersion, OWN_PROCESS_PER_TAB) < 0);

export const isStillAhead = (ratios: number[]) => ratios.length > 0 && ratios.every((ratio) => ratio > 1);
