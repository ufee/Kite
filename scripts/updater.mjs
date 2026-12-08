// Signs the installer, the AppImage and the macOS dmg of a release for the updater and writes latest.json, which
// installed copies read from the latest published release (src-tauri/src/update.rs). macOS only reads the
// version there and opens the release page. The dmg is optional: a release without it has no macOS entry,
// and Macs take that as "no update" (update.rs) rather than point at a version they cannot download.
// Signed over the very files of the release, as the last step: a file changed after this (say, code
// signing) would no longer match its signature. The signature also binds the version, so latest.json
// cannot pair a new version number with an older file.
// Usage: node scripts/updater.mjs <dir> <notes.md>
//   TAURI_SIGNING_PRIVATE_KEY and TAURI_SIGNING_PRIVATE_KEY_PASSWORD in the environment.
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [dir, notesFile] = process.argv.slice(2);
if (!dir || !notesFile) throw new Error('usage: node scripts/updater.mjs <dir> <notes.md>');
if (!process.env.TAURI_SIGNING_PRIVATE_KEY) throw new Error('TAURI_SIGNING_PRIVATE_KEY is not set');

const root = new URL('..', import.meta.url);
const read = (rel) => readFileSync(new URL(rel, root), 'utf8');
const version = JSON.parse(read('src-tauri/tauri.conf.json')).version;
// The CLI of the build signs too: the same minisign format the updater checks.
const cli = JSON.parse(read('package.json')).devDependencies['@tauri-apps/cli'];
const base = `https://github.com/ufee/Kite/releases/download/v${version}`;

// The plain {os}-{arch} keys: an installed copy looks for {os}-{arch}-{bundle} first, then these.
const files = {
  'windows-x86_64': `Kite-v${version}-setup.exe`,
  'linux-x86_64': `Kite-v${version}-amd64.AppImage`,
  'darwin-aarch64': `Kite-v${version}-macos-arm64.dmg`,
};
const optional = new Set(['darwin-aarch64']);
const platforms = {};
for (const [key, name] of Object.entries(files)) {
  const path = join(dir, name);
  if (optional.has(key) && !existsSync(path)) {
    console.log(`${name}: not in the release, no ${key} entry`);
    continue;
  }
  execFileSync('npx', ['--yes', `@tauri-apps/cli@${cli}`, 'signer', 'sign', '--app-version', version, path], {
    stdio: ['ignore', 'ignore', 'inherit'],
    shell: process.platform === 'win32',
  });
  platforms[key] = { signature: readFileSync(`${path}.sig`, 'utf8').trim(), url: `${base}/${name}` };
  // The signature lives in latest.json; the release keeps only the files people download.
  rmSync(`${path}.sig`);
}

const manifest = { version, notes: readFileSync(notesFile, 'utf8').trim(), pub_date: new Date().toISOString(), platforms };
writeFileSync(join(dir, 'latest.json'), `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`latest.json: v${version}, ${Object.keys(platforms).join(', ')}`);
