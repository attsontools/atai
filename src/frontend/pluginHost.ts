import type { NetworkHost, NetworkMethod } from './host';

const APP_ID = 'com.attson.network';
const REQUIRED_CAPABILITIES = ['host.theme.read', 'host.network.diagnostics'] as const;

interface PluginConnection {
  handshake(): Promise<{ theme: 'dark' | 'light'; capabilities: string[] }>;
  call(method: string, params?: unknown): Promise<unknown>;
  onThemeChange?(listener: (theme: 'dark' | 'light') => void): () => void;
  close(): void;
}

type ConnectPlugin = (appId: string) => Promise<PluginConnection>;

export function createPluginHost(
  connect: ConnectPlugin,
  dependencies: { applyTheme(theme: 'dark' | 'light'): void } = { applyTheme() {} }
): NetworkHost {
  let connection: PluginConnection | null = null;
  let removeThemeListener: (() => void) | null = null;

  function requireConnection() {
    if (!connection) throw new Error('NETWORK_SERVICE_NOT_CONNECTED');
    return connection;
  }

  return {
    async ready() {
      removeThemeListener?.();
      removeThemeListener = null;
      connection?.close();
      connection = await connect(APP_ID);
      const handshake = await connection.handshake();
      const missing = REQUIRED_CAPABILITIES.find(
        (capability) => !handshake.capabilities.includes(capability)
      );
      if (missing) {
        connection.close();
        connection = null;
        throw new Error(`HOST_PERMISSION_DENIED: ${missing}`);
      }
      dependencies.applyTheme(handshake.theme);
      removeThemeListener = connection.onThemeChange?.(dependencies.applyTheme) ?? null;
    },
    async request<T>(method: NetworkMethod, params: unknown): Promise<T> {
      return await requireConnection().call('host.network.diagnostics', { method, params }) as T;
    },
    async dispose() {
      removeThemeListener?.();
      removeThemeListener = null;
      connection?.close();
      connection = null;
    }
  };
}
