// The ground or the frame of the one chosen, over its button, moved to the next one chosen: placed at
// once the first time, then sliding; placed again when the buttons are laid out anew
const slides = (group: HTMLElement, chosen: HTMLElement) => {
  const place = (slide: boolean) => {
    const button = group.querySelector<HTMLElement>('[aria-pressed="true"], [aria-selected="true"]');
    if (!button) return;
    if (!slide) chosen.style.transition = "none";
    chosen.style.width = `${button.offsetWidth}px`;
    chosen.style.height = `${button.offsetHeight}px`;
    chosen.style.transform = `translate(${button.offsetLeft}px, ${button.offsetTop}px)`;
    if (!slide) {
      chosen.getBoundingClientRect();
      chosen.style.transition = "";
    }
  };
  place(false);
  group.dataset.ready = "";
  new MutationObserver(() => place(true)).observe(group, { subtree: true, attributeFilter: ["aria-pressed", "aria-selected"] });
  const laid = new ResizeObserver(() => place(false));
  for (const box of [group, ...group.querySelectorAll("button")]) laid.observe(box);
};

// The camera switch of the hero
for (const group of document.querySelectorAll<HTMLElement>("[data-cameras]")) {
  const chosen = group.querySelector<HTMLElement>("[data-chosen]");
  if (!chosen) continue;
  slides(group, chosen);
  chosen.style.opacity = "1";
}

// The choices framed in blue (`.framed`, global.css)
for (const group of document.querySelectorAll<HTMLElement>('[data-auto] :is([role="tablist"], [role="group"]):has(.framed)')) {
  const frame = document.createElement("span");
  frame.className = "choice-frame";
  frame.ariaHidden = "true";
  group.append(frame);
  slides(group, frame);
}
