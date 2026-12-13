// Fail a production build before publishing a partial or mixed render.
import { readFileSync, statSync } from 'node:fs';

const root = new URL('public/showcase/', import.meta.url);
const manifest = JSON.parse(readFileSync(new URL('manifest.json', root), 'utf8'));
if (manifest.library !== manifest.hero || !statSync(new URL('library.webp', root)).size) throw new Error('Refresh the plugin library still with cargo xtask showcase.');
for (const scene of ['hero', 'voice', 'board', 'apps', 'creative', 'drop', 'lfo']) {
  for (const suffix of ['', '-mobile']) {
    const id = scene + suffix;
    if (!manifest[id] || manifest[id] !== manifest.hero) {
      throw new Error(`Missing or outdated ${id}. Run cargo xtask showcase.`);
    }
    for (const extension of ['mp4', 'webp']) {
      const path = new URL(`${id}.${extension}`, root);
      if (!statSync(path).size) throw new Error(`Empty ${path}. Run cargo xtask showcase.`);
    }
  }
}
