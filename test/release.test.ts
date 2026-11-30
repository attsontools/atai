// @ts-nocheck
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

import {
  assertVersionAlignment,
  assertReleaseAssetSet,
  expectedReleaseAssets,
  requiredPluginReleaseEntries
} from '../scripts/verify-release.mjs';

describe('AI release contract', () => {
  it('requires the tag and all four project versions to match', () => {
    expect(assertVersionAlignment({
      tagName: 'v0.1.0-alpha.1',
      packageVersion: '0.1.0-alpha.1',
      tauriVersion: '0.1.0-alpha.1',
      serviceCargoVersion: '0.1.0-alpha.1',
      tauriCargoVersion: '0.1.0-alpha.1'
    })).toBe('0.1.0-alpha.1');

    expect(() => assertVersionAlignment({
      tagName: 'v0.1.0-alpha.1',
      packageVersion: '0.1.0-alpha.0',
      tauriVersion: '0.1.0-alpha.1',
      serviceCargoVersion: '0.1.0-alpha.1',
      tauriCargoVersion: '0.1.0-alpha.1'
    })).toThrow(/must all match/);
  });

  it('requires exactly five installers and five plugin packages', () => {
    const assets = expectedReleaseAssets('0.1.0-alpha.1');

    expect(assets).toHaveLength(10);
    expect(assets).toEqual([
      'AT.AI_0.1.0-alpha.1_linux_aarch64.atpkg',
      'AT.AI_0.1.0-alpha.1_linux_aarch64.deb',
      'AT.AI_0.1.0-alpha.1_linux_x86_64.atpkg',
      'AT.AI_0.1.0-alpha.1_linux_x86_64.deb',
      'AT.AI_0.1.0-alpha.1_macos_aarch64.atpkg',
      'AT.AI_0.1.0-alpha.1_macos_aarch64.dmg',
      'AT.AI_0.1.0-alpha.1_macos_x86_64.atpkg',
      'AT.AI_0.1.0-alpha.1_macos_x86_64.dmg',
      'AT.AI_0.1.0-alpha.1_windows_x86_64.atpkg',
      'AT.AI_0.1.0-alpha.1_windows_x86_64.exe'
    ]);
  });

  it('audits the exact service, notices, UI, manifest, and signature entries', () => {
    expect(requiredPluginReleaseEntries('linux')).toEqual([
      'LICENSE',
      'THIRD_PARTY_NOTICES.md',
      'manifest.json',
      'manifest.sig',
      'native/atai-service',
      'ui/index.html'
    ]);
    expect(requiredPluginReleaseEntries('windows')).toContain('native/atai-service.exe');
  });

  it('rejects missing, empty, directory, and extra release assets', () => {
    const expected = expectedReleaseAssets('0.1.0-alpha.1');
    const valid = expected.map((name) => ({ name, isFile: true, size: 1 }));
    expect(() => assertReleaseAssetSet(valid, '0.1.0-alpha.1')).not.toThrow();
    expect(() => assertReleaseAssetSet(valid.slice(1), '0.1.0-alpha.1')).toThrow(/exact/);
    expect(() => assertReleaseAssetSet([...valid, {
      name: 'unexpected.txt', isFile: true, size: 1
    }], '0.1.0-alpha.1')).toThrow(/exact/);
    expect(() => assertReleaseAssetSet(valid.map((entry, index) => (
      index === 0 ? { ...entry, size: 0 } : entry
    )), '0.1.0-alpha.1')).toThrow(/empty/);
    expect(() => assertReleaseAssetSet(valid.map((entry, index) => (
      index === 0 ? { ...entry, isFile: false } : entry
    )), '0.1.0-alpha.1')).toThrow(/regular files/);
  });

  it('declares the five native target pipeline and verifies assets before publishing', () => {
    const workflow = readFileSync('.github/workflows/release.yml', 'utf8');

    for (const target of [
      'aarch64-apple-darwin',
      'x86_64-apple-darwin',
      'aarch64-unknown-linux-gnu',
      'x86_64-unknown-linux-gnu',
      'x86_64-pc-windows-msvc'
    ]) expect(workflow).toContain(target);
    for (const runner of [
      'macos-15',
      'macos-15-intel',
      'ubuntu-24.04-arm',
      'ubuntu-24.04',
      'windows-latest'
    ]) expect(workflow).toContain(runner);

    expect(workflow).toContain('needs: test');
    expect(workflow).toContain('libwebkit2gtk-4.1-dev');
    expect(workflow).toContain('cargo fmt --check --all');
    expect(workflow).toContain('cargo test --manifest-path src-tauri/Cargo.toml');
    expect(workflow).toContain('ATAI_RELEASE_TARGET: ${{ matrix.target }}');
    expect(workflow).toContain('pnpm stage:service --release');
    expect(workflow).toContain('pnpm tauri:build -- --target ${{ matrix.target }}');
    expect(workflow).toContain('pnpm package:plugin');
    expect(workflow).toContain('ATAI_PUBLISHER_KEY_ID');
    expect(workflow).toContain('ATAI_PUBLISHER_PRIVATE_KEY');
    expect(workflow).toContain('ATAI_PUBLISHER_PUBLIC_KEY');
    expect(workflow).toContain('artifacts/AT.AI_${VERSION}_${OS}_${ARCH}.atpkg');
    expect(workflow).toContain('name: ai-${{ matrix.label }}');
    expect(workflow).not.toContain('--test-signing');
    expect(workflow).not.toContain('ATTEMPLATE_');
    expect(workflow).not.toContain('ATNETWORK_');
    expect(workflow).not.toContain('AT.Network_');
    expect(workflow).not.toContain('network-${{ matrix.label }}');
    expect(workflow).not.toContain('python/');

    for (const versionFile of [
      "p='package.json'",
      "p='src-tauri/tauri.conf.json'",
      'Cargo.toml',
      'src-tauri/Cargo.toml'
    ]) expect(workflow).toContain(versionFile);
    expect(workflow).toContain("if: startsWith(github.ref, 'refs/tags/v')");
    const verify = workflow.indexOf('scripts/verify-release.mjs assets');
    const publish = workflow.indexOf('gh release create');
    expect(verify).toBeGreaterThan(-1);
    expect(publish).toBeGreaterThan(verify);

    const buildJob = workflow.slice(workflow.indexOf('  build:'), workflow.indexOf('  release:'));
    expect(buildJob.indexOf('pnpm install --frozen-lockfile'))
      .toBeLessThan(buildJob.indexOf('scripts/verify-release.mjs versions'));
  });
});
