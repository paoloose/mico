export const siteUrl = 'https://mico.paoloose.site';
export const repo = 'https://github.com/paoloose/mico-the-micophone';
export const releases = `${repo}/releases`;
export const latest = `${repo}/releases/latest/download`;
export const pluginRelease = `${repo}/releases/download/plugins`;
export const registryIndex = `${pluginRelease}/index.json`;
export const docs = `${repo}#readme`;
export const pluginDocs = `${repo}/blob/main/docs/plugins.md`;
export const cliDocs = `${repo}#the-command-line-mico`;
export const raw = 'https://raw.githubusercontent.com/paoloose/mico-the-micophone/main';

/** One-line installers. They work from GitHub whatever hosts this site. */
export const installSh = `curl -fsSL ${raw}/scripts/install/install.sh | sh`;
export const installPs1 = `irm ${raw}/scripts/install/install.ps1 | iex`;

export const nav = [
  { label: 'Plugins', href: 'plugins/' },
  { label: 'Changelog', href: releases, external: true },
  { label: 'Docs', href: docs, external: true },
];

export const tagline = 'Give your microphone superpowers.';
export const description =
  'Mico is a virtual microphone for Linux, macOS and Windows. Mix your voice, soundboard clips, apps and effects into one mic for Meet, Discord, Zoom and OBS.';
