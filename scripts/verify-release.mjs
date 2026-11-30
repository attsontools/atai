import { createPublicKey } from 'node:crypto';
import { readdir, stat } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import {
  localTestSigningKey,
  pluginPackageFileName,
  resolveReleaseTarget,
  verifyPluginPackage
} from './package-plugin.mjs';

const TARGETS = [
  ['aarch64-unknown-linux-gnu', 'linux', 'aarch64', 'deb'],
  ['x86_64-unknown-linux-gnu', 'linux', 'x86_64', 'deb'],
  ['aarch64-apple-darwin', 'macos', 'aarch64', 'dmg'],
  ['x86_64-apple-darwin', 'macos', 'x86_64', 'dmg'],
  ['x86_64-pc-windows-msvc', 'windows', 'x86_64', 'exe']
];

export function expectedReleaseAssets(version) {
  requireSemver(version);
  return TARGETS.flatMap(([, os, arch, extension]) => [
    `AT.Network_${version}_${os}_${arch}.atpkg`,
    `AT.Network_${version}_${os}_${arch}.${extension}`
  ]).sort();
}

export function requiredPluginReleaseEntries(os) {
  const extension = os === 'windows' ? '.exe' : '';
  return [
    'LICENSE',
    'THIRD_PARTY_NOTICES.md',
    'manifest.json',
    'manifest.sig',
    `native/atnetwork-service${extension}`,
    'ui/index.html'
  ].sort();
}

export function assertReleaseAssetSet(entries, version) {
  const expected = expectedReleaseAssets(version);
  const actual = entries.map((entry) => entry.name).sort();
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`Release directory must contain the exact release asset set:\n${expected.join('\n')}`);
  }
  if (entries.some((entry) => !entry.isFile)) {
    throw new Error('Release assets must be regular files');
  }
  const empty = entries.find((entry) => entry.size < 1);
  if (empty) throw new Error(`Release asset is empty: ${empty.name}`);
}

export async function verifyReleaseAssets(directory, version, env = process.env) {
  const directoryEntries = await readdir(directory, { withFileTypes: true });
  const entries = await Promise.all(directoryEntries.map(async (entry) => ({
    name: entry.name,
    isFile: entry.isFile(),
    size: entry.isFile() ? (await stat(path.join(directory, entry.name))).size : 0
  })));
  assertReleaseAssetSet(entries, version);
  for (const entry of entries) {
    if (entry.name.endsWith('.atpkg')) {
      await verifyPackageAsset(path.join(directory, entry.name), version, env);
    }
  }
}

export async function verifyPackageAsset(packagePath, version, env = process.env) {
  const fileName = path.basename(packagePath);
  const targetTuple = TARGETS.find(([, os, arch]) => (
    fileName === `AT.Network_${version}_${os}_${arch}.atpkg`
  ));
  if (!targetTuple) throw new Error(`Unsupported Network package name: ${fileName}`);
  const target = resolveReleaseTarget(targetTuple[0]);
  if (pluginPackageFileName(version, target) !== fileName) {
    throw new Error(`Package target does not match file name: ${fileName}`);
  }
  const signing = verificationIdentity(env);
  return verifyPluginPackage(packagePath, signing.publicKey, {
    version,
    publisherKeyId: signing.keyId,
    target
  });
}

function verificationIdentity(env) {
  const keyId = env.ATNETWORK_PUBLISHER_KEY_ID?.trim();
  const publicRaw = env.ATNETWORK_PUBLISHER_PUBLIC_KEY?.trim();
  if (!keyId && !publicRaw) return localTestSigningKey();
  if (!keyId || !publicRaw || !/^[A-Za-z0-9+/]{43}=$/.test(publicRaw)) {
    throw new Error('Network Publisher verification identity is incomplete');
  }
  const publicKey = createPublicKey({
    key: {
      kty: 'OKP',
      crv: 'Ed25519',
      x: Buffer.from(publicRaw, 'base64').toString('base64url')
    },
    format: 'jwk'
  });
  return { keyId, publicKey };
}

function requireSemver(version) {
  if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|[0-9]*[A-Za-z-][0-9A-Za-z-]*))*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/.test(version)) {
    throw new Error(`Invalid SemVer: ${version}`);
  }
}

async function main([command, ...args]) {
  if (command === 'package' && args.length === 2) {
    await verifyPackageAsset(args[0], args[1]);
    console.log(`Network package matches ${args[1]}`);
    return;
  }
  if (command === 'assets' && args.length === 2) {
    await verifyReleaseAssets(args[0], args[1]);
    console.log(`Release asset set matches ${args[1]}`);
    return;
  }
  throw new Error('Usage: verify-release.mjs package <atpkg> <version> | assets <directory> <version>');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await main(process.argv.slice(2));
}
