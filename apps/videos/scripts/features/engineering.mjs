import system from "../../src/design/system.json" with { type: "json" };

const terminal = `<section class="terminal"><div class="row">Request<span>cURL &nbsp; ⌄</span></div>
<pre>curl <em>https://api.core.example/v1/events</em> \\
  -H <em>"Accept: application/json"</em></pre>
<div class="row">Response<span>200 OK</span></div>
<pre>{
  <i>"data"</i>: [{
    <i>"id"</i>: <em>"evt_34p9"</em>,
    <i>"type"</i>: <em>"build.completed"</em>,
    <i>"duration_ms"</i>: <strong>482</strong>
  }],
  <i>"has_more"</i>: <strong>false</strong>
}</pre></section>`;

export const api = {
  brand: "Core API", links: "Reference &nbsp; &nbsp; Changelog &nbsp; &nbsp; v1.8",
  palette: ["#101621", "#e5eefb", "#73dfc1"],
  body: `<main><h1>List events</h1><p>Retrieve the latest events for a project, ordered by creation time.</p>
  <code><strong>GET</strong> /v1/events</code>
  <section class="columns"><article><h2>Query parameters</h2>
  ${[["project", "string", "Filter by project ID."], ["limit", "integer", "Return up to 100 events per page."], ["after", "string", "Continue from the last event ID."]].map(([key, type, text]) =>
    `<div class="param"><code>${key}</code> <small>${type}</small><p>${text}</p></div>`).join("")}</article>${terminal}</section></main>`,
  style: `nav,main{width:min(950px,88%)}b:before{content:"❯_"}main{padding-top:44px}
    code,pre{font:440 13px/1.7 "${system.faces.mono.family}",monospace;letter-spacing:-.04em}
    code{color:#c1d6ee}strong,em{color:#73dfc1;font-style:normal}i{color:#90bff8;font-style:normal}
    code strong{background:#1a3938;border-radius:6px;padding:5px 8px;margin-right:7px}
    .columns{display:grid;grid-template-columns:1fr 1.2fr;gap:48px;margin-top:34px}
    h2{font-size:19px;font-weight:540;margin:0 0 12px}.param{border-top:1px solid #2a3341;padding:18px 0}
    small{margin-left:8px;color:#93a8c3}.param p{margin:6px 0 0;font-size:15px}
    .terminal{border:1px solid #303b4d;border-radius:${system.radius.card}px;background:#171f2d;overflow:hidden}
    .row{height:42px;background:#1d2839;padding:0 20px}pre{padding:0 20px;margin:17px 0;white-space:pre-wrap}
    @media(max-width:930px){.columns{display:block;margin-top:25px}.param{padding:10px 0}.param p{display:inline;margin-left:14px;font-size:14px}.terminal{margin-top:20px}main{padding-top:30px}pre{font-size:12px}.row{height:36px}} `,
};

function node(x, y, name, label, color, symbol) {
  return `<g transform="translate(${x} ${y})"><rect width="180" height="66" rx="12" fill="#222838" stroke="${color}" stroke-opacity=".58"/>
    <rect x="13" y="16" width="34" height="34" rx="9" fill="${color}" opacity=".14"/>
    <path transform="translate(18 21)" fill="none" stroke="${color}" stroke-width="1.8" stroke-linejoin="round" d="${symbol}"/>
    <text x="59" y="29" fill="#f0effc" font-weight="550" font-size="16">${name}</text>
    <text x="59" y="48" fill="#b3bbd1" font-size="13">${label}</text></g>`;
}

const graph = `<svg viewBox="0 0 460 422">
  <defs><pattern id="dots" width="14" height="14" patternUnits="userSpaceOnUse"><circle cx="5" cy="5" r="1" fill="#404354"/></pattern></defs>
  <rect width="460" height="422" fill="url(#dots)"/>
  <path d="M230 90V125Q230 136 218 136H122Q110 136 110 148V178M230 124Q230 136 242 136H338Q350 136 350 148V178M110 244V332M350 244V332" stroke="#939fcb" stroke-width="2" fill="none"/>
  ${[110,350].map(x => `<path fill="#aebde6" d="M${x} 178l-6-9h12zM${x} 332l-6-9h12z"/>`).join("")}
  ${node(140, 24, "Gateway", "HTTPS", "#b6a4ff", "M4 5h16v14H4zM4 10h16M8 15h8")}
  ${node(20, 178, "Events API", "4 replicas", "#89d9f9", "M9 6l-6 6 6 6M15 6l6 6-6 6")}
  ${node(260, 178, "Worker", "2 replicas", "#89d9f9", "M13 2L5 14h6l-1 8 9-13h-7z")}
  ${node(20, 332, "Postgres", "Primary", "#79d8b3", "M4 6a8 3 0 1 0 16 0 8 3 0 1 0-16 0v12a8 3 0 0 0 16 0V6M4 12a8 3 0 0 0 16 0")}
  ${node(260, 332, "Queue", "Redis", "#f1b277", "M3 8l9-5 9 5-9 5zM3 12l9 5 9-5M3 16l9 5 9-5")}
</svg>`;

export const architecture = {
  brand: "Blueprint", links: "Services &nbsp; &nbsp; Production",
  palette: ["#171925", "#f2f2ff", "#b9a2ff"],
  body: `<main><h1>System architecture</h1><p>Event pipeline &nbsp; / &nbsp; EU West</p>${graph}
    <div class="row">Service health <span>● &nbsp; All systems online</span></div>
    <div class="row">Last deployment <span>12 minutes ago</span></div></main>`,
  style: `b:before{content:"◇";font-size:23px}main{padding-top:36px}p{margin:10px 0 20px;color:#b7bcd2}
    svg{margin:0 0 16px;height:auto;max-height:440px;background:#10131e;border:1px solid #34374a}
    .row:first-of-type span{color:#82dabb}`,
};
