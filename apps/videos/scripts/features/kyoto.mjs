import { url } from "./seed.mjs";

const repeat = (count, draw) => Array.from({ length: count }, (_, i) => draw(i)).join("");

const hills = `<svg viewBox="0 0 880 420" preserveAspectRatio="xMidYMid slice">
<defs>
  <linearGradient id="sky" x2="0" y2="1"><stop stop-color="#954e5c"/><stop offset=".57" stop-color="#f3a06b"/><stop offset="1" stop-color="#f6cd8a"/></linearGradient>
  <g id="cedar"><path d="M0 0l-6 34h3l-7 19h5l-8 22h6l-10 23h34L7 75h6L5 53h5L3 34h3z"/></g>
</defs>
<rect width="880" height="420" fill="url(#sky)"/>
<circle cx="321" cy="165" r="79" fill="#ffdfaa"/>
<path d="M0 109Q70 98 110 101t60 3l100 6zM290 177l90-6 73 2 37 4zM600 84l94-6 96 2 90-4v8z" fill="#ffce9c" opacity=".65"/>
<path fill="#be7062" d="M0 185L72 167 125 190 194 175 238 206 302 210 382 182 432 201 494 171 618 236 880 157V420H0Z"/>
<path fill="#8f515b" d="M0 151L87 185 119 210 197 232 252 249 362 230 460 244 587 187 680 230 880 175V420H0Z"/>
<path fill="#653f4f" d="M880 160L810 190 706 227 570 241 421 290 312 279 230 296 0 229V420H880Z"/>
${repeat(48, i => `<path transform="translate(${(i * 71) % 560 - 38} ${280 + (i * 17) % 92})" fill="${["#955454","#75404a","#543443"][i % 3]}" d="M0 0h60v23H0z"/>`)}
<g transform="translate(622 0)">
<path d="M-2 32H2V130H-2Z" fill="#32232e"/>
${repeat(7, i => `<ellipse cy="${52+i*6}" rx="${4+i*.85}" ry="2" fill="#432c35"/>`)}
${repeat(5, i => `<g transform="translate(0 ${102 + i * 44}) scale(${.75 + i * .1} 1)">
<path fill="#a84532" d="M-52 23H52V76H-52Z"/><path fill="#fba568" d="M-45 37H45V56H-45Z"/>
${repeat(9, j => `<path fill="#6b302d" d="M${-44+j*11} 34h5v24h-5z"/>`)}
<path fill="#372633" d="M0 -12Q-41 24-98 15L-76 29H76L98 15Q41 24 0-12Z"/>
<path stroke="#d9774c" stroke-width="3" d="M-76 30H76"/></g>`)}
</g>
<g fill="#332936">${repeat(26, i => `<use href="#cedar" transform="translate(${430+i*20} ${330 - Math.max(0,i-13)*8 - (i*29%46)}) scale(1.7)"/>`)}</g>
<path fill="#292330" d="M-20 347Q73 364 148 302Q227 358 360 352L313 377H0ZM0 367H300V420H0Z"/>
<path fill="#1c1c27" d="M0 389L150 366 282 383 376 342 490 393 570 345 650 372 720 329 880 283V420H0Z"/>
<g stroke="#4a2e39" fill="none" stroke-width="2.5"><path d="M138 131q10-5 18 5 4-12 15-13m19-23q8-3 16 4 3-9 13-10m195 44q7-3 12 4 6-9 14-8"/></g></svg>`;

export const kyoto = {
  brand: "Kyoto Journal", links: "Stories &nbsp; &nbsp; City guides &nbsp; &nbsp; Archive",
  palette: ["#251b20", "#ffead8", "#ffab7c"],
  body: `<main><h1>Evening in Higashiyama</h1>${hills}
    <article><p>From the last light on the tiled roofs to the first lanterns along the lanes, a walk through Kyoto’s eastern hills.</p>
    <a href="${url("teahouse")}">Tea House Guide &nbsp; ↗</a></article></main>`,
  style: `nav,main{width:min(870px,86%)}b:before{content:"◉";font-size:21px}nav{height:60px}
    h1{font-size:clamp(38px,5vw,58px);font-weight:450}main{padding-top:54px}
    svg{height:auto;border-radius:3px;margin:30px 0 10px}
    article{display:flex;align-items:center;justify-content:space-between;gap:36px}
    p{font-size:18px;max-width:520px}a{color:#ffb586;white-space:nowrap;font-size:17px}`,
};

const teaRoom = `<svg viewBox="0 0 500 480" preserveAspectRatio="xMidYMid slice">
<rect width="500" height="480" fill="#48362b"/>
<circle cx="250" cy="214" r="186" fill="#d7b879"/>
<clipPath id="window"><circle cx="250" cy="214" r="186"/></clipPath>
<g clip-path="url(#window)">
<path fill="#819062" d="M0 167Q217 137 338 245L500 139V420H0Z"/>
<path fill="#485d42" d="M0 155Q150 260 295 246T500 175V420H0Z"/>
<path stroke="#38412e" stroke-width="12" fill="none" d="M380 310Q370 214 317 178T232 76M335 195Q369 184 396 87"/>
${repeat(84, i => `<ellipse cx="${150+(i*113)%300}" cy="${51+(i*67)%112 + Math.sin(i*1.9)*16}" rx="${14+i%19}" ry="${8+i%11}" fill="${["#99502d","#c16a34","#da8a40","#af542d","#df9d46"][i%5]}"/>`)}
<path stroke="#433326" stroke-width="9" d="M60 197H440M93 116H410M250 18V350"/>
</g><path fill="#916540" d="M0 325H500V480H0Z"/><path fill="#64402c" d="M0 361H500V365H0ZM0 445H500V448H0Z"/>
<ellipse cx="265" cy="396" rx="199" ry="38" fill="#432e25"/>
<ellipse cx="265" cy="385" rx="200" ry="35" fill="#b97c46"/>
<path fill="none" stroke="#292a20" stroke-width="13" d="M206 319C173 168 357 159 329 319"/>
<path fill="#272d28" d="M190 321L135 293L128 302L182 357Q201 402 315 380Q380 348 317 294H210Z"/>
<ellipse cx="264" cy="293" rx="58" ry="13" fill="#444839"/><circle cx="264" cy="278" r="11" fill="#282d25"/>
<path fill="#dbbe86" d="M322 361H422Q417 405 372 405T322 361"/><ellipse cx="372" cy="361" rx="50" ry="11" fill="#f7d492"/>
<ellipse cx="372" cy="363" rx="44" ry="7" fill="#718049"/></svg>`;

export const teahouse = {
  brand: "Uji Tea Society", links: "Tea houses &nbsp; &nbsp; Neighbourhoods",
  palette: ["#19251e", "#f4edce", "#c6d786"],
  body: `<main>${teaRoom}<article><h1>Tea House Guide</h1><p>Three quiet stops for hand-whisked matcha, roasted tea and seasonal sweets.</p>
    <div class="row">Koharu<span>Gion ↗</span></div><div class="row">Garden of Pines<span>Okazaki ↗</span></div><div class="row">River House<span>Uji ↗</span></div></article></main>`,
  style: `b:before{content:"❈"}nav,main{width:89%}main{display:grid;grid-template-columns:1fr 1fr;gap:5%;align-items:center;padding:0;height:calc(100vh - 48px)}
    svg{height:min(65vh,480px);margin:0}h1{font-size:clamp(30px,4vw,42px)}.row{height:54px}`,
};
