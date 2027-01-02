// The flights the home is drawn from, one at each load: `?flight=<id>` asks for one. They are the app's
// examples, copied by scripts/prepare.mjs; their figures are in flights.json. The first is the page's
// without its script.

/** The signs of the events, those of the app (`apps/app/src/icons.rs`), in a square of 16 */
export const signs = {
  info: "M8 2.2a5.8 5.8 0 1 0 0 11.6a5.8 5.8 0 0 0 0-11.6M8 7.4v3.4M8 5.1v.01",
  takeoff: "M8 11V3.5M5 6.5l3-3l3 3M3.5 13.5h9",
  landing: "M8 3v7.5M5 7.5l3 3l3-3M3.5 13.5h9",
  mode: "M2.5 5h8l3 3l-3 3h-8z",
  farthest: "M4 13.5V3h7.5l-2 2.500l2 2.500H4",
  photo: "M2.5 5h2.5l1-1.500h4L11 5h2.5v7.5h-11zM8 6.8a1.9 1.9 0 1 0 0 3.8a1.9 1.9 0 0 0 0-3.8",
  battery: "M2.5 5h9.5v6h-9.5zM13.5 7v2M4.5 7v2M6.5 7v2",
  warning: "M8 2.8L14 13H2zM8 6.8v3M8 11.4v.01",
};

export const tour = [
  {
    id: "foothills",
    place: "Boulder, Colorado, 10 min before sunset",
    // Where the hero plays it from, in seconds: before it sets off
    start: 0,
    // From the log, in seconds since its first frame: its messages, and the flight's peaks. The
    // sign is the one the app gives it, its flag for the peaks
    events: [
      [0, "info", "Motors started"],
      [1, "takeoff", "Assisted takeoff"],
      [5, "mode", "Switched to S (Sport) mode"],
      [6, "info", "Gimbal pitch axis endpoint reached"],
      [85, "farthest", "Farthest from home, 479 m"],
      [119, "farthest", "Highest, 42.3 m above takeoff"],
      [163, "farthest", "Top speed, 20.6 m/s"],
      [179, "landing", "Landing confirmation"],
    ],
  },
  {
    id: "rockies",
    place: "Rocky Mountains, Colorado, early afternoon",
    start: 0,
    events: [
      [2, "takeoff", "Takeoff"],
      [78, "warning", "High wind velocity"],
      [136, "farthest", "Farthest from home, 604 m"],
      [162, "farthest", "Highest, 44.7 m above takeoff"],
      [229, "photo", "Photo taken"],
      [265, "farthest", "Top speed, 15.0 m/s"],
      [358, "battery", "Battery at 70%"],
      [477, "landing", "Landing"],
    ],
  },
  {
    id: "plains",
    place: "High Plains, Colorado, just after noon",
    start: 24,
    events: [
      [18, "takeoff", "Takeoff"],
      [42, "warning", "Weak signal"],
      [75, "farthest", "Highest, 71.8 m above takeoff"],
      [78, "warning", "Maximum flight distance reached"],
      [150, "mode", "Switched to S (Sport) mode"],
      [177, "farthest", "Farthest from home, 939 m"],
      [340, "battery", "Low battery"],
      [353, "farthest", "Top speed, 20.9 m/s"],
    ],
  },
] as const;
