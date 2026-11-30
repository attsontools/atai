import { invoke } from '@tauri-apps/api/core';

import type { NetworkHost, NetworkMethod } from './host';

export interface StandaloneDependencies {
  invoke(command: string, args?: unknown): Promise<unknown>;
}

export function createStandaloneHost(
  dependencies: StandaloneDependencies = { invoke }
): NetworkHost {
  return {
    async ready() {
      await dependencies.invoke('network_service_connect');
    },
    async request<T>(method: NetworkMethod, params: unknown): Promise<T> {
      return await dependencies.invoke('network_service_request', { method, params }) as T;
    },
    async dispose() {
      await dependencies.invoke('network_service_disconnect').catch(() => undefined);
    }
  };
}
