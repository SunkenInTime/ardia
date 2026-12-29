import type { Box, Prop } from "./types";

const inPage: Box & { padding: string } = { top: "24px", left: "auto", width: "min(230px, 50% - 153px)", padding: "clamp(14px, 2.3%, 28px)" };
const rows = [{ text: "Zoom", detail: "125%" }];

export const zoomOverRightThenLeftPage: Prop[] = [
  { kind: "panel", rows, when: "before", at: { ...inPage, right: "17px" } },
  { kind: "panel", rows, when: "after", at: { ...inPage, right: "calc(50% - 112px)" } },
];
