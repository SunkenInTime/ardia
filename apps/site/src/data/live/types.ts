export type Step =
  | { do: "set"; key: string; value: string | number | boolean }
  | { do: "open"; url?: string; title?: string; icon?: string; pin?: "tile"; after?: string; background?: boolean }
  | { do: "close" | "sleep"; tabs: string[] }
  | { do: "activate"; tab: string }
  | { do: "icon"; tab: string; png: string }
  | { do: "pin"; tab: string; as?: "tile" }
  | { do: "group"; tabs: string[]; name: string }
  | { do: "split"; tabs: string[]; stacked?: boolean }
  | { do: "commandBar"; text: string; newTab?: boolean }
  | { do: "popover"; name: "siteControls" | "downloads" | "extensions" | "history" | "profileMenu" | "zoom" }
  | { do: "profile"; name?: string; color?: string; icon?: string }
  | { do: "download"; file: Record<string, string | number | boolean> }
  | { do: "find"; tab: string; query: string; count?: number; replace?: boolean };

export type MovingStep = { do: "range"; key: string; from: number; to: number } | { do: "update"; version: string };

export interface Box {
  left?: string;
  right?: string;
  top?: string;
  bottom?: string;
  width?: string;
  height?: string;
}

export interface Row {
  text: string;
  detail?: string;
  mark?: "yes" | "no" | "wait";
}

export type Prop = { when?: "before" | "after"; at?: Box & { padding?: string } } & (
  | { kind: "panel"; title?: string; field?: string; rows?: Row[]; note?: string; buttons?: string[] }
  | { kind: "blank" | "frozen" | "gone" | "wideBar" | "slimBar" | "film" | "shrunk" | "roundCorners" | "squareCorners" }
  | { kind: "page"; title: string; address: string }
);

export interface Scene {
  points?: string[];
  version?: string;
  title?: string;
  text?: string;
  before: string;
  after: string;
  steps?: { before?: Step[]; after?: Step[]; during?: MovingStep[] };
  props?: Prop[];
  camera?: { zoom: number; x: number; y: number };
  spot?: Box | [before: Box, after: Box];
}

export interface Point {
  section: string;
  lead: string;
  html: string;
}

export interface Stop {
  scene: Partial<Scene>;
  label: string;
  title: string;
  html: string;
  list: string[];
  count: number;
}
