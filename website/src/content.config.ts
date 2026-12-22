import { defineCollection } from "astro:content";
import { z } from "astro/zod";
import { glob } from "astro/loaders";

/** The pages of the docs: Markdown, or MDX for those with examples and tables of options */
const docs = defineCollection({
  loader: glob({ pattern: "**/*.{md,mdx}", base: "./src/content/docs" }),
  schema: z.object({
    title: z.string(),
    description: z.string(),
  }),
});

/** The guides: one task each, step by step */
const guides = defineCollection({
  loader: glob({ pattern: "**/*.mdx", base: "./src/content/guides" }),
  schema: z.object({
    title: z.string(),
    description: z.string(),
    /** Its picture on the page of the guides, from public/guides */
    picture: z.string(),
  }),
});

export const collections = { docs, guides };
