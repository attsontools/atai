import type {
  AiHost,
  AiMessageEvent,
  AiMethod,
  PickedAiAttachment
} from './host';

const APP_ID = 'com.attson.ai';
const REQUIRED_CAPABILITIES = ['host.theme.read', 'host.ai.chat'] as const;

interface PluginConnection {
  handshake(): Promise<{ theme: 'dark' | 'light'; capabilities: string[] }>;
  call(method: string, params?: unknown): Promise<unknown>;
  onNotification(method: string, listener: (event: unknown) => void): () => void;
  onThemeChange?(listener: (theme: 'dark' | 'light') => void): () => void;
  close(): void;
}

type ConnectPlugin = (appId: string) => Promise<PluginConnection>;

export function createPluginHost(
  connect: ConnectPlugin,
  dependencies: { applyTheme(theme: 'dark' | 'light'): void } = { applyTheme() {} }
): AiHost {
  let connection: PluginConnection | null = null;
  let removeThemeListener: (() => void) | null = null;
  const eventListeners = new Set<() => void>();

  function requireConnection() {
    if (!connection) throw new Error('AI_SERVICE_NOT_CONNECTED');
    return connection;
  }

  function removeEventListeners() {
    for (const remove of eventListeners) remove();
    eventListeners.clear();
  }

  return {
    async ready() {
      removeThemeListener?.();
      removeThemeListener = null;
      removeEventListeners();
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
    async request<T>(method: AiMethod, params: unknown = {}): Promise<T> {
      return await requireConnection().call('host.ai.chat', { method, params }) as T;
    },
    async pickAttachment(): Promise<PickedAiAttachment | null> {
      const result = asRecord(await requireConnection().call('host.ai.pickAttachment', {}));
      if (result.cancelled === true) return null;
      if (
        result.cancelled !== false
        || typeof result.token !== 'string'
        || typeof result.name !== 'string'
        || !isImageMime(result.mime)
      ) throw new Error('AI_HOST_RESPONSE_INVALID');
      return { token: result.token, name: result.name, mime: result.mime };
    },
    onMessageEvent(listener) {
      const removeNotification = requireConnection().onNotification(
        'host.ai.messageEvent',
        (event) => listener(event as AiMessageEvent)
      );
      let active = true;
      const remove = () => {
        if (!active) return;
        active = false;
        eventListeners.delete(remove);
        removeNotification();
      };
      eventListeners.add(remove);
      return remove;
    },
    async dispose() {
      removeThemeListener?.();
      removeThemeListener = null;
      removeEventListeners();
      connection?.close();
      connection = null;
    }
  };
}

function asRecord(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    throw new Error('AI_HOST_RESPONSE_INVALID');
  }
  return value as Record<string, unknown>;
}

function isImageMime(value: unknown): value is PickedAiAttachment['mime'] {
  return value === 'image/png' || value === 'image/jpeg' || value === 'image/webp';
}
