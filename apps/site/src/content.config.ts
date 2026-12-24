import { existsSync } from "node:fs";
import { defineCollection } from "astro:content";
import { glob } from "astro/loaders";
import { z } from "astro/zod";

const releaseNotes = defineCollection({
  loader: glob({
    pattern: "[0-9]*.md",
    base: "src/content/release-notes",
    generateId: ({ entry }) => entry.replace(/\.md$/, ""),
  }),
  schema: z.object({
    date: z.coerce.date(),
    headline: z.string().min(1),
    video: z
      .string()
      .regex(/^[a-z0-9-]+$/)
      .refine((film) => existsSync(`public/release-videos/${film}.mp4`), "names a film that isn't in apps/site/public/release-videos")
      .optional(),
  }),
});

const phoneNotes = defineCollection({
  loader: glob({
    pattern: "{iphone,android}-*.md",
    base: "src/content/phone-notes",
    generateId: ({ entry }) => entry.replace(/\.md$/, ""),
  }),
  schema: z.object({
    platform: z.enum(["iphone", "android"]),
    version: z.string().min(1),
    build: z.number().int().optional(),
    date: z.coerce.date(),
    headline: z.string().min(1),
  }),
});

export const collections = { releaseNotes, phoneNotes };
