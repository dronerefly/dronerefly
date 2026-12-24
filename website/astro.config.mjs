import { defineConfig } from "astro/config";
import mdx from "@astrojs/mdx";
import tailwindcss from "@tailwindcss/vite";
import { satteri } from "@astrojs/markdown-satteri";
import { callouts } from "./src/docs/callouts.mjs";

// The packages the docs' examples import as published on npm: served from public/ (scripts/prepare.mjs
// copies them from the crates), so a preview runs the very source it shows.
const PUBLISHED = {
  "@dronerefly/flight-views": "/flight-views/index.js",
  "@dronerefly/flight-log": "/flight-log/index.js",
};

function published() {
  return {
    name: "dronerefly-published",
    enforce: "pre",
    resolveId(id) {
      if (id in PUBLISHED) return { id: PUBLISHED[id], external: true };
    },
  };
}

export default defineConfig({
  site: "https://dronerefly.com",
  integrations: [mdx()],
  markdown: {
    // GitHub's alerts become callouts, in .md and .mdx alike
    processor: satteri({ mdastPlugins: [callouts] }),
    shikiConfig: {
      themes: { light: "github-light", dark: "github-dark" },
      defaultColor: false,
    },
  },
  vite: {
    plugins: [tailwindcss(), published()],
  },
});
