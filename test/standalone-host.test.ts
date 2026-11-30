import { describe, expect, it } from 'vitest';

import { createStandaloneHost } from '../src/frontend/standaloneHost';

describe('standalone network host', () => {
  it('connects, requests diagnostics, and disconnects the local service', async () => {
    const invokes: Array<[string, unknown]> = [];
    const host = createStandaloneHost({
      async invoke(command, args) {
        invokes.push([command, args]);
        if (command === 'network_service_request') return { addresses: ['203.0.113.1'] };
        return null;
      }
    });

    await host.ready();
    await expect(host.request('network.dns.resolve', { host: 'example.com' }))
      .resolves.toEqual({ addresses: ['203.0.113.1'] });
    await host.dispose();

    expect(invokes).toEqual([
      ['network_service_connect', undefined],
      ['network_service_request', {
        method: 'network.dns.resolve',
        params: { host: 'example.com' }
      }],
      ['network_service_disconnect', undefined]
    ]);
  });

  it('settles disposal when the local service is already unavailable', async () => {
    const host = createStandaloneHost({
      async invoke(command) {
        if (command === 'network_service_disconnect') throw new Error('service unavailable');
        return null;
      }
    });

    await expect(host.dispose()).resolves.toBeUndefined();
  });
});
