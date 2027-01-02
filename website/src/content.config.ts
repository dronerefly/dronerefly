import { defineCollection } from "astro:content";
import { z } from "astro/zod";
import { glob } from "astro/loaders";

/** The topics of the guides */
export const TOPICS = ["Getting started", "Incidents", "Battery", "FPV", "Server"] as const;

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
    /** What it is about, to choose by on that page: shown there in this order */
    topics: z.array(z.enum(TOPICS)).min(1),
  }),
});

export const collections = { docs, guides };
