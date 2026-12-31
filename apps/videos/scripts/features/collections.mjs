import system from "../../src/design/system.json" with { type: "json" };

const range = (n, draw) => Array.from({ length: n }, (_, i) => draw(i)).join("");

export const roadmap = {
  brand: "Northstar", links: "Projects &nbsp; &nbsp; Insights",
  palette: ["#151f2c", "#e4f3ff", "#83cefc"],
  body: `<main><h1>Q4 Roadmap</h1><p>Workspace team · October through December</p>
    <section>${[["October", "Import tools", "Welcome tour"], ["November", "Save a view", "Shared filters"], ["December", "Team library", "Usage report"]].map(([month, ...projects], i) =>
      `<article><h2>${month}</h2>${projects.map((project, j) => `<div>${project}<p>${["Live", "In progress", "Planned"][i]}</p>
        <meter min="0" max="100" value="${[100, 72-j*26, 0][i]}"></meter></div>`).join("")}</article>`).join("")}</section></main>`,
  style: `nav,main{width:88%}section{display:grid;grid-template-columns:repeat(auto-fit,minmax(240px,1fr));gap:18px}
    h2{font-size:19px;font-weight:500}article div{background:#1f2f42;padding:24px;border-radius:${system.radius.card}px;margin-bottom:14px;font-size:20px}
    article p{color:#95c8ef;font-size:14px}meter{width:100%}meter::-webkit-meter-optimum-value{background:#81d8ba}`,
};

export const liner = {
  brand: "Side B", links: "Interviews &nbsp; &nbsp; Records",
  palette: ["#201928", "#ffece6", "#ffa3ac"],
  body: `<main><svg viewBox="0 0 400 400"><rect width="400" height="400" fill="#d78aa2"/>
    <circle cx="200" cy="200" r="193" fill="#231a31"/>
    ${range(35, i => `<circle cx="200" cy="200" r="${65 + i*3.6}" fill="none" stroke="#6f4a76" opacity="${i%5 ? .48 : 1}"/>`)}
    <circle cx="200" cy="200" r="61" fill="#ff945c"/><path fill="#ffe18b" d="M140 200Q183 223 200 200T260 200Q200 317 140 200Z"/>
    <circle cx="200" cy="200" r="6" fill="#231a31"/></svg>
    <article><h1>Liner Notes</h1><p>Inside the sessions for Evening Service, a live recording for piano, double bass and tape loops.</p>
    <div class="row">A1 &nbsp; Room tone<span>4:21</span></div><div class="row">A2 &nbsp; Last train<span>6:08</span></div>
    <div class="row">B1 &nbsp; Night market<span>8:44</span></div></article></main>`,
  style: `b:before{content:"◉"}main{width:86%;display:grid;grid-template-columns:1fr 1fr;gap:6%;align-items:center;height:calc(100vh - 48px)}svg{height:auto;border-radius:0;margin:0}`,
};

export const bread = {
  brand: "Bench Flour", links: "Baking journal &nbsp; &nbsp; Recipes",
  palette: ["#2c211c", "#f7e7cc", "#efba72"],
  body: `<main><h1>Sourdough Timing</h1><p>Country loaf · 75% hydration · 24°C kitchen</p>
    <svg viewBox="0 0 780 170"><rect width="780" height="170" fill="#433127"/>
    ${range(4, i => `<g transform="translate(${97+i*195} 100)"><ellipse rx="78" ry="17" cy="27" fill="#281c19"/>
      <path d="M-72 20Q-65 ${-35-i*23} 0 ${-35-i*13}Q65 ${-35-i*23} 72 20Q0 45-72 20" fill="${["#f7daa1","#efc480","#edaa58","#b7612e"][i]}"/>
      ${i === 3 ? '<path d="M-40 -22l20 33m5-48 20 40m5-39 20 34" stroke="#ffd28b" stroke-width="8" stroke-linecap="round"/>' : ""}</g>`)}</svg>
    ${["Mix flour and water", "Fold in starter and salt", "Shape and proof", "Bake in a covered pot"].map((text, i) =>
      `<div class="row">${text}<span>${["08:00", "08:45", "13:30", "16:00"][i]}</span></div>`).join("")}</main>`,
  style: "svg{height:auto}b:before{content:'◓'}",
};

export const entries = {
  tides: [["Low tide", "06:42 · 0.5 m"], ["High tide", "12:55 · 2.3 m"], ["Low tide", "19:18 · 0.6 m"]],
  ferries: [["Funchal to Porto Santo", "08:00"], ["Boarding at Pier 2", "07:15"], ["Return sailing", "18:30"]],
  foundry: [["Allo", "Variable sans"], ["Martian Mono", "Monospace"], ["Specimen book", "Autumn edition"]],
  motion: [["Orbital studies", "00:42"], ["Folded paper", "01:15"], ["In rotation", "00:36"]],
  identity: [["Wordmark", "SVG"], ["Colour swatches", "ASE"], ["Layout guide", "PDF"]],
  brief: [["Storyboard", "Monday"], ["Motion tests", "Wednesday"], ["Client review", "Friday"]],
  field: [["Fanal ridge", "18 species"], ["Laurel forest", "27 species"], ["North ravine", "12 species"]],
  specimens: [["Woodwardia radicans", "H–042"], ["Davallia canariensis", "H–043"], ["Asplenium onopteris", "H–044"]],
  moss: [["Basalt wall", "72% cover"], ["Forest floor", "45% cover"], ["Stream bank", "83% cover"]],
  release: [["Review migrations", "Complete"], ["Run smoke tests", "Complete"], ["Publish release notes", "Pending"]],
  traces: [["Gateway", "12 ms"], ["Event worker", "48 ms"], ["Database write", "8 ms"]],
  schema: [["events.project_id", "Index added"], ["events.duration_ms", "New column"], ["projects.slug", "Unique"]],
  print: [["The eastern hills", "Issue 28"], ["Garden rooms", "Issue 27"], ["A season in Uji", "Issue 26"]],
  buildings: [["Wooden lattice screens", "Gion"], ["Courtyard houses", "Nishijin"], ["Temple gates", "Higashiyama"]],
  booklist: [["In Praise of Shadows", "Jun’ichirō Tanizaki"], ["The Book of Tea", "Kakuzō Okakura"], ["The Old Capital", "Yasunari Kawabata"]],
  launch: [["Saved filters", "Beta"], ["Import tools", "Released"], ["Team library", "In review"]],
  metrics: [["Active teams", "1,483"], ["Saved views", "7,251"], ["Weekly retention", "82%"]],
  interviews: [["Design partners", "6 sessions"], ["New teams", "4 sessions"], ["Research synthesis", "Friday"]],
  vinyl: [["Evening Service", "LP · 33⅓"], ["High Tide", "EP · 45"], ["After Hours", "LP · 33⅓"]],
  live: [["Studio A", "Piano trio"], ["The Glass Room", "Strings"], ["East Hall", "Quartet"]],
  patches: [["Soft keys", "Triangle"], ["Rain on glass", "Noise"], ["Tape bass", "Square"]],
  pantry: [["Rye flour", "650 g"], ["Bread flour", "2 kg"], ["Sea salt", "180 g"]],
  coffee: [["Cerrado", "Natural"], ["Yirgacheffe", "Washed"], ["Tarrazú", "Honey"]],
  market: [["Stone fruit", "Orchard stall"], ["Wild herbs", "North gate"], ["Fresh butter", "Dairy counter"]],
};
