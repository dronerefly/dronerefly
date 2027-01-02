// What goes by itself from one of its choices to the next: each `[data-auto]` of the page, its choices the tabs
// or the cameras in it. The time left is the animation of the chosen one's `.time` (global.css): its end brings
// the next, so what holds it holds them all. A mouse in there holds it, and chooses by stopping on a choice;
// a finger holds it while it is down. With `data-auto="once"`, it ends for good once someone uses what is in it.
// A `[data-auto-zone]` in it is where all that counts, in place of the whole: a mouse there chooses at once.

/** Milliseconds a mouse stays on a choice to choose it, where it crosses them on its way to what they show */
const STOPS = 100;

const still = matchMedia("(prefers-reduced-motion: reduce)");

for (const root of document.querySelectorAll<HTMLElement>("[data-auto]")) {
  const choices = [...root.querySelectorAll<HTMLButtonElement>('[role="tab"], [data-camera]')];
  const zone = root.querySelector<HTMLElement>("[data-auto-zone]") ?? root;
  const isChosen = (choice: HTMLElement) => (choice.getAttribute("aria-selected") ?? choice.getAttribute("aria-pressed")) === "true";
  const fill = () => root.classList.toggle("full", root.classList.contains("held") || !root.classList.contains("playing"));
  const hold = (held: boolean) => {
    root.classList.toggle("held", held);
    fill();
  };

  for (const [at, choice] of choices.entries()) {
    choice.addEventListener("animationend", () => choices[(at + 1) % choices.length].click());
    // A page that scrolls under a mouse at rest doesn't move it, and chooses nothing
    let over = 0;
    choice.addEventListener("pointermove", ({ pointerType }) => {
      if (pointerType !== "mouse" || over || isChosen(choice)) return;
      if (zone !== root) choice.click();
      else over = window.setTimeout(() => choice.click(), STOPS);
    });
    choice.addEventListener("pointerleave", () => {
      clearTimeout(over);
      over = 0;
    });
  }

  zone.addEventListener("pointerenter", ({ pointerType }) => pointerType === "mouse" && hold(true));
  zone.addEventListener("pointerleave", ({ pointerType }) => pointerType === "mouse" && hold(false));
  // A finger that scrolls the page leaves without a pointerup: its touch tells
  // Slides are held by it too, which slides them
  const slides = root.querySelector<HTMLElement>("[data-slides]");
  for (const touched of slides ? [zone, slides] : [zone]) {
    touched.addEventListener("touchstart", () => hold(true), { passive: true });
    for (const end of ["touchend", "touchcancel"]) touched.addEventListener(end, () => hold(false), { passive: true });
  }
  if (root.dataset.auto === "once") {
    const end = () => {
      root.classList.remove("playing");
      fill();
    };
    zone.addEventListener("pointerup", end, { capture: true });
  }

  if (!still.matches) root.classList.add("playing");
  fill();
  // Only while its choices are in sight, under the bar of the page; its slides where they are larger than those
  new IntersectionObserver(([{ isIntersecting }]) => root.classList.toggle("seen", isIntersecting), {
    threshold: slides ? 0.4 : 0.9,
    rootMargin: "-60px 0px 0px",
  }).observe(slides ?? choices[0].parentElement!.closest('[role="tablist"], [role="group"]')!);
}
