// The docs' pages: the examples' tabs, the copy buttons, the tables' cards, the anchors of the headings,
// the diagrams and the current heading in the page's contents.

for (const example of document.querySelectorAll<HTMLElement>("[data-example]")) {
  const tabs = [...example.querySelectorAll<HTMLButtonElement>("[data-tab]")];
  for (const tab of tabs) {
    tab.addEventListener("click", () => {
      for (const other of tabs) other.setAttribute("aria-selected", String(other === tab));
      for (const panel of example.querySelectorAll<HTMLElement>("[data-panel]")) {
        panel.hidden = panel.dataset.panel !== tab.dataset.tab;
      }
    });
  }
}

// Copy: the code of an example's file, or of a block of the page
function copyButton(button: HTMLButtonElement, code: () => string) {
  button.addEventListener("click", async () => {
    await navigator.clipboard.writeText(code());
    button.textContent = "Copied";
    setTimeout(() => (button.textContent = "Copy"), 1500);
  });
}
for (const button of document.querySelectorAll<HTMLButtonElement>("[data-copy]")) {
  copyButton(button, () => button.closest(".example-file")?.querySelector("pre")?.textContent ?? "");
}
for (const pre of document.querySelectorAll<HTMLPreElement>(".prose pre.astro-code")) {
  if (pre.closest(".example-file") || pre.dataset.language === "mermaid") continue;
  const wrap = document.createElement("div");
  wrap.className = "code-block";
  pre.replaceWith(wrap);
  wrap.append(pre);
  const button = document.createElement("button");
  button.type = "button";
  button.className = "code-copy";
  button.textContent = "Copy";
  wrap.append(button);
  copyButton(button, () => pre.textContent ?? "");
}

// Each table of the text in a card that scrolls it sideways on a narrow screen
for (const table of document.querySelectorAll<HTMLTableElement>(".prose table")) {
  if (table.matches(".sr-only") || table.parentElement?.matches(".table-scroll, .docs-table")) continue;
  const card = document.createElement("div");
  card.className = "table-scroll";
  table.replaceWith(card);
  card.append(table);
}

// A link on each heading, to share it
for (const heading of document.querySelectorAll<HTMLElement>(".prose :is(h2, h3, h4)[id]")) {
  const anchor = document.createElement("a");
  anchor.href = `#${heading.id}`;
  anchor.className = "heading-anchor";
  anchor.setAttribute("aria-label", "Link to this section");
  anchor.textContent = "#";
  heading.append(anchor);
}

/** The site's colors for mermaid, which takes #rrggbb only: the panels' ground, the ink, and borders and
 * lines mixed from them, as the site's own */
function diagramColors() {
  const style = getComputedStyle(document.documentElement);
  const rgb = (name: string) => {
    let hex = style.getPropertyValue(name).trim().slice(1);
    if (hex.length === 3) hex = [...hex].map((c) => c + c).join("");
    return [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16));
  };
  const mix = (a: number[], b: number[], t: number) =>
    "#" + a.map((c, i) => Math.round(c * t + b[i] * (1 - t)).toString(16).padStart(2, "0")).join("");
  const ink = rgb("--color-ink");
  const panel = rgb("--color-panel");
  const chrome = rgb("--color-chrome");
  return {
    background: mix(chrome, chrome, 1),
    primaryColor: mix(panel, panel, 1),
    primaryTextColor: mix(ink, ink, 1),
    primaryBorderColor: mix(rgb("--color-wash"), panel, 0.32),
    lineColor: mix(ink, chrome, 0.5),
    secondaryColor: mix(panel, panel, 1),
    tertiaryColor: mix(panel, panel, 1),
    edgeLabelBackground: mix(chrome, chrome, 1),
    fontSize: "14px",
  };
}

// The spec's diagrams, drawn once the page shows them
// A ```mermaid block arrives highlighted as code: its text is the diagram's
for (const code of document.querySelectorAll<HTMLElement>('.prose pre[data-language="mermaid"]')) {
  const diagram = document.createElement("pre");
  diagram.className = "mermaid";
  diagram.textContent = code.textContent;
  (code.closest(".code-block") ?? code).replaceWith(diagram);
}
const diagrams = document.querySelectorAll<HTMLElement>("pre.mermaid");
if (diagrams.length) {
  const { default: mermaid } = await import("mermaid");
  const draw = async () => {
    mermaid.initialize({
      startOnLoad: false,
      theme: "base",
      themeVariables: diagramColors(),
      fontFamily: "Inter, system-ui, sans-serif",
      flowchart: { padding: 14 },
    });
    for (const diagram of diagrams) {
      diagram.dataset.source ??= diagram.textContent ?? "";
      diagram.removeAttribute("data-processed");
      diagram.textContent = diagram.dataset.source;
    }
    await mermaid.run({ nodes: [...diagrams] });
  };
  await draw();
  addEventListener("themechange", draw);
}

// The heading read now, in the page's contents
const toc = new Map(
  [...document.querySelectorAll<HTMLAnchorElement>(".docs-toc a")].map((link) => [link.hash.slice(1), link]),
);
if (toc.size) {
  const headings = [...toc.keys()].map((id) => document.getElementById(id)).filter((h): h is HTMLElement => !!h);
  const update = () => {
    let current = headings[0];
    for (const heading of headings) if (heading.getBoundingClientRect().top < 120) current = heading;
    for (const [id, link] of toc) link.toggleAttribute("aria-current", id === current?.id);
  };
  addEventListener("scroll", update, { passive: true });
  update();
}
