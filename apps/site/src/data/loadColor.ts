const dusk = [
  [0, 74, 119, 212],
  [0.36, 104, 132, 220],
  [0.52, 164, 142, 218],
  [0.68, 222, 142, 178],
  [0.84, 238, 130, 108],
  [1, 226, 84, 46],
];

export function loadColor(load: number) {
  const at = Math.min(1, Math.max(0, load));
  const next = Math.max(1, dusk.findIndex(([stop]) => stop >= at));
  const [from, to] = [dusk[next - 1], dusk[next]];
  const share = (at - from[0]) / (to[0] - from[0]);
  const mix = [1, 2, 3].map((channel) => Math.round(from[channel] + (to[channel] - from[channel]) * share));
  return `rgb(${mix.join(" ")})`;
}
