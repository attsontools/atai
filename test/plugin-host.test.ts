import { describe, expect, it } from 'vitest';

import { createPluginHost } from '../src/frontend/pluginHost';

const capabilities = ['host.theme.read', 'host.network.diagnostics'];

describe('plugin network host', () => {
  it('handshakes before routing diagnostics requests through Host API 2.x', async () => {
    const calls: Array<[string, unknown]> = [];
    let handshaken = false;
    let closed = false;
    const host = createPluginHost(async (appId) => {
      expect(appId).toBe('com.attson.network');
      return {
        async handshake() {
          handshaken = true;
          return { theme: 'dark' as const, capabilities };
        },
        async call(method: string, params?: unknown) {
          expect(handshaken).toBe(true);
          calls.push([method, params]);
          return { transmitted: 4, received: 4 };
        },
        close() { closed = true; }
      };
    });

    await host.ready();
    await expect(host.request('network.ping', {
      host: 'example.com',
      count: 4,
      timeoutSeconds: 2
    })).resolves.toEqual({ transmitted: 4, received: 4 });

    expect(calls).toEqual([[
      'host.network.diagnostics',
      {
        method: 'network.ping',
        params: { host: 'example.com', count: 4, timeoutSeconds: 2 }
      }
    ]]);

    await host.dispose();
    expect(closed).toBe(true);
  });

  it.each([
    ['host.theme.read', ['host.network.diagnostics']],
    ['host.network.diagnostics', ['host.theme.read']]
  ])('rejects readiness without %s', async (missing, granted) => {
    let closed = false;
    const host = createPluginHost(async () => ({
      handshake: async () => ({ theme: 'light' as const, capabilities: granted }),
      call: async () => ({}),
      close() { closed = true; }
    }));

    await expect(host.ready()).rejects.toThrow(`HOST_PERMISSION_DENIED: ${missing}`);
    expect(closed).toBe(true);
  });
});
