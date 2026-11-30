// @ts-nocheck
import { describe, expect, it } from 'vitest';

import {
  assertReleaseAssetSet,
  expectedReleaseAssets,
  requiredPluginReleaseEntries
} from '../scripts/verify-release.mjs';

describe('Network release contract', () => {
  it('requires exactly five installers and five plugin packages', () => {
    const assets = expectedReleaseAssets('0.1.0-alpha.1');

    expect(assets).toHaveLength(10);
    expect(assets).toEqual([
      'AT.Network_0.1.0-alpha.1_linux_aarch64.atpkg',
      'AT.Network_0.1.0-alpha.1_linux_aarch64.deb',
      'AT.Network_0.1.0-alpha.1_linux_x86_64.atpkg',
      'AT.Network_0.1.0-alpha.1_linux_x86_64.deb',
      'AT.Network_0.1.0-alpha.1_macos_aarch64.atpkg',
      'AT.Network_0.1.0-alpha.1_macos_aarch64.dmg',
      'AT.Network_0.1.0-alpha.1_macos_x86_64.atpkg',
      'AT.Network_0.1.0-alpha.1_macos_x86_64.dmg',
      'AT.Network_0.1.0-alpha.1_windows_x86_64.atpkg',
      'AT.Network_0.1.0-alpha.1_windows_x86_64.exe'
    ]);
  });

  it('audits the exact service, notices, UI, manifest, and signature entries', () => {
    expect(requiredPluginReleaseEntries('linux')).toEqual([
      'LICENSE',
      'THIRD_PARTY_NOTICES.md',
      'manifest.json',
      'manifest.sig',
      'native/atnetwork-service',
      'ui/index.html'
    ]);
    expect(requiredPluginReleaseEntries('windows')).toContain('native/atnetwork-service.exe');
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
});
