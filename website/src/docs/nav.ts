export interface Link {
  href: string;
  label: string;
}
export interface Group {
  label: string;
  links: Link[];
}
/** A tab of the docs, with the sidebar of its pages */
export interface Section {
  label: string;
  /** What it is, in the menu of the site's bar */
  blurb: string;
  /** Its icon there: the path of a 16 by 16 drawing, stroked */
  icon: string;
  href: string;
  /** Where it is in the menu of the site's bar: see MENU */
  menu: "tools" | "build";
  groups: Group[];
}

/** The groups of the menu of the site's bar, in their order */
export const MENU = [
  { id: "tools", label: "Tools" },
  { id: "build", label: "Build with" },
] as const;

const FORMAT: [string, string][] = [
  ["", "Overview"],
  ["file", "The file"],
  ["channels", "Channels"],
  ["computed", "Computed values"],
  ["metadata", "Metadata"],
  ["writing", "Writing and reading"],
];

/** The tabs and their pages, in reading order: the previous and next pages follow it too */
export const SECTIONS: Section[] = [
  {
    label: "Introduction",
    icon: "M8 4.5c-1.2-1-2.9-1.5-5.5-1.5v9c2.6 0 4.3.5 5.5 1.5M8 4.5c1.2-1 2.9-1.5 5.5-1.5v9c-2.6 0-4.3.5-5.5 1.5M8 4.5v9",
    blurb: "The packages DroneRefly is built from, and how they fit together",
    href: "/docs/",
    menu: "build",
    groups: [{ label: "Start here", links: [{ href: "/docs/", label: "Introduction" }] }],
  },
  {
    label: "Log reader",
    icon: "M2 3.5h1M5.5 3.5H14M2 8h1M5.5 8H11M2 12.5h1M5.5 12.5H13",
    blurb: "The logs of every drone read in JavaScript or Rust, at any rate, and written as .refly, GPX, KML, GeoJSON or CSV",
    href: "/docs/flight-log/",
    menu: "build",
    groups: [
      {
        label: "Log reader",
        links: [
          { href: "/docs/flight-log/", label: "Getting started" },
          { href: "/docs/flight-log/values/", label: "Frames and series" },
          { href: "/docs/flight-log/exports/", label: "Exports" },
          { href: "/docs/flight-log/dji/", label: "Encrypted DJI logs" },
          { href: "/docs/flight-log/environments/", label: "Workers, Node and Vite" },
          { href: "/docs/flight-log/rust/", label: "In Rust" },
        ],
      },
      { label: "API", links: [{ href: "/docs/flight-log/reference/", label: "Reference" }] },
    ],
  },
  {
    label: "Refly format",
    icon: "M4 1.5h5l3 3v10H4zM9 1.5v3h3M6 8h4M6 10.5h4",
    blurb: "An open file format for the flights of every drone: its channels, units and meanings",
    href: "/docs/format/",
    menu: "build",
    groups: [
      {
        label: "Refly format",
        links: FORMAT.map(([page, label]) => ({ href: page ? `/docs/format/${page}/` : "/docs/format/", label })),
      },
    ],
  },
  {
    label: "CLI",
    icon: "M2 3h12v10H2zM4.5 6l2 2-2 2M8 10h3.5",
    blurb: "Logs converted and flights read from your terminal",
    href: "/docs/cli/",
    menu: "tools",
    groups: [
      {
        label: "CLI",
        links: [
          { href: "/docs/cli/", label: "Getting started" },
          { href: "/docs/cli/commands/", label: "Commands" },
          { href: "/docs/cli/dji/", label: "Encrypted DJI logs" },
        ],
      },
    ],
  },
  {
    label: "Flight views",
    icon: "M1.5 3.5l4-1.5 5 2 4-1.5v10l-4 1.5-5-2-4 1.5zM5.5 2v10M10.5 4v10",
    blurb: "The map, charts and instruments of a flight, in your page",
    href: "/docs/flight-views/",
    menu: "build",
    groups: [
      {
        label: "Flight views",
        links: [
          { href: "/docs/flight-views/", label: "Getting started" },
          { href: "/docs/flight-views/player/", label: "A flight player" },
        ],
      },
      {
        label: "Views",
        links: [
          ["map", "Map"],
          ["chart", "Chart"],
          ["states", "States"],
          ["attitude", "Attitude"],
          ["sticks", "Sticks"],
          ["proximity", "Proximity"],
        ].map(([page, label]) => ({ href: `/docs/flight-views/${page}/`, label })),
      },
    ],
  },
];

/** The guides, for the pilots who use the app: apart from the docs, with a sidebar of their own */
export const GUIDES = {
  label: "Guides",
  groups: [
    {
      label: "Getting started",
      links: [
        { href: "/guides/get-your-log/", label: "Get your flight log" },
        { href: "/guides/first-flight/", label: "Replay your first flight" },
      ],
    },
    {
      label: "Understand a flight",
      links: [
        { href: "/guides/crash-analysis/", label: "Crash analysis" },
        { href: "/guides/lost-drone/", label: "Find a lost drone" },
        { href: "/guides/battery-check/", label: "Is my battery still good?" },
        { href: "/guides/return-home/", label: "Why did it come home?" },
        { href: "/guides/no-brakes/", label: "Why didn't it stop?" },
        { href: "/guides/tune-your-quad/", label: "Tune your quad" },
      ],
    },
    {
      label: "Share flights",
      links: [{ href: "/guides/your-own-server/", label: "Your own server" }],
    },
  ] as Group[],
};

/** The tab a page is in */
export function sectionOf(path: string): { label: string; groups: Group[] } | undefined {
  if (path.startsWith("/guides/")) return GUIDES;
  return SECTIONS.find((section) => section.groups.some((group) => group.links.some((link) => link.href === path)));
}

/** The pages before and after this one, across the tabs, or among the guides */
export function neighbors(path: string) {
  const sections: { groups: Group[] }[] = path.startsWith("/guides/") ? [GUIDES] : SECTIONS;
  const links = sections.flatMap((section) => section.groups.flatMap((group) => group.links));
  const at = links.findIndex((link) => link.href === path);
  return { previous: at > 0 ? links[at - 1] : null, next: at >= 0 ? (links[at + 1] ?? null) : null };
}
