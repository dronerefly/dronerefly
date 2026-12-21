// The camera switches as segmented controls: the chosen camera's ground over its button, moved
// to the next one chosen; placed at once the first time, then sliding; placed again when the
// buttons are laid out anew
for (const group of document.querySelectorAll<HTMLElement>("[data-cameras]")) {
  const chosen = group.querySelector<HTMLElement>("[data-chosen]");
  if (!chosen) continue;
  const place = (slide: boolean) => {
    const button = group.querySelector<HTMLElement>('[aria-pressed="true"]');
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
  chosen.style.opacity = "1";
  group.dataset.ready = "";
  new MutationObserver(() => place(true)).observe(group, { attributes: true, subtree: true, attributeFilter: ["aria-pressed"] });
  new ResizeObserver(() => place(false)).observe(group);
}
