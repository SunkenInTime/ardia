# Shared design tokens

Edit [tokens.json](tokens.json), run `node scripts/build/generate-design-tokens.mjs` from the repo root, then run `node --test tools/checks/design-tokens-check.test.mjs`. Commit the outputs with the source. Conventions CI verifies every byte. For a read-only check, run `node tools/checks/design-tokens-check.mjs`.

| Platform | Shared spacing | Light and dark sRGB colors |
| --- | --- | --- |
| GPUI | `tokens::space` logical pixels, retaining live overrides | `ColorRoles.form_accent` and `destructive` |
| SwiftUI | `Spacing` points | `ColorRoles.formAccent` and `notSecure` |
| Compose | `Spacing` dp in the design module shared by both Android builds | `Palette.formAccent` and `SystemPalette.red` |
| Site | `--ardia-space-*` CSS pixels | `--ardia-form-accent-*` and `--ardia-destructive-*` with explicit light and dark suffixes |

`layout` holds the site’s page layout: content width, side gutter, the space above and below every section (`section`), the space between a heading group and its content (`sectionHead`), and the space between a title, its subtitle and its buttons (`sectionStack`). Each step is double the one before it on desktop. Each value grows from `min` on phones to `max` at 1280px. Only the site output renders it, as `--ardia-layout-*`. Site sections use the `--gutter`, `--max`, `--section`, `--section-head` and `--section-stack` aliases from `global.css`. `site-layout.css` sets the side insets and section spacing directly on top-level sections, articles and the site footer. Use plain section markup without a width class or spacing wrapper. Internal grids use `--column-gap`.

The validator keeps shared steps ordered around the iPhone one-point step and the desktop six- and ten-pixel steps. Platform-specific corner radii, typography, high-contrast colors and the site's editorial palette keep their existing roles. To share a new role, first verify it has the same meaning on each platform. Register its name in the generator and test the native representations together.
