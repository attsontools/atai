import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';

import type { AiHost, AiMessageEvent, AiMethod, PickedAiAttachment } from './host';

interface OpenOptions {
  multiple: false;
  filters: Array<{ name: string; extensions: string[] }>;
}

export interface StandaloneDependencies {
  invoke(command: string, args?: unknown): Promise<unknown>;
  listen(
    event: string,
    listener: (event: { payload: unknown }) => void
  ): Promise<() => void>;
  open(options: OpenOptions): Promise<string | string[] | null>;
}

export function createStandaloneHost(
  dependencies: StandaloneDependencies = browserDependencies()
): AiHost {
  const removers = new Set<() => void>();
  const pendingListeners = new Set<Promise<void>>();

  return {
    async ready() {
      await dependencies.invoke('ai_service_connect');
    },
    async request<T>(method: AiMethod, params: unknown = {}): Promise<T> {
      return await dependencies.invoke('ai_service_request', {
        method,
        params: method === 'ai.attachments.import' ? localAttachmentParams(params) : params
      }) as T;
    },
    async pickAttachment(): Promise<PickedAiAttachment | null> {
      const selected = await dependencies.open({
        multiple: false,
        filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'webp'] }]
      });
      if (typeof selected !== 'string') return null;
      return {
        token: selected,
        name: fileName(selected),
        mime: imageMime(selected)
      };
    },
    onMessageEvent(listener) {
      let active = true;
      let registeredRemove: (() => void) | null = null;
      const registration = dependencies.listen('ai://message-event', (event) => {
        listener(event.payload as AiMessageEvent);
      }).then((remove) => {
        if (!active) {
          remove();
          return;
        }
        registeredRemove = remove;
        removers.add(remove);
      }).finally(() => {
        pendingListeners.delete(registration);
      });
      pendingListeners.add(registration);

      return () => {
        if (!active) return;
        active = false;
        if (registeredRemove) {
          registeredRemove();
          removers.delete(registeredRemove);
          registeredRemove = null;
        }
      };
    },
    async dispose() {
      await Promise.allSettled([...pendingListeners]);
      for (const remove of removers) remove();
      removers.clear();
    }
  };
}

function browserDependencies(): StandaloneDependencies {
  return {
    invoke,
    listen: async (event, listener) => await listen(event, listener),
    open: (options) => open(options as Parameters<typeof open>[0])
  };
}

function fileName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

function imageMime(path: string): PickedAiAttachment['mime'] {
  const extension = path.split('.').pop()?.toLowerCase();
  if (extension === 'png') return 'image/png';
  if (extension === 'webp') return 'image/webp';
  return 'image/jpeg';
}

function localAttachmentParams(params: unknown): unknown {
  if (!params || typeof params !== 'object' || Array.isArray(params)) return params;
  const { token, ...rest } = params as Record<string, unknown>;
  return { sourcePath: token, ...rest };
}
