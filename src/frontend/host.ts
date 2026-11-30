export type NetworkMethod =
  | 'network.ping'
  | 'network.ports.check'
  | 'network.dns.resolve';

export interface NetworkHost {
  ready(): Promise<void>;
  request<T>(method: NetworkMethod, params: unknown): Promise<T>;
  dispose(): Promise<void>;
}
