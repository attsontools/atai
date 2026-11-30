export type AiMethod =
  | 'ai.providers.list'
  | 'ai.providers.upsert'
  | 'ai.providers.delete'
  | 'ai.providers.models.fetch'
  | 'ai.models.list'
  | 'ai.models.upsert'
  | 'ai.models.delete'
  | 'ai.sessions.list'
  | 'ai.sessions.create'
  | 'ai.sessions.get'
  | 'ai.sessions.update'
  | 'ai.sessions.delete'
  | 'ai.messages.send'
  | 'ai.messages.cancel'
  | 'ai.messages.retry'
  | 'ai.sessions.export'
  | 'ai.config.export'
  | 'ai.config.import'
  | 'ai.attachments.import';

export interface PickedAiAttachment {
  token: string;
  name: string;
  mime: 'image/png' | 'image/jpeg' | 'image/webp';
}

export interface AiMessageDeltaEvent {
  type: 'ai.message.delta';
  sessionId: string;
  messageId: string;
  sequence: number;
  text: string;
}

export interface AiMessageFinishedEvent {
  type: 'ai.message.finished';
  sessionId: string;
  messageId: string;
  sequence: number;
  status: 'done' | 'error' | 'cancelled';
  promptTokens: number;
  completionTokens: number;
  error: string | null;
}

export type AiMessageEvent = AiMessageDeltaEvent | AiMessageFinishedEvent;

export interface AiHost {
  ready(): Promise<void>;
  request<T>(method: AiMethod, params?: unknown): Promise<T>;
  pickAttachment(): Promise<PickedAiAttachment | null>;
  onMessageEvent(listener: (event: AiMessageEvent) => void): () => void;
  dispose(): Promise<void>;
}
