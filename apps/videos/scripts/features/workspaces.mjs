import { copperNight, emberVelvet, glacierInk, midnightFig, nordicAurora, oceanSlate, pineMoss, plumDusk } from "./themes.mjs";

const arcSidebar = {
  appearance: "dark", showProfileDots: true, addressBar: "sidebar", sidebarSide: "left", compactToolbar: false,
  elementOutlines: true, selectedTabGlow: "full", pageFrame: 9, roundedCorners: true, tabCornerRadius: 10,
  balancedTopApps: true, sidebarWidth: 224,
};

export const CHROME_PRESETS = {
  arcSidebar,
  topToolbar: { ...arcSidebar, addressBar: "toolbar", elementOutlines: false, selectedTabGlow: "soft", tabCornerRadius: 7, sidebarWidth: 244 },
  compactBar: { ...arcSidebar, addressBar: "toolbar", compactToolbar: true, pageFrame: 6, tabCornerRadius: 6, sidebarWidth: 220 },
  rightSidebar: { ...arcSidebar, sidebarSide: "right", balancedTopApps: false, sidebarWidth: 236 },
  borderless: { ...arcSidebar, pageFrame: 4, tabCornerRadius: 14, sidebarWidth: 232 },
  softGlow: { ...arcSidebar, selectedTabGlow: "soft", pageFrame: 11, tabCornerRadius: 12, sidebarWidth: 240 },
};

const site = (key, title, icon) => ({ key, title, icon });

export const travel = {
  id: "default", name: "Travel", color: "plum", theme: plumDusk,
  tiles: [site("post", "Post", "mail"), site("agenda", "Agenda", "calendar"), site("bearings", "Bearings", "compass"), site("radio", "Radio", "audio")],
  pins: [site("itinerary", "Travel plans", "bookmark"), site("shelf", "Reading list", "book")],
  pages: [site("madeira", "Madeira", "mountain"), site("trails", "Coastal Walks", "route"), site("tides", "Tide Table", "wave"), site("ferries", "Ferry Schedule", "boat")],
};

export const studio = {
  id: "studio", name: "Studio", color: "blue", theme: nordicAurora,
  tiles: [site("relay", "Relay", "chat"), site("stack", "Stack", "layers"), site("folio", "Folio", "notes")],
  pins: [site("boards", "Moodboards", "grid"), site("reviews", "Design reviews", "calendar")],
  pages: [site("form", "Form Studio", "orbit"), site("foundry", "Type Foundry", "type"), site("motion", "Motion Archive", "play"), site("identity", "Brand Kit", "layers"), site("brief", "Sprint Brief", "notes")],
};

export const research = {
  id: "research", name: "Research", color: "green", theme: pineMoss,
  tiles: [site("flora", "Flora", "leaf"), site("library", "Library", "book")],
  pins: [site("plots", "Plot locations", "route"), site("papers", "Publications", "notes"), site("weather", "Station weather", "sun")],
  pages: [site("herbarium", "Fern Atlas", "leaf"), site("field", "Field Journal", "book"), site("specimens", "Specimen Index", "grid"), site("moss", "Moss Survey", "mountain")],
};

export const engineering = {
  id: "engineering", name: "Engineering", color: "blue", theme: oceanSlate,
  tiles: [site("forge", "Forge", "code"), site("shell", "Shell", "terminal"), site("pulse", "Pulse", "pulse")],
  folder: { name: "Infrastructure", sites: [site("deploy", "Deployments", "layers"), site("logs", "Service logs", "terminal")] },
  pins: [site("queue", "Review queue", "branch")],
  pages: [site("core", "Core API Docs", "code"), site("systems", "System Architecture", "branch"), site("release", "Release Checklist", "check"), site("traces", "Perf Traces", "pulse"), site("schema", "Schema Diff", "layers")],
};

export const editorial = {
  id: "editorial", name: "Editorial", color: "red", theme: emberVelvet,
  tiles: [site("ink", "Ink", "pen"), site("aperture", "Aperture", "camera"), site("press", "Press", "type"), site("dispatch", "Dispatch", "mail"), site("layout", "Layout", "layers"), site("copydesk", "Copy desk", "check")],
  pins: [site("drafts", "Story drafts", "notes"), site("proofs", "Contact sheets", "grid"), site("desk", "Issue calendar", "calendar")],
  pages: [site("kyoto", "Kyoto Journal", "sun"), site("print", "Print Archive", "layers"), site("buildings", "Architecture Notes", "gate"), site("booklist", "Booklist", "book")],
  links: [site("teahouse", "Tea House Guide", "tea")],
};

export const product = {
  id: "product", name: "Product", color: "blue", theme: glacierInk,
  tiles: [site("inbox", "Inbox", "mail"), site("team", "Team", "chat"), site("insights", "Insights", "chart"), site("canvas", "Canvas", "grid")],
  pins: [site("feedback", "Feedback inbox", "bookmark"), site("goals", "Team goals", "check")],
  pages: [site("roadmap", "Q4 Roadmap", "route"), site("launch", "Launch Notes", "notes"), site("metrics", "Metrics Board", "chart"), site("interviews", "User Interviews", "chat")],
};

export const music = {
  id: "music", name: "Music", color: "plum", theme: midnightFig,
  tiles: [site("decks", "Decks", "record"), site("tape", "Tape", "play"), site("mixer", "Mixer", "audio")],
  pins: [site("sets", "Set lists", "notes"), site("gigs", "Gig calendar", "calendar")],
  pages: [site("liner", "Liner Notes", "record"), site("vinyl", "Vinyl Index", "grid"), site("live", "Live Sessions", "play"), site("patches", "Synth Patchbook", "wave")],
};

export const kitchen = {
  id: "kitchen", name: "Kitchen", color: "green", theme: copperNight,
  tiles: [site("kettle", "Kettle", "tea"), site("timer", "Timer", "clock")],
  pins: [site("recipes", "Recipe box", "book"), site("shopping", "Shopping list", "check")],
  pages: [site("bread", "Sourdough Timing", "bread"), site("pantry", "Pantry Index", "grid"), site("coffee", "Coffee Roasters", "tea"), site("market", "Market Notes", "leaf")],
};

export const WORKSPACES = { travel, studio, research, engineering, editorial, product, music, kitchen };
