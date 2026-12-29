import { relink, status, type ProgramsStatus } from "ardia/programs";

export const PROGRAM = "ardia";
export const EXAMPLE = "ardia browse script --close -e \"return await withTab('https://example.com', p => p.title())\"";

export type DetailMetadata = {
  label: string;
  text: string;
  icon?: string;
  tone?: "success" | "destructive";
};

const linkedPath = (current: ProgramsStatus) =>
  current.binDir ? `${current.binDir.replace(/\/+$/, "")}/${PROGRAM}` : null;

const failureReason = (current: ProgramsStatus) =>
  current.failed.find((entry) => entry.name === PROGRAM)?.reason ?? current.failed[0]?.reason;

export const isLinked = (current: ProgramsStatus) =>
  current.state === "linked" && current.linked.includes(PROGRAM);

export const canRetry = (current: ProgramsStatus) =>
  current.state === "failed" || (current.state !== "linking" && !isLinked(current));

export function statusMarkdown(current: ProgramsStatus, problem?: string): string {
  const tryIt = ["Open a new terminal window and try:", "", "```sh", EXAMPLE, "```"];
  const lines: string[] = [];
  if (isLinked(current)) {
    const path = linkedPath(current);
    lines.push(
      `# \`${PROGRAM}\` is on your PATH`,
      "",
      path ? `It's linked at \`${path}\`.` : "It's linked.",
      "",
      "Ardia looks for supported coding agents and installs its skill automatically. Start a new agent session and ask it to read the title of https://example.com in a temporary tab.",
      "",
      ...tryIt,
      "",
      "Expect **Example Domain**. The temporary tab closes automatically.",
      "",
      "Check installed skills with `ardia skills status`. If you added an agent later, run `ardia skills install --auto`.",
    );
  } else if (current.state === "linking") {
    lines.push(`# Putting \`${PROGRAM}\` on your PATH…`, "", "This takes a moment.");
  } else if (current.state === "failed") {
    lines.push(
      `# \`${PROGRAM}\` isn't on your PATH`,
      "",
      failureReason(current) ?? "Ardia couldn't link it.",
      "",
      "Fix that, then choose **Try Again**.",
    );
  } else {
    lines.push(
      `# \`${PROGRAM}\` isn't on your PATH yet`,
      "",
      "Ardia links it while the Command Line plugin is on. Choose **Try Again** to link it now.",
    );
  }
  if (problem) lines.push("", `**Try Again didn't work:** ${problem}`);
  return lines.join("\n");
}

export function statusMetadata(current: ProgramsStatus): DetailMetadata[] {
  const path = linkedPath(current);
  const state: DetailMetadata = isLinked(current)
    ? { label: "Status", text: "Linked", icon: "checkmark.circle.fill", tone: "success" }
    : current.state === "linking"
      ? { label: "Status", text: "Linking…", icon: "clock" }
      : current.state === "failed"
        ? { label: "Status", text: "Failed", icon: "exclamationmark.triangle.fill", tone: "destructive" }
        : { label: "Status", text: "Not linked", icon: "minus.circle" };
  return [
    { label: "Command", text: PROGRAM, icon: "terminal" },
    state,
    ...(isLinked(current) && path ? [{ label: "Location", text: path, icon: "folder" }] : []),
    { label: "Try", text: EXAMPLE },
  ];
}

export function readStatus(): Promise<ProgramsStatus> {
  return status();
}

export function retryLink(): Promise<ProgramsStatus> {
  return relink();
}
