// @ts-nocheck
import { spawnSync } from 'node:child_process';
import { generateKeyPairSync } from 'node:crypto';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';

import {
  buildTestPackage,
  createPluginManifest,
  loadPublisherSigningConfig,
  localTestSigningKey,
  pluginPackageFileName,
  requiredPayloadPaths,
  resolveReleaseTarget,
  verifyPluginPackage
} from '../scripts/package-plugin.mjs';

const temporaryRoots: string[] = [];
const permissions = ['host.theme.read', 'host.network.diagnostics'];

function payload(target: ReturnType<typeof resolveReleaseTarget>) {
  return Object.fromEntries(requiredPayloadPaths(target).map((relative, index) => [
    relative,
    index.toString(16).padStart(64, 'a')
  ]));
}

async function fixtureRoot() {
  const root = await mkdtemp(path.join(tmpdir(), 'atnetwork-package-test-'));
  temporaryRoots.push(root);
  await mkdir(path.join(root, 'dist-plugin', 'assets'), { recursive: true });
  await mkdir(path.join(root, 'src-tauri', 'binaries'), { recursive: true });
  await writeFile(path.join(root, 'dist-plugin', 'index.html'), '<main>network</main>');
  await writeFile(path.join(root, 'dist-plugin', 'assets', 'app.js'), 'export {};');
  await writeFile(path.join(root, 'LICENSE'), 'test application license');
  await writeFile(path.join(root, 'THIRD_PARTY_NOTICES.md'), 'test notices');
  return root;
}

async function repack(packagePath: string, mutate: (directory: string) => Promise<void>) {
  const directory = await mkdtemp(path.join(tmpdir(), 'atnetwork-repack-test-'));
  temporaryRoots.push(directory);
  const extract = spawnSync('unzip', ['-q', packagePath, '-d', directory]);
  expect(extract.status).toBe(0);
  await mutate(directory);
  await rm(packagePath, { force: true });
  const entries = spawnSync('find', ['.', '-type', 'f', '-print'], {
    cwd: directory,
    encoding: 'utf8'
  }).stdout.trim().split('\n').map((entry) => entry.replace(/^\.\//, '')).sort();
  const archive = spawnSync('zip', ['-X', '-D', '-q', packagePath, ...entries], { cwd: directory });
  expect(archive.status).toBe(0);
}

afterEach(async () => {
  await Promise.all(temporaryRoots.splice(0).map((root) => rm(root, {
    recursive: true,
    force: true
  })));
});

describe('Network plugin package contract', () => {
  it('declares the Network Host API and signed on-demand service', () => {
    const target = resolveReleaseTarget('x86_64-unknown-linux-gnu');
    const files = payload(target);
    const manifest = createPluginManifest({
      version: '0.1.0-alpha.0',
      target,
      publisherKeyId: 'attson-network-test',
      files
    });

    expect(manifest.appId).toBe('com.attson.network');
    expect(manifest.name).toBe('网络工具');
    expect(manifest.hostApi).toEqual({ min: '2.0.0', max: '2.x' });
    expect(manifest.permissions).toEqual(permissions);
    expect(manifest.nativeService).toEqual({
      entry: 'native/atnetwork-service',
      version: '0.1.0-alpha.0',
      sha256: files['native/atnetwork-service'],
      protocolVersion: 1,
      lifecycle: 'onDemand'
    });
  });

  it('maps all five target triples to deterministic package and service names', () => {
    const expectations = [
      ['aarch64-apple-darwin', 'macos', 'aarch64', 'atnetwork-service'],
      ['x86_64-apple-darwin', 'macos', 'x86_64', 'atnetwork-service'],
      ['aarch64-unknown-linux-gnu', 'linux', 'aarch64', 'atnetwork-service'],
      ['x86_64-unknown-linux-gnu', 'linux', 'x86_64', 'atnetwork-service'],
      ['x86_64-pc-windows-msvc', 'windows', 'x86_64', 'atnetwork-service.exe']
    ];
    for (const [triple, targetOs, targetArch, serviceFileName] of expectations) {
      const target = resolveReleaseTarget(triple);
      expect(target).toEqual({ targetTriple: triple, targetOs, targetArch, serviceFileName });
      expect(pluginPackageFileName('0.1.0', target))
        .toBe(`AT.Network_0.1.0_${targetOs}_${targetArch}.atpkg`);
    }
    expect(() => resolveReleaseTarget('wasm32-unknown-unknown')).toThrow(/Unsupported/);
  });

  it('requires the exact non-UI payload and rejects the wrong service executable', () => {
    const target = resolveReleaseTarget('x86_64-unknown-linux-gnu');
    expect(requiredPayloadPaths(target)).toEqual([
      'LICENSE',
      'THIRD_PARTY_NOTICES.md',
      'native/atnetwork-service',
      'ui/index.html'
    ]);
    const files = { ...payload(target), 'ui/assets/app.js': 'f'.repeat(64) };
    expect(() => createPluginManifest({
      version: '0.1.0', target, publisherKeyId: 'attson-network-test', files
    })).not.toThrow();
    expect(() => createPluginManifest({
      version: '0.1.0',
      target,
      publisherKeyId: 'attson-network-test',
      files: { ...files, 'native/ping': 'f'.repeat(64) }
    })).toThrow(/unexpected non-UI payload/);
    const { ['native/atnetwork-service']: _, ...missingService } = files;
    expect(() => createPluginManifest({
      version: '0.1.0',
      target,
      publisherKeyId: 'attson-network-test',
      files: { ...missingService, 'native/atnetwork-service.exe': 'f'.repeat(64) }
    })).toThrow(/missing native\/atnetwork-service/);
  });

  it('requires a production Publisher key pair and rejects the test key ID', () => {
    const pair = generateKeyPairSync('ed25519');
    const other = generateKeyPairSync('ed25519');
    const privatePem = pair.privateKey.export({ type: 'pkcs8', format: 'pem' }).toString();
    const publicRaw = Buffer.from(pair.publicKey.export({ format: 'jwk' }).x, 'base64url')
      .toString('base64');
    const wrongPublicRaw = Buffer.from(other.publicKey.export({ format: 'jwk' }).x, 'base64url')
      .toString('base64');
    const input = {
      ATNETWORK_PUBLISHER_KEY_ID: 'attson-network-2026-01',
      ATNETWORK_PUBLISHER_PRIVATE_KEY: privatePem,
      ATNETWORK_PUBLISHER_PUBLIC_KEY: publicRaw
    };

    expect(loadPublisherSigningConfig(input).keyId).toBe('attson-network-2026-01');
    expect(() => loadPublisherSigningConfig({})).toThrow(/KEY_ID is required/);
    expect(() => loadPublisherSigningConfig({
      ...input,
      ATNETWORK_PUBLISHER_KEY_ID: localTestSigningKey().keyId
    })).toThrow(/test signing key/);
    expect(() => loadPublisherSigningConfig({
      ...input,
      ATNETWORK_PUBLISHER_PUBLIC_KEY: wrongPublicRaw
    })).toThrow(/does not match/);
  });

  it('builds all targets and re-verifies signature, target, publisher, files, and hashes', async () => {
    const root = await fixtureRoot();
    const triples = [
      'aarch64-apple-darwin',
      'x86_64-apple-darwin',
      'aarch64-unknown-linux-gnu',
      'x86_64-unknown-linux-gnu',
      'x86_64-pc-windows-msvc'
    ];
    for (const triple of triples) {
      const target = resolveReleaseTarget(triple);
      const extension = target.targetOs === 'windows' ? '.exe' : '';
      await writeFile(
        path.join(root, 'src-tauri', 'binaries', `atnetwork-service-${triple}${extension}`),
        `service:${triple}`
      );
      const result = await buildTestPackage({ root, version: '0.1.0', targetTriple: triple });
      expect(path.basename(result.output)).toBe(pluginPackageFileName('0.1.0', target));
    }

    const target = resolveReleaseTarget('aarch64-apple-darwin');
    const packagePath = path.join(root, 'artifacts', pluginPackageFileName('0.1.0', target));
    await expect(verifyPluginPackage(
      packagePath,
      localTestSigningKey().publicKey,
      { version: '0.1.0', publisherKeyId: 'wrong-key', target }
    )).rejects.toThrow(/Publisher Key ID/);
    await expect(verifyPluginPackage(
      packagePath,
      localTestSigningKey().publicKey,
      { version: '0.1.0', publisherKeyId: localTestSigningKey().keyId,
        target: resolveReleaseTarget('x86_64-apple-darwin') }
    )).rejects.toThrow(/file name|target architecture/);

    const other = generateKeyPairSync('ed25519');
    await expect(verifyPluginPackage(
      packagePath,
      other.publicKey,
      { version: '0.1.0', publisherKeyId: localTestSigningKey().keyId, target }
    )).rejects.toThrow(/signature is invalid/);

    await repack(packagePath, async (directory) => {
      await writeFile(path.join(directory, 'ui', 'index.html'), '<main>tampered</main>');
    });
    await expect(verifyPluginPackage(
      packagePath,
      localTestSigningKey().publicKey,
      { version: '0.1.0', publisherKeyId: localTestSigningKey().keyId, target }
    )).rejects.toThrow(/hash mismatch/);

    await writeFile(path.join(root, 'rogue.txt'), 'not declared');
    const zip = spawnSync('zip', ['-q', packagePath, 'rogue.txt'], { cwd: root });
    expect(zip.status).toBe(0);
    await expect(verifyPluginPackage(
      packagePath,
      localTestSigningKey().publicKey,
      { version: '0.1.0', publisherKeyId: localTestSigningKey().keyId, target }
    )).rejects.toThrow(/do not match the manifest/);
  });
});
