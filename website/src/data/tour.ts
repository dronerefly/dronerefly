// The flights the home is drawn from, one at each load: `?flight=<id>` asks for one. They are the app's
// examples, copied by scripts/prepare.mjs; their figures are in flights.json. The first is the page's
// without its script.

const neutral = "var(--color-state-neutral)";
const normal = "var(--color-state-normal)";
const automatic = "var(--color-state-automatic)";
const warning = "var(--color-warning)";
const error = "var(--color-error)";

export const tour = [
  {
    id: "foothills",
    place: "Boulder, Colorado, 10 min before sunset",
    // Where the hero plays it from, in seconds: before it sets off
    start: 0,
    // From the log, in seconds since its first frame: its messages, and the flight's peaks
    events: [
      [0, neutral, "Motors started"],
      [1, automatic, "Assisted takeoff"],
      [5, warning, "Switched to S (Sport) mode"],
      [6, warning, "Gimbal pitch axis endpoint reached"],
      [85, normal, "Farthest from home, 479 m"],
      [119, normal, "Highest, 42.3 m above takeoff"],
      [163, error, "Top speed, 20.6 m/s"],
      [179, automatic, "Landing confirmation"],
    ],
  },
  {
    id: "rockies",
    place: "Rocky Mountains, Colorado, early afternoon",
    start: 0,
    events: [
      [2, automatic, "Takeoff"],
      [78, warning, "High wind velocity"],
      [136, normal, "Farthest from home, 604 m"],
      [162, normal, "Highest, 44.7 m above takeoff"],
      [229, neutral, "Photo taken"],
      [265, error, "Top speed, 15.0 m/s"],
      [358, neutral, "Battery at 70%"],
      [477, automatic, "Landing"],
    ],
  },
  {
    id: "plains",
    place: "High Plains, Colorado, just after noon",
    start: 24,
    events: [
      [18, automatic, "Takeoff"],
      [42, warning, "Weak signal"],
      [75, normal, "Highest, 71.8 m above takeoff"],
      [78, warning, "Maximum flight distance reached"],
      [150, warning, "Switched to S (Sport) mode"],
      [177, normal, "Farthest from home, 939 m"],
      [340, error, "Low battery"],
      [353, error, "Top speed, 20.9 m/s"],
    ],
  },
] as const;
