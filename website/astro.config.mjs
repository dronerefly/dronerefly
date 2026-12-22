import { defineConfig } from "astro/config";
import mdx from "@astrojs/mdx";
import tailwindcss from "@tailwindcss/vite";

// The packages the docs' examples import as published on npm: served from public/ (scripts/prepare.mjs
// copies them from the crates), so a preview runs the very source it shows.
const PUBLISHED = {
  "@dronerefly/viewer": "/viewer/index.js",
  "@dronerefly/convert": "/convert/index.js",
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
    shikiConfig: {
      themes: { light: "github-light", dark: "github-dark" },
      defaultColor: false,
    },
  },
  vite: {
    plugins: [tailwindcss(), published()],
  },
});
