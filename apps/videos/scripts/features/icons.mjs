const marks = {
  mail: ["#78b9ff", "M5 7h14v10H5z M5 7l7 6 7-6"],
  calendar: ["#ff8879", "M5 6h14v13H5z M5 10h14 M9 4v3 M15 4v3 M9 14h2"],
  compass: ["#ffc671", "M18 6l-4 8-8 4 4-8z M10 10l4 4"],
  audio: ["#d1a1ff", "M5 10v4 M9 6v12 M13 4v16 M17 8v8 M21 11v2"],
  chat: ["#91dec7", "M5 5h14v11h-8l-5 4v-4H5z M9 10h6"],
  layers: ["#ffae83", "M4 8l8-4 8 4-8 4z M4 12l8 4 8-4 M4 16l8 4 8-4"],
  notes: ["#ffe195", "M6 4h12v16H6z M9 9h6 M9 13h5"],
  leaf: ["#afe392", "M6 17Q2 7 19 5Q18 21 6 17L4 20 M6 17l8-7"],
  book: ["#98caff", "M12 8Q8 5 4 6v12q4-1 8 2 4-3 8-2V6q-4-1-8 2v12"],
  mountain: ["#83ddd2", "M3 18l6-11 4 7 3-5 5 9z"],
  bookmark: ["#ffd188", "M7 5h10v15l-5-4-5 4z"],
  route: ["#ffd797", "M7 17h9a3 3 0 0 0 0-6H8a3 3 0 0 1 0-6h8 M14 3l3 2-3 2 M8 15l-2 2 2 2"],
  wave: ["#77cff9", "M4 9q4-5 8 0t8 0M4 15q4-5 8 0t8 0"],
  boat: ["#a6c4ff", "M5 15h14l-3 4H8z M12 4v9H6z M15 8l3 5h-3"],
  grid: ["#b7a9fc", "M5 5h5v5H5zM14 5h5v5h-5zM5 14h5v5H5zM14 14h5v5h-5z"],
  orbit: ["#ffa583", "M12 5a7 7 0 1 1 0 14 7 7 0 1 1 0-14 M4 18L20 6"],
  type: ["#ebdaac", "M5 8V5h14v3M12 5v14M9 19h6"],
  play: ["#fa91b8", "M7 5l12 7-12 7z"],
  sun: ["#ff9f72", "M8 12a4 4 0 1 0 8 0 4 4 0 1 0-8 0 M12 3v2m0 14v2M3 12h2m14 0h2M6 6l1 1m10 10 1 1M6 18l1-1M17 7l1-1"],
  code: ["#84d6fa", "M8 7l-5 5 5 5M16 7l5 5-5 5M14 5l-4 14"],
  terminal: ["#bfb1ff", "M5 6l6 6-6 6M13 18h6"],
  pulse: ["#76e6ba", "M3 12h4l3-8 4 16 3-8h4"],
  branch: ["#c1adff", "M7 6v12M7 15q10 0 10-8M5 5h4v3H5zM15 5h4v3h-4zM5 17h4v3H5z"],
  check: ["#afe6a2", "M5 12l5 5 9-10"],
  pen: ["#ffac8c", "M5 19l2-6 9-9 4 4-9 9zM7 13l4 4"],
  camera: ["#f6d299", "M4 8h4l2-3h4l2 3h4v10H4zM9 13a3 3 0 1 0 6 0 3 3 0 1 0-6 0"],
  gate: ["#ff967e", "M4 5q8 3 16 0M5 11h14M8 7l-1 12M16 7l1 12"],
  tea: ["#bcd797", "M5 10h12v3q0 6-6 6t-6-6zM17 10q7 2 0 6M9 4v2m4-2v2"],
  chart: ["#95d4ec", "M5 19V9h3v10zM11 19V5h3v14zM17 19v-6h3v6z"],
  record: ["#efa4dd", "M4 12a8 8 0 1 0 16 0 8 8 0 1 0-16 0M10 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0"],
  clock: ["#ffc18a", "M12 4a8 8 0 1 0 0 16 8 8 0 1 0 0-16M12 7v5l4 2"],
  bread: ["#efc779", "M4 15a8 8 0 0 1 16 0v3H4zM9 8l2 4M14 8l2 4"],
};

export function favicon(name) {
  const [fill, path] = marks[name];
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 24 24"><rect width="24" height="24" rx="6" fill="${fill}"/><path d="${path}" stroke="#152438" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" fill="none"/></svg>`;
  return "data:image/svg+xml;base64," + Buffer.from(svg).toString("base64");
}
