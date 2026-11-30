import { describe, expect, it } from 'vitest';

import { createPluginHost } from '../src/frontend/pluginHost';

const capabilities = ['host.theme.read', 'host.ai.chat'];

describe('plugin AI host', () => {
  it('handshakes before routing AI requests and attachment selection through Host API 2.x', async () => {
    const calls: Array<[string, unknown]> = [];
    let handshaken = false;
    let closed = false;
    const host = createPluginHost(async (appId) => {
      expect(appId).toBe('com.attson.ai');
      return {
        async handshake() {
          handshaken = true;
          return { theme: 'dark' as const, capabilities };
        },
        async call(method: string, params?: unknown) {
          expect(handshaken).toBe(true);
          calls.push([method, params]);
          if (method === 'host.ai.pickAttachment') {
            return {
              cancelled: false,
              token: 'attachment-token',
              name: 'diagram.png',
              mime: 'image/png'
            };
          }
          return [{ id: 'provider-1', name: 'OpenAI' }];
        },
        onNotification() { return () => undefined; },
        close() { closed = true; }
      };
    });

    await host.ready();
    await expect(host.request('ai.providers.list')).resolves.toEqual([
      { id: 'provider-1', name: 'OpenAI' }
    ]);
    await expect(host.pickAttachment()).resolves.toEqual({
      token: 'attachment-token',
      name: 'diagram.png',
      mime: 'image/png'
    });

    expect(calls).toEqual([
      ['host.ai.chat', { method: 'ai.providers.list', params: {} }],
      ['host.ai.pickAttachment', {}]
    ]);

    await host.dispose();
    expect(closed).toBe(true);
  });

  it('subscribes to Host message events and removes the subscription on dispose', async () => {
    let notificationListener: ((event: unknown) => void) | undefined;
    let removed = false;
    const host = createPluginHost(async () => ({
      handshake: async () => ({ theme: 'light' as const, capabilities }),
      call: async () => ({}),
      onNotification(method, listener) {
        expect(method).toBe('host.ai.messageEvent');
        notificationListener = listener;
        return () => { removed = true; };
      },
      close() {}
    }));
    const received: unknown[] = [];

    await host.ready();
    const remove = host.onMessageEvent((event) => received.push(event));
    notificationListener?.({
      type: 'ai.message.delta',
      sessionId: 'session-1',
      messageId: 'message-1',
      sequence: 1,
      text: 'Hello'
    });

    expect(received).toEqual([{
      type: 'ai.message.delta',
      sessionId: 'session-1',
      messageId: 'message-1',
      sequence: 1,
      text: 'Hello'
    }]);
    remove();
    expect(removed).toBe(true);
  });

  it.each([
    ['host.theme.read', ['host.ai.chat']],
    ['host.ai.chat', ['host.theme.read']]
  ])('rejects readiness without %s', async (missing, granted) => {
    let closed = false;
    const host = createPluginHost(async () => ({
      handshake: async () => ({ theme: 'light' as const, capabilities: granted }),
      call: async () => ({}),
      onNotification: () => () => undefined,
      close() { closed = true; }
    }));

    await expect(host.ready()).rejects.toThrow(`HOST_PERMISSION_DENIED: ${missing}`);
    expect(closed).toBe(true);
  });
});
