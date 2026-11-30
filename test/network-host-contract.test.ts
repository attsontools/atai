import { readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const componentsRoot = join(process.cwd(), 'src/components');

function componentSources(directory = componentsRoot): Array<{ file: string; source: string }> {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return componentSources(path);
    if (!entry.name.endsWith('.vue')) return [];
    return [{ file: relative(process.cwd(), path), source: readFileSync(path, 'utf8') }];
  });
}

describe('network component host boundary', () => {
  it('keeps Tauri and browser persistence out of components', () => {
    const forbidden = ['@tauri-apps/api/core', '@tauri-apps/plugin-dialog', 'invoke(', 'localStorage'];
    for (const { file, source } of componentSources()) {
      for (const value of forbidden) {
        expect(source, `${file} contains ${value}`).not.toContain(value);
      }
    }
  });

  it('routes diagnostics and URL parsing through shared contracts', () => {
    const ping = readFileSync(join(componentsRoot, 'network/PingPane.vue'), 'utf8');
    const port = readFileSync(join(componentsRoot, 'network/PortPane.vue'), 'utf8');
    const dns = readFileSync(join(componentsRoot, 'network/DnsPane.vue'), 'utf8');
    const url = readFileSync(join(componentsRoot, 'network/UrlPane.vue'), 'utf8');

    expect(ping).toContain("host.request<PingResponse>('network.ping'");
    expect(port).toContain("host.request<PortResponse>('network.ports.check'");
    expect(dns).toContain("host.request<DnsResponse>('network.dns.resolve'");
    expect(url).toContain("import { parseNetworkUrl");
    expect(url).toContain("parsed.value.password ? '••••••' : ''");
    expect(url).not.toContain("['密码', parsed.value.password]");
  });
});
