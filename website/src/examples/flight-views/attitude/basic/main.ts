import { createViewer, type AttitudeOptions } from "@dronerefly/flight-views";

const viewer = await createViewer();
const attitude = viewer.createView("attitude", document.querySelector<HTMLCanvasElement>("#attitude")!);

const file = await fetch("/flights/foothills.refly");
const flight = await viewer.open(await file.arrayBuffer());

// The shape the log tells, or another: null is the log's
const airframes = document.querySelectorAll<HTMLButtonElement>("#airframes button");
for (const button of airframes) {
  button.onclick = () => {
    airframes.forEach((other) => other.setAttribute("aria-checked", String(other === button)));
    const airframe = (button.dataset.airframe || null) as AttitudeOptions["airframe"];
    attitude.set({ airframe });
  };
}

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
