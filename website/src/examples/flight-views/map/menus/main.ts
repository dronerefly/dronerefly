import { createViewer, type MapOptions } from "@dronerefly/flight-views";

const viewer = await createViewer();
const map = viewer.createView("map", document.querySelector<HTMLCanvasElement>("#map")!, {
  threeD: true,
  hud: { status: false, battery: false },
});

const file = await fetch("/flights/foothills.refly");
const flight = await viewer.open(await file.arrayBuffer());

// The menus are the page's: each sets an option of the map
const camera = document.querySelector<HTMLSelectElement>("#camera")!;
const style = document.querySelector<HTMLSelectElement>("#style")!;
const colorBy = document.querySelector<HTMLSelectElement>("#color-by")!;
const sticks = document.querySelector<HTMLInputElement>("#sticks")!;
camera.onchange = () => map.set({ camera: camera.value as MapOptions["camera"] });
style.onchange = () => map.set({ style: style.value as MapOptions["style"] });
sticks.onchange = () => map.set({ hud: { sticks: sticks.checked } });
// Only what this flight has the channels for
colorBy.replaceChildren(...flight.available.colorBy.map((name) => new Option(name)));
colorBy.onchange = () => map.set({ colorBy: colorBy.value as MapOptions["colorBy"] });

// The timeline is the page's: the viewer gives its clock
const play = document.querySelector<HTMLButtonElement>("#play")!;
const time = document.querySelector<HTMLInputElement>("#time")!;
const clock = document.querySelector<HTMLElement>("#clock")!;
time.max = String(flight.summary.duration);
time.oninput = () => viewer.seek(time.valueAsNumber);
play.onclick = () => (viewer.playing ? viewer.pause() : viewer.play());
viewer.on("playing", (playing) => {
  play.dataset.playing = String(playing);
  play.ariaLabel = playing ? "Pause" : "Play";
});
viewer.on("time", (t) => {
  time.value = String(t);
  time.style.setProperty("--played", `${(t / flight.summary.duration) * 100}%`);
  clock.textContent = `${Math.floor(t / 60)}:${String(Math.floor(t % 60)).padStart(2, "0")}`;
});

viewer.play();
