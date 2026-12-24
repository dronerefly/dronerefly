import { createViewer } from "@dronerefly/flight-views";

const $ = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector)!;
const clockTime = (t: number) => `${Math.floor(t / 60)}:${String(Math.floor(t % 60)).padStart(2, "0")}`;

// Four views of one viewer: they share its flight and its clock
const viewer = await createViewer();
viewer.createView("map", $("#map"), { threeD: true, colorBy: "height" });
viewer.createView("chart", $("#height"), { preset: "height", legend: false });
viewer.createView("chart", $("#battery"), { preset: "battery", legend: false });

const file = await fetch("/flights/foothills.refly");
const flight = await viewer.open(await file.arrayBuffer());
const duration = flight.summary.duration;

// The events: in the list, and marked on the timeline. A click goes to the event.
const items = flight.events.map((event) => {
  const item = document.createElement("li");
  const button = document.createElement("button");
  // An event without a message is named by its kind: "video_start", "Video start"
  const kind = event.kind.replaceAll("_", " ");
  const label = event.message ?? kind[0].toUpperCase() + kind.slice(1);
  button.innerHTML = `<span class="dot ${event.severity}"></span><time>${clockTime(event.t)}</time><span class="label"></span>`;
  button.lastElementChild!.textContent = label;
  button.title = label;
  button.onclick = () => viewer.seek(event.t);
  item.append(button);
  $("#events").append(item);

  const mark = document.createElement("span");
  mark.className = `dot ${event.severity}`;
  mark.style.left = `${(event.t / duration) * 100}%`;
  $("#marks").append(mark);
  return item;
});

// The timeline
const play = $<HTMLButtonElement>("#play");
const time = $<HTMLInputElement>("#time");
time.max = String(duration);
time.oninput = () => viewer.seek(time.valueAsNumber);
play.onclick = () => (viewer.playing ? viewer.pause() : viewer.play());
viewer.on("playing", (playing) => {
  play.dataset.playing = String(playing);
  play.ariaLabel = playing ? "Pause" : "Play";
});
viewer.on("time", (t) => {
  time.value = String(t);
  time.style.setProperty("--played", `${(t / duration) * 100}%`);
  $("#clock").textContent = clockTime(t);
  // The last event passed is the current one
  const current = flight.events.findLastIndex((event) => event.t <= t);
  items.forEach((item, i) => item.classList.toggle("current", i === current));
});

viewer.play();
