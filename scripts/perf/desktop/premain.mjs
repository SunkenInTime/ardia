export const PREMAIN_ROW_NAMES = {
  premain: "launch: process start → libraries loaded, before main()",
  offCpu: "launch: off-CPU before main() (page-ins, signature checks)",
};

const SKEW_MS = 1000;

export function premainOf(marks, launchedAt) {
  const mark = marks.find((m) => Number.isFinite(m?.premain) && m.premain >= 0 && Number.isFinite(m.started) && m.started >= launchedAt - SKEW_MS);
  if (!mark) return { premain: NaN, premainOffCpu: NaN };
  const cpu = Number.isFinite(mark.premainCpu) && mark.premainCpu >= 0 ? mark.premainCpu : NaN;
  return { premain: mark.premain, premainOffCpu: Number.isFinite(cpu) ? Math.max(0, mark.premain - cpu) : NaN };
}
