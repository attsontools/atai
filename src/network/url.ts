export interface QueryPair {
  key: string;
  value: string;
}

export interface ParsedNetworkUrl {
  protocol: string;
  username: string;
  password: string;
  hostname: string;
  port: string;
  pathname: string;
  search: string;
  hash: string;
  queryPairs: QueryPair[];
  origin: string;
}

export function parseNetworkUrl(value: string): ParsedNetworkUrl {
  const url = new URL(value.trim());
  return {
    protocol: url.protocol.replace(/:$/, ''),
    username: url.username,
    password: url.password,
    hostname: url.hostname,
    port: url.port,
    pathname: url.pathname,
    search: url.search,
    hash: url.hash,
    queryPairs: Array.from(url.searchParams, ([key, pairValue]) => ({
      key,
      value: pairValue
    })),
    origin: url.origin
  };
}
