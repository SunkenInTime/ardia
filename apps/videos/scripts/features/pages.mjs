import { once } from "node:events";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import system from "../../src/design/system.json" with { type: "json" };
import { favicon } from "./icons.mjs";
import { WORKSPACES } from "./workspaces.mjs";
import { url } from "./seed.mjs";
import { api, architecture } from "./engineering.mjs";
import { bread, entries, liner, roadmap } from "./collections.mjs";
import { kyoto, teahouse } from "./kyoto.mjs";

export { seed, url } from "./seed.mjs";

const sites = new Map();
for (const workspace of Object.values(WORKSPACES)) {
  const { tiles, pins, pages, links = [], folder } = workspace;
  for (const site of [...tiles, ...pins, ...pages, ...links, ...(folder?.sites ?? [])]) {
    sites.set(site.key, { ...site, workspace });
  }
}

export async function servePages() {
  const font = name => readFileSync(new URL(`../../../site/src/assets/fonts/${name}-core.woff2`, import.meta.url), "base64");
  const fonts = `@font-face{font-family:${system.faces.sans.family};src:url(data:font/woff2;base64,${font("allo")})}
    @font-face{font-family:"${system.faces.mono.family}";src:url(data:font/woff2;base64,${font("martian-mono")})}`;
  const server = createServer((req, res) => {
    const site = sites.get(req.headers.host?.split(".")[0]);
    const pathname = new URL(req.url ?? "/", "http://127.0.0.1").pathname;
    if (!site || pathname !== "/") return res.writeHead(404).end();
    res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" }).end(page(site, fonts));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return server;
}

const repeat = (n, draw) => Array.from({ length: n }, (_, i) => draw(i)).join("");

const coast = `<svg viewBox="0 0 860 370" preserveAspectRatio="xMidYMid slice">
<defs>
<linearGradient id="sky" x2="0" y2="1"><stop stop-color="#596493"/><stop offset="1" stop-color="#ffbc90"/></linearGradient>
<linearGradient id="sea" x2="0" y2="1"><stop stop-color="#499ba6"/><stop offset="1" stop-color="#12566e"/></linearGradient>
</defs>
<path fill="url(#sky)" d="M0 0H860V225H0Z"/><circle cx="536" cy="125" r="64" fill="#fff4cd"/>
<path fill="#fff4da" opacity=".65" d="M54 86q65-8 94-8q29-19 71 1l80 7zM585 107l65-5q29-12 46 0l80 5z"/>
<path fill="#867b8d" d="M860 125L764 155L706 184L655 194L630 211H860"/>
<path fill="#4d667e" d="M860 146L763 192L727 203L715 218H860"/>
<path fill="url(#sea)" d="M0 211H860V370H0Z"/>
${repeat(52, i => `<path stroke="#d9ffff" opacity=".38" stroke-width="1.6" d="M${i * 167 % 840} ${216 + i * 47 % 153}h${8 + i * 23 % 61}"/>`)}
${repeat(17, i => `<path stroke="#fff5d2" opacity=".7" stroke-width="2" d="M${472 + i * 39 % 79} ${215 + 4 * i}h${54 - i * 2}"/>`)}
<path fill="#497577" d="M0 87L233 136L271 161L317 166L376 221L440 236L441 244L0 251Z"/>
<path fill="#efe5c6" d="M293 165l4-36h10l4 37zM263 165v-12h31v12z"/>
<path fill="#ce5841" d="M294 128l8-8 8 8v4h-16zM259 154l8-7h24l5 7zM296 139h12v6h-13z"/>
<path fill="#c6704b" d="M0 92L177 125L246 177L303 206L330 275L368 286L244 300L0 325Z"/>
<path fill="#743e39" d="M203 153l43 24 24 81-35-51 11 67-85 13-21-135zM300 206l32 72 36 8-49 2z"/>
<path fill="#557961" d="M0 60l68 26 98 8 73 56 69 56-54-6-71-38-110 7L0 207z"/>
<path fill="#184d49" d="M0 119l67 19 57-3 71 31 34 107 27 28L0 350z"/>
<g transform="translate(-38 0)"><path fill="#fff6d9" d="M603 296l31-52v52zm35-37 17 37h-17z"/><path fill="#103d4d" d="M596 300h65l-10 7h-45z"/></g>
<path fill="#143538" d="M0 205q72 55 107 55l45 41 73 15 30 27 102 27H0ZM860 296l-65 43-40 5-60 26h165z"/>
<g stroke="#1b4546" fill="none" stroke-width="2.5"><path d="M377 95q9-3 16 4 4-10 15-11m-1-24q6 0 11 5 5-7 12-6m-78 13q6-2 10 2 4-6 10-7"/></g></svg>`;

const map = `<svg viewBox="0 0 620 300" preserveAspectRatio="xMidYMid slice">
<rect width="620" height="300" fill="#12364b"/>
<path fill="#345746" d="M0 0H620V66L530 88 451 147 417 144 388 175 351 169 311 207 267 201 229 254 152 246 87 292H0Z"/>
<g fill="none" stroke="#8aba88" opacity=".47">
${repeat(21, i => `<path transform="translate(${-i * 4} ${-i * 12})" d="M-10 295Q91 284 134 246T213 235C250 240 224 178 284 194S329 137 374 159S385 117 430 124S481 103 511 88L725 22"/>`)}
</g><path stroke="#d3daa6" stroke-width="6" fill="none" d="M0 78Q112 61 183 178T259 118T403 82T525 26L610 0"/>
<path fill="none" stroke="#ff8d58" stroke-linecap="round" stroke-linejoin="round" stroke-width="5" d="M178 196l38-27 8-29 23-5 21 26 42-7-3-22 29-27 31 25 16-22 31-6 5-22 30-9"/>
<g stroke="white" stroke-width="4" fill="#ff8052"><circle cx="178" cy="196" r="9"/><circle cx="449" cy="71" r="9"/></g>
<g fill="#f9f8dd" stroke="#284638" stroke-width="4" paint-order="stroke" font-size="14" font-weight="600"><text x="145" y="229">Caniçal</text><text x="297" y="61">Ponta do Rosto</text></g></svg>`;

const walks = `<main><h1>Coastal walks</h1>${map}
${[["Vereda do Larano", "12 km"], ["Ponta de São Lourenço", "7 km"], ["Boca do Risco", "8 km"]].map(([name, length]) => `<div class="row">${name}<span>${length} ↗</span></div>`).join("")}</main>`;
const guide = `<main><h1>Madeira</h1>${coast}<p>Follow the cliffs east, past fishing villages and quiet coves, to the last stretch of land before the open Atlantic.</p>
<a href="${url("trails")}">Explore coastal walks &nbsp; ↗</a></main>`;

const studio = `<main><h1>Form in motion</h1>
<p>A series of studies in rhythm, repetition and the space between shapes.</p>
<svg viewBox="0 0 760 300" preserveAspectRatio="xMidYMid slice">
<rect width="760" height="300" fill="#283a98"/>
${repeat(18, i => `<ellipse cx="${70 + i * 36}" cy="150" rx="62" ry="182" transform="rotate(${i * 9 - 75} ${70 + i * 36} 150)" fill="${i < 10 ? "#b5ccff" : "#ff825c"}" stroke="#283a98" stroke-width="3"/>`)}
</svg><div class="row">Orbital studies<span>View project ↗</span></div></main>`;

const fern = `<main><h1>The fern atlas</h1>
<p>Fronds from the laurel forests of Madeira, collected along the misty ridges of Fanal.</p>
<svg viewBox="0 0 760 300" preserveAspectRatio="xMidYMid slice">
<rect width="760" height="300" fill="#163e35"/>
${repeat(5, j => `<g transform="translate(${j * 172 - 8} ${340 + (j % 2) * 65}) rotate(${j * 13 - 12})" fill="${["#80a879", "#51856c", "#bcca7d"][j % 3]}">
<path d="M-3 0L0-324L3 0Z"/>
${repeat(15, i => [-1, 1].map(side => `<path transform="translate(0 ${-i * 19}) scale(${side * Math.sin((i + 4) / 19 * 3.14)} 1)" d="M0 0Q25-36 90-42Q57-5 0 0"/>`).join(""))}
</g>`)}
</svg><div class="row">Western chain fern<span>Open specimen ↗</span></div></main>`;

const features = {
  core: api, systems: architecture, kyoto, teahouse, roadmap, liner, bread,
  madeira: { brand: "Waypoint", links: "Islands &nbsp; &nbsp; Journal", body: guide, palette: ["#132430", "#fff3de", "#ffac77"] },
  trails: { brand: "Footpath", links: "Routes &nbsp; &nbsp; Saved", body: walks, palette: ["#132626", "#eaf5df", "#ff9964"] },
  form: { brand: "Form Studio", links: "Work &nbsp; &nbsp; About", body: studio, palette: ["#171a29", "#eef1ff", "#ff926a"],
    style: "nav,main{width:87%}main{padding-top:42px}h1{font-size:56px}svg{border-radius:0;height:auto}b:before{content:'◒'}" },
  herbarium: { brand: "Herbarium", links: "Species &nbsp; &nbsp; Collections", body: fern, palette: ["#102721", "#e6efd8", "#c6da85"],
    style: "main,nav{width:86%}main{display:grid;grid-template-columns:36% 58%;column-gap:6%;align-content:center;height:calc(100vh - 48px)}h1{font-size:58px;align-self:end}svg{grid-area:1/2/4/3;height:520px;margin:0}p{font-size:18px}.row{align-self:start}b:before{content:'❧'}" },
};

function directory({ key, title, workspace }) {
  const items = entries[key] ?? workspace.pages.map(site => [`<a href="${url(site.key)}">${site.title}</a>`, "↗"]);
  const rows = items.map(([label, value]) => `<div class="row">${label}<span>${value}</span></div>`);
  return { brand: workspace.name, links: "Saved &nbsp; &nbsp; Recent", palette: features[workspace.pages[0].key].palette,
    body: `<main><h1>${title}</h1>${rows.join("")}</main>` };
}

function page(site, fonts) {
  const { brand, links, body, palette: [paper, ink, accent], style = "" } = features[site.key] ?? directory(site);
  return `<!doctype html><meta charset="utf-8"><title>${site.title}</title><link rel="icon" type="image/svg+xml" href="${favicon(site.icon)}"><style>
  ${fonts}
  *{box-sizing:border-box}
  body{margin:0;color-scheme:dark;background:${paper};color:${ink};font:480 16px ${system.faces.sans.family};letter-spacing:-.02em}
  header{border-bottom:1px solid #ffffff1c}
  nav,main{width:min(780px,88%);margin-inline:auto}
  nav,.row{display:flex;align-items:center;justify-content:space-between}
  nav{height:47px;font-size:14px;gap:24px}
  nav span{margin-left:auto;color:color-mix(in srgb,currentColor 80%,transparent)}
  b{display:flex;align-items:center;gap:7px;font-size:16px;letter-spacing:-.04em}
  b:before{content:"✺";color:${accent};font-size:16px}
  main{padding:clamp(36px,5vw,60px) 0}
  h1{margin:0;font-size:clamp(34px,4vw,42px);font-weight:550;letter-spacing:-.046em;line-height:1.12}
  p{font-size:clamp(15px,2vw,16px);line-height:1.55;margin:16px 0 22px;max-width:550px;font-weight:430;color:color-mix(in srgb,currentColor 84%,transparent)}
  a{display:inline-block;font-size:15px;color:inherit;text-underline-offset:5px;text-decoration-thickness:1px}
  a:hover{color:${accent}}
  svg{display:block;width:100%;height:clamp(280px,39vw,334px);margin:28px 0 20px;border-radius:${system.radius.card}px}
  .row{height:52px;border-bottom:1px solid #ffffff1c;font-size:15px}
  .row span{font-size:13px;color:${accent}}
  @media(max-height:720px){main{padding-block:24px}svg{height:280px;margin:18px 0 10px}}
  @media(max-width:500px){nav span{display:none}}
  ${style}
  </style><header><nav><b>${brand}</b><span>${links}</span>☰</nav></header>${body}`;
}
