import { describe, expect, it } from 'vitest';

import { parseNetworkUrl } from './url';

describe('parseNetworkUrl', () => {
  it('preserves URL components and duplicate query parameters', () => {
    expect(parseNetworkUrl('https://user:secret@[2001:db8::1]:8443/a?x=1&x=2#top'))
      .toMatchObject({
        protocol: 'https',
        username: 'user',
        password: 'secret',
        hostname: '[2001:db8::1]',
        port: '8443',
        pathname: '/a',
        queryPairs: [{ key: 'x', value: '1' }, { key: 'x', value: '2' }],
        hash: '#top'
      });
  });

  it('rejects invalid absolute URLs', () => {
    expect(() => parseNetworkUrl('not a url')).toThrow();
  });
});
