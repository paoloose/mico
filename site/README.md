# Mico's website

A static [Astro](https://astro.build) site. It reads
the install scripts (`../scripts/install/`) at build time, so it needs no server.

```sh
cargo xtask showcase  # Linux, see MEDIA.md for prerequisites
npm ci
npm run dev       # http://localhost:4321, reloads on edits to plugins/ too
npm run check     # types and templates
npm run build     # into dist/
```

The public URL (`https://mico.paoloose.site`, canonical and og:url) is the `siteUrl`
constant in `src/data/site.ts`; `SITE_URL` overrides it for an unusual host.
`.github/workflows/site.yml` builds every change and deploys to the Cloudflare Pages
project `mico` with wrangler on pushes to main, which needs the repository secret
`CLOUDFLARE_API_TOKEN`.

- `src/styles/tokens.css`: the design system (colours, type, space, motion). `/design`
  shows every token and component.
- `src/components/sections/`: the home page, one file per section, in page order in
  `src/pages/index.astro`.
- `src/components/stage/Film.astro` handles responsive native films and playback controls.
- [MEDIA.md](MEDIA.md) covers authoring, rendering and checking videos.
