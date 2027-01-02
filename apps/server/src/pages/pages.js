// The pages work without it: it copies a link, changes a role as soon as it is chosen, and opens again the window of a
// form that was refused.
"use strict";

document.documentElement.classList.add("js");

addEventListener("DOMContentLoaded", () => {
  document.querySelector("[data-opens]")?.closest("[popover]").showPopover();
});

let typed = false;
addEventListener("pointerdown", () => (typed = false), true);
addEventListener("keydown", () => (typed = true), true);

addEventListener("change", ({ target }) => {
  const form = target.closest("form.at-once");
  if (!form) return;
  // The arrows of a keyboard go through all the roles: that is not yet choosing one
  if (typed) form.classList.add("changed");
  else form.requestSubmit();
});

// Giving one's own role up is asked again first
addEventListener("submit", (event) => {
  const { asks } = event.target.dataset;
  if (!asks || (event.submitter && "sure" in event.submitter.dataset)) return;
  event.preventDefault();
  const dialog = document.getElementById(asks);
  dialog.addEventListener("toggle", ({ newState }) => {
    if (newState !== "closed") return;
    event.target.reset();
    event.target.classList.remove("changed");
  });
  dialog.showPopover();
});

addEventListener("click", async ({ target }) => {
  const button = target.closest("[data-copy]");
  if (!button) return;
  const field = document.getElementById(button.dataset.copy);
  field.select();
  let copied;
  try {
    await navigator.clipboard.writeText(field.value);
    copied = true;
  } catch {
    // Without HTTPS, browsers have the old way only
    copied = document.execCommand("copy");
  }
  button.querySelector("span").textContent = copied ? "Copied" : "Press Ctrl+C or ⌘C";
});
