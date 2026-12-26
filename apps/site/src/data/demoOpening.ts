const LEFT = 256;
const LIST_TOP = 109;
const LIST_FOOT = 41;

const tab = (id: string, key: string, place: { top?: number; tile?: boolean; folder?: string; active?: boolean } = {}) => ({
  id,
  key,
  blank: false,
  top: place.top ?? null,
  tile: place.tile ?? false,
  folder: place.folder ?? null,
  split: null,
  active: place.active ?? false,
});

export const openingPage = (size: [number, number]) => ({
  still: true,
  left: LEFT,
  openings: [],
  covered: false,
  closed: false,
  size,
  story: {
    profiles: ["Personal", "Work"],
    profile: 0,
    page: "site",
    sidebar: true,
    list: [LIST_TOP, size[1] - LIST_FOOT],
    busy: false,
    tabs: [
      tab("video", "video", { tile: true }),
      tab("photos", "photos", { tile: true }),
      tab("music", "music", { tile: true }),
      tab("inari", "inari", { folder: "trip" }),
      tab("film", "film", { folder: "watchlist" }),
      tab("wikipedia", "wikipedia", { folder: "watchlist" }),
      tab("ardia", "ardia", { top: 225, active: true }),
      tab("guide", "guide", { top: 262 }),
      tab("map", "map", { top: 299 }),
    ],
    splits: [],
    folders: [
      { id: "trip", name: "Kyoto trip", top: 133, open: false, tabs: ["inari"] },
      { id: "watchlist", name: "Watchlist", top: 170, open: false, tabs: ["film", "wikipedia"] },
    ],
    drag: null,
  },
});
