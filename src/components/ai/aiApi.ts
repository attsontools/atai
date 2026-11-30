import { host } from '@runtime-host';
import type {
  AiProvider, AiModel, AiSession, AiSessionSummary, AiMessage,
  AiContentPart, ProviderModelInfo, AiImportSummary, AiAttachment
} from '../../types/ai';

export function createAiApi() {
  return {
    listProviders: () => host.request<AiProvider[]>('ai.providers.list'),
    upsertProvider: (provider: AiProvider) =>
      host.request<AiProvider>('ai.providers.upsert', { provider }),
    deleteProvider: (id: string) => host.request<void>('ai.providers.delete', { id }),
    listModels: (providerId?: string) =>
      host.request<AiModel[]>('ai.models.list', { providerId: providerId ?? null }),
    upsertModel: (model: AiModel) => host.request<AiModel>('ai.models.upsert', { model }),
    deleteModel: (id: string) => host.request<void>('ai.models.delete', { id }),
    fetchProviderModels: (providerId: string) =>
      host.request<ProviderModelInfo[]>('ai.providers.models.fetch', { providerId }),
    listSessions: (search?: string) =>
      host.request<AiSession[]>('ai.sessions.list', { search: search ?? null }),
    createSession: (title?: string, modelId?: string) =>
      host.request<AiSession>('ai.sessions.create', {
        title: title ?? null,
        modelId: modelId ?? null
      }),
    getSession: (id: string) => host.request<AiSessionSummary>('ai.sessions.get', { id }),
    updateSession: (id: string, patch: { title?: string; systemPrompt?: string; modelId?: string }) =>
      host.request<AiSession>('ai.sessions.update', {
        id,
        title: patch.title ?? null,
        systemPrompt: patch.systemPrompt ?? null,
        modelId: patch.modelId ?? null
      }),
    deleteSession: (id: string) => host.request<void>('ai.sessions.delete', { id }),
    send: (sessionId: string, userContent: AiContentPart[]) =>
      host.request<string>('ai.messages.send', { sessionId, userContent }),
    cancel: (assistantMessageId: string) =>
      host.request<boolean>('ai.messages.cancel', { assistantMessageId }),
    retry: (assistantMessageId: string) =>
      host.request<string>('ai.messages.retry', { assistantMessageId }),
    exportSession: (sessionId: string, format: 'markdown' | 'json') =>
      host.request<string>('ai.sessions.export', { sessionId, format }),
    exportConfig: (includeKeys: boolean) =>
      host.request<string>('ai.config.export', { includeKeys }),
    importConfig: (json: string) =>
      host.request<AiImportSummary>('ai.config.import', { json }),
    async importAttachment(): Promise<AiAttachment | null> {
      const picked = await host.pickAttachment();
      if (!picked) return null;
      return await host.request<AiAttachment>('ai.attachments.import', picked);
    }
  };
}

export type AiApi = ReturnType<typeof createAiApi>;

export async function subscribeAiDelta(
  messageId: string,
  onDelta: (text: string) => void,
  onDone: (payload: { status: string; promptTokens?: number; completionTokens?: number; error?: string }) => void,
): Promise<() => void> {
  return host.onMessageEvent((event) => {
    if (event.messageId !== messageId) return;
    if (event.type === 'ai.message.delta') {
      onDelta(event.text);
      return;
    }
    onDone({
      status: event.status,
      promptTokens: event.promptTokens,
      completionTokens: event.completionTokens,
      error: event.error ?? undefined
    });
  });
}
