import { execFileSync } from 'node:child_process';
import { chmodSync, copyFileSync, mkdirSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { releaseCargoEnv } from './release-cargo-env.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const release = process.argv.includes('--release');
const target = process.env.ATNETWORK_RELEASE_TARGET
  || process.env.TAURI_ENV_TARGET_TRIPLE
  || rustHostTarget();
const extension = target.includes('windows') ? '.exe' : '';
const profile = release ? 'release' : 'debug';
const cargoArgs = ['build', '--bin', 'atnetwork-service', '--target', target];
if (release) cargoArgs.push('--release');
execFileSync('cargo', cargoArgs, {
  cwd: root,
  env: release ? releaseCargoEnv() : process.env,
  stdio: 'inherit'
});

const binaryDirectory = resolve(root, 'src-tauri', 'binaries');
mkdirSync(binaryDirectory, { recursive: true });
const destination = resolve(binaryDirectory, `atnetwork-service-${target}${extension}`);
copyFileSync(
  resolve(root, 'target', target, profile, `atnetwork-service${extension}`),
  destination
);
if (!extension) chmodSync(destination, 0o755);

function rustHostTarget() {
  const output = execFileSync('rustc', ['-vV'], { encoding: 'utf8' });
  const match = output.match(/^host: (.+)$/m);
  if (!match) throw new Error('Unable to determine Rust host target');
  return match[1];
}
