// The libraries of the home's section on where the flights are kept: made up, as the app shows them
// (apps/app/src/libraries.rs for the menu, list.rs for the flights). The tracks are in tracks.json, drawn in
// a box of 42 by 30.
import type tracks from "./tracks.json";

/** Its track, its name, its day and aircraft, its time and its color, if it has one */
type Flight = [track: keyof typeof tracks, name: string, told: string, time: string, color?: string];

export interface Library {
  id: string;
  /** What the menu puts it under: this computer, or the name of a server */
  place: string;
  name: string;
  flights: number;
  month: [name: string, flights: number, time: string];
  list: Flight[];
  /** One that someone else adds while it is looked at, and the month's time with it */
  arrives?: { flight: Flight; time: string };
  /** When a library out of reach was last seen */
  offline?: string;
  title: string;
  text: string;
  facts: string[];
}

export const HERE = "This computer";

export const libraries: Library[] = [
  {
    id: "mine",
    place: HERE,
    name: "My flights",
    flights: 214,
    month: ["December 2026", 9, "1 h 52"],
    list: [
      ["foothills", "Foothills run", "28 Dec, Mavic 2 Enterprise", "3:00", "blue"],
      ["rockies", "Ridge at noon", "27 Dec, Phantom 4 Pro", "8:01"],
      ["rebuild", "Maiden after rebuild", "20 Dec, 5-inch quad", "4:37", "orange"],
      ["lake", "Frozen lake", "19 Dec, Mavic 2 Enterprise", "15:12"],
      ["endurance", "Battery B endurance", "13 Dec, Mavic 2 Enterprise", "23:27", "green"],
      ["ridge", "Morning fog", "6 Dec, Phantom 4 Pro", "15:15"],
    ],
    title: "On your computer.",
    text: "A library is a folder of your own. Every log you open is copied there as it came, with your names, tags and notes beside it.",
    facts: ["No account, no network needed", "Copy the folder and you have a backup", "As many libraries as you like"],
  },
  {
    id: "archive",
    place: HERE,
    name: "Archive",
    flights: 1386,
    month: ["October 2023", 14, "3 h 06"],
    list: [
      ["plains", "High plains, wind test", "29 Oct, Mavic 2", "6:11"],
      ["creek", "Along the creek", "28 Oct, Mavic 2", "17:46", "teal"],
      ["canyon", "Canyon, second try", "21 Oct, Phantom 4 Pro", "16:38"],
      ["town", "Old town", "15 Oct, Mavic 2", "7:49"],
      ["gridFive", "Orchard, 60 m", "14 Oct, Phantom 4 Pro", "14:58", "green"],
      ["loop", "Around the reservoir", "8 Oct, Mavic 2", "17:59"],
    ],
    title: "On any disk.",
    text: "Years of flights can stay on an external drive. Unplug it when you're done: the library opens again when the drive is back.",
    facts: ["Each library on the disk you choose", "Move one to another disk from the settings", "Its files checked when you ask"],
  },
  {
    id: "club",
    place: "Hilltop Flying Club",
    name: "Club flights",
    flights: 1240,
    month: ["January 2027", 11, "2 h 24"],
    list: [
      ["hill", "North slope", "2 Jan, Mini 4 Pro", "15:13"],
      ["field", "Training, figure eights", "2 Jan, Air 3", "12:44", "blue"],
      ["north", "New member, first solo", "1 Jan, Mini 4 Pro", "12:39", "green"],
      ["canyon", "Quarry", "1 Jan, Mavic 3", "16:38"],
      ["lake", "Lake shore", "1 Jan, Air 3", "13:32"],
      ["rebuild", "Race track, practice", "1 Jan, 5-inch quad", "3:37", "orange"],
    ],
    arrives: { flight: ["endurance", "Sunset over the field", "2 Jan, Mavic 3", "23:27", "purple"], time: "2 h 48" },
    title: "On a server you share.",
    text: "Connect to your club's or your team's own server. When someone adds a flight, it shows up in your list, with who added it in the details.",
    facts: ["Invite people with a link", "Decide who can look, add or edit", "No price per seat, it's your server"],
  },
  {
    id: "sites",
    place: "Field survey",
    name: "Inspections",
    flights: 640,
    month: ["December 2026", 17, "4 h 31"],
    list: [
      ["gridSeven", "Tower 4, second pass", "18 Dec, Matrice 350", "19:37", "amber"],
      ["gridFour", "Tower 4, first pass", "18 Dec, Matrice 350", "15:44", "amber"],
      ["roof", "Roof, north side", "17 Dec, Mavic 3 Enterprise", "18:42"],
      ["gridSix", "Solar farm, block C", "16 Dec, Matrice 350", "20:31"],
      ["gridFive", "Solar farm, block B", "16 Dec, Matrice 350", "14:58"],
      ["town", "Substation", "15 Dec, Mavic 3 Enterprise", "7:49"],
    ],
    offline: "today, 09:12",
    title: "Even without a network.",
    text: "On site with no signal? The desktop app keeps what you've seen of a server's library, so you can still look at it. It catches up when you're back online.",
    facts: ["Several servers in the same app", "Sign in from your browser, once per server", "Look at flights offline, edit them once back online"],
  },
];
