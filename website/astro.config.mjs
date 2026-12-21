import { defineConfig } from "astro/config";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  site: "https://dronerefly.com",
  vite: { plugins: [tailwindcss()] },
});
