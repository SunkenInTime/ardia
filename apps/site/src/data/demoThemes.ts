export const demoThemes = [
  { id: "fjord", name: "Fjord", angle: 138, from: "#102143", to: "#087c86", light: "#50ecd0", at: "6% 112%" },
  { id: "cobalt", name: "Cobalt", angle: 158, from: "#122377", to: "#3178ef", light: "#8ee2ff", at: "95% 118%" },
  { id: "iris", name: "Iris", angle: 110, from: "#342477", to: "#8153ce", light: "#fb9bd3", at: "18% 108%" },
  { id: "mulberry", name: "Mulberry", angle: 146, from: "#361435", to: "#b32866", light: "#fa8766", at: "98% 100%" },
  { id: "persimmon", name: "Persimmon", angle: 210, from: "#781c3a", to: "#eb5428", light: "#ffbf39", at: "55% 117%" },
  { id: "marigold", name: "Marigold", angle: 160, from: "#ffe188", to: "#e58416", light: "#be3f23", at: "100% 99%", bright: true },
  { id: "meadow", name: "Meadow", angle: 115, from: "#093f39", to: "#288449", light: "#cfdf4a", at: "20% 117%" },
  { id: "lagoon", name: "Lagoon", angle: 155, from: "#77f0c9", to: "#359fc1", light: "#2448b0", at: "86% 109%", bright: true },
  { id: "blue-hour", name: "Blue Hour", angle: 196, from: "#171e4f", to: "#695397", light: "#ff9368", at: "55% 105%" },
  { id: "graphite", name: "Graphite", angle: 125, from: "#151620", to: "#434358", light: "#849aaa", at: "0% 92%" },
];

export function demoGradient(theme: typeof demoThemes[number]) {
  return `radial-gradient(ellipse 85% 76% at ${theme.at}, ${theme.light}, transparent 95%), linear-gradient(${theme.angle}deg in oklab, ${theme.from}, ${theme.to})`;
}

export const browserThemes = [
  { id: "aurora", name: "Aurora", from: "#271044", to: "#134eb2", light: "#007875", dark: true },
  { id: "glacier", name: "Glacier", from: "#89cdff", to: "#c0b1ff", light: "#91ffe4", dark: false },
  { id: "orchid", name: "Orchid", from: "#301052", to: "#7136ad", light: "#b11e63", dark: true },
  { id: "peony", name: "Peony", from: "#ff9db2", to: "#ffda9f", light: "#c0a0ff", dark: false },
  { id: "ember", name: "Ember", from: "#4b0b2d", to: "#a52736", light: "#ba4105", dark: true },
  { id: "honey", name: "Honey", from: "#ffca55", to: "#ff9561", light: "#ffe8a6", dark: false },
  { id: "spruce", name: "Spruce", from: "#002737", to: "#07644f", light: "#44731d", dark: true },
  { id: "lime", name: "Lime", from: "#e2f681", to: "#68e5ad", light: "#64d5ee", dark: false },
  { id: "periwinkle", name: "Periwinkle", from: "#c2a7ff", to: "#ffa6db", light: "#79abff", dark: false },
  { id: "ink", name: "Ink", from: "#090e22", to: "#3b465e", light: "#534366", dark: true },
];

export function browserGradient(theme: typeof browserThemes[number]) {
  return `radial-gradient(ellipse 87% 110% at 0% 108% in oklab, ${theme.light}, transparent 96%), linear-gradient(120deg in oklab, ${theme.from}, ${theme.to})`;
}
