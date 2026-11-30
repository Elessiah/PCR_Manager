#!/usr/bin/env node
// Vérifie que la version de l'application est identique partout où elle est déclarée :
// package.json, src-tauri/Cargo.toml, src-tauri/Cargo.lock, src-tauri/tauri.conf.json.
// Avec RELEASE_TAG (ex. v1.2.0) : vérifie en plus que la version correspond au tag.
// Usage : node scripts/check-versions.mjs
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = p => readFileSync(join(root, p), 'utf8');

const cargoToml = read('src-tauri/Cargo.toml');
const packageSection = cargoToml.split(/^\[/m).find(s => s.startsWith('package]')) ?? '';
const cargoLock = read('src-tauri/Cargo.lock');

const versions = {
  'package.json': JSON.parse(read('package.json')).version,
  'package-lock.json': JSON.parse(read('package-lock.json')).version,
  'src-tauri/Cargo.toml': /^version\s*=\s*"([^"]+)"/m.exec(packageSection)?.[1],
  'src-tauri/Cargo.lock': /\[\[package\]\]\r?\nname = "pcr-manager"\r?\nversion = "([^"]+)"/.exec(cargoLock)?.[1],
  'src-tauri/tauri.conf.json': JSON.parse(read('src-tauri/tauri.conf.json')).version,
};

const errors = [];
const reference = versions['package.json'];
for (const [file, v] of Object.entries(versions)) {
  if (!v) errors.push(`${file} : version introuvable`);
  else if (v !== reference) errors.push(`${file} : ${v} (attendu ${reference}, comme package.json)`);
}

const tag = process.env.RELEASE_TAG?.trim();
if (tag && tag.replace(/^v/, '') !== reference) {
  errors.push(`le tag ${tag} ne correspond pas à la version ${reference}`);
}

if (errors.length) {
  console.error('Versions incohérentes :\n  - ' + errors.join('\n  - '));
  process.exit(1);
}
console.log(`Version ${reference} cohérente dans ${Object.keys(versions).length} fichiers${tag ? ` et avec le tag ${tag}` : ''}.`);
