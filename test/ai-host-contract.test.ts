import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const aiRoot = join(process.cwd(), 'src/components/ai');

function componentSources(directory = aiRoot): Array<{ file: string; source: string }> {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return componentSources(path);
    if (!entry.name.endsWith('.vue') && !entry.name.endsWith('.ts')) return [];
    return [{ file: relative(process.cwd(), path), source: readFileSync(path, 'utf8') }];
  });
}

describe('AI component host boundary', () => {
  it('keeps Tauri, browser persistence, and browser file reads out of AI components', () => {
    expect(existsSync(aiRoot)).toBe(true);
    if (!existsSync(aiRoot)) return;

    const forbidden = [
      '@tauri-apps/api/core',
      '@tauri-apps/api/event',
      '@tauri-apps/plugin-dialog',
      'invoke(',
      'localStorage',
      'file.arrayBuffer()'
    ];
    for (const { file, source } of componentSources()) {
      for (const value of forbidden) {
        expect(source, `${file} contains ${value}`).not.toContain(value);
      }
    }
  });

  it('routes all AI operations through the runtime host', () => {
    const apiPath = join(aiRoot, 'aiApi.ts');
    expect(existsSync(apiPath)).toBe(true);
    if (!existsSync(apiPath)) return;

    const source = readFileSync(apiPath, 'utf8');
    expect(source).toContain("import { host } from '@runtime-host'");
    expect(source).toContain("host.request<AiProvider[]>('ai.providers.list'");
    expect(source).toContain("host.request<string>('ai.messages.send'");
    expect(source).toContain('host.onMessageEvent');
    expect(source).toContain('host.pickAttachment');
  });
});
