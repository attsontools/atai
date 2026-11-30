import { describe, expect, it } from 'vitest';

import { createStandaloneHost } from '../src/frontend/standaloneHost';

describe('standalone AI host', () => {
  it('connects, requests AI data, and keeps the background service alive on disposal', async () => {
    const invokes: Array<[string, unknown]> = [];
    const host = createStandaloneHost({
      async invoke(command, args) {
        invokes.push([command, args]);
        if (command === 'ai_service_request') return [{ id: 'session-1', title: 'New chat' }];
        return null;
      },
      async listen() { return () => undefined; },
      async open() { return null; }
    });

    await host.ready();
    await expect(host.request('ai.sessions.list', { search: 'chat' }))
      .resolves.toEqual([{ id: 'session-1', title: 'New chat' }]);
    await host.dispose();

    expect(invokes).toEqual([
      ['ai_service_connect', undefined],
      ['ai_service_request', {
        method: 'ai.sessions.list',
        params: { search: 'chat' }
      }]
    ]);
  });

  it('selects supported images without reading their bytes in the webview', async () => {
    const invokes: Array<[string, unknown]> = [];
    const host = createStandaloneHost({
      async invoke(command, args) {
        invokes.push([command, args]);
        if (command === 'ai_service_request') {
          return {
            attachmentId: 'attachment-1',
            name: 'diagram.webp',
            mime: 'image/webp'
          };
        }
        return null;
      },
      async listen() { return () => undefined; },
      async open(options) {
        expect(options).toEqual({
          multiple: false,
          filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'webp'] }]
        });
        return '/Users/example/diagram.webp';
      }
    });

    const picked = await host.pickAttachment();
    expect(picked).toEqual({
      token: '/Users/example/diagram.webp',
      name: 'diagram.webp',
      mime: 'image/webp'
    });
    await expect(host.request('ai.attachments.import', picked)).resolves.toEqual({
      attachmentId: 'attachment-1',
      name: 'diagram.webp',
      mime: 'image/webp'
    });
    expect(invokes).toEqual([['ai_service_request', {
      method: 'ai.attachments.import',
      params: {
        sourcePath: '/Users/example/diagram.webp',
        name: 'diagram.webp',
        mime: 'image/webp'
      }
    }]]);
  });

  it('forwards service message events and removes listeners on disposal', async () => {
    let eventListener: ((event: { payload: unknown }) => void) | undefined;
    let removed = false;
    const host = createStandaloneHost({
      async invoke() { return null; },
      async listen(event, listener) {
        expect(event).toBe('ai://message-event');
        eventListener = listener;
        return () => { removed = true; };
      },
      async open() { return null; }
    });
    const received: unknown[] = [];

    const remove = host.onMessageEvent((event) => received.push(event));
    await Promise.resolve();
    eventListener?.({ payload: {
      type: 'ai.message.finished',
      sessionId: 'session-1',
      messageId: 'message-1',
      sequence: 2,
      status: 'done',
      promptTokens: 3,
      completionTokens: 5,
      error: null
    } });
    expect(received).toHaveLength(1);

    remove();
    await host.dispose();
    expect(removed).toBe(true);
  });

  it('settles disposal before an asynchronous listener registration completes', async () => {
    let resolveListener: ((remove: () => void) => void) | undefined;
    let removed = false;
    const host = createStandaloneHost({
      async invoke() { return null; },
      listen: () => new Promise((resolve) => { resolveListener = resolve; }),
      async open() { return null; }
    });

    host.onMessageEvent(() => undefined);
    const disposal = host.dispose();
    resolveListener?.(() => { removed = true; });

    await expect(disposal).resolves.toBeUndefined();
    expect(removed).toBe(true);
  });
});
