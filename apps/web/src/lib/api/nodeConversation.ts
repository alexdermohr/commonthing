export interface TitleChange {
  changed_at: string;
  previous_title: string | null;
  moderated: boolean;
}

type NodeAccess = "public" | "private_author" | "private_reader";

export interface PublicConversation {
  /** Live node access or a public map reference. Older servers may omit it. */
  node_access?: NodeAccess;
  id: string;
  conversation_type:
    | "node"
    | "governance_proposal"
    | "webgemeindezentrum"
    | "standalone";
  /** Only an active conversation takes contributions; the others are read. */
  lifecycle_state: "active" | "closed" | "archived";
  title: string | null;
  title_moderated: boolean;
  /** Renames since others contributed; absent while an older API answers. */
  title_changes?: TitleChange[];
  webgemeindezentrum_id: string | null;
  proposal_id: string | null;
  related_node_id: string | null;
  related_node_title: string | null;
  created_by_account_id: string | null;
  created_by_title: string | null;
  node_id: string | null;
  node_id_snapshot: string | null;
  node_title_snapshot: string | null;
  visibility: "public";
  created_at: string;
  updated_at: string;
  archived_at: string | null;
  deleted_at: string | null;
}

interface NodeConversationBase {
  id: string;
  conversation_type: "node";
  visibility: "public";
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}

export interface ActiveNodeConversation extends NodeConversationBase {
  node_access?: NodeAccess;
  lifecycle_state: "active";
  node_id: string;
  node_id_snapshot: null;
  node_title_snapshot: null;
  archived_at: null;
}

export interface ArchivedNodeConversation extends NodeConversationBase {
  lifecycle_state: "archived";
  node_id: null;
  node_id_snapshot: string;
  node_title_snapshot: string;
  archived_at: string;
}

export type NodeConversation =
  | ActiveNodeConversation
  | ArchivedNodeConversation;

/** Optional marks an author gives a contribution. */
export type MessagePurpose = "frage" | "quelle";
/** What a reader can narrow a conversation to. */
export type ConversationAspect = MessagePurpose | "einwand";
export type ReferenceKind = "verweist_auf" | "wendet_ein_gegen";

export interface MessageReferenceInput {
  kind: ReferenceKind;
  message_id: string;
  revision: number;
}

export interface MessageReference extends MessageReferenceInput {
  state: "current" | "changed" | "removed";
  author_title: string;
  excerpt: string | null;
}

export interface ConversationMessage {
  id: string;
  conversation_id: string;
  author_account_id: string | null;
  author_title: string;
  content: string | null;
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
  revision: number;
  revised_at: string | null;
  purpose: MessagePurpose | null;
  removed_by: "author" | "administration" | null;
  references: MessageReference[];
}

export type AspectCounts = Record<ConversationAspect, number>;

export interface MessagePage {
  items: ConversationMessage[];
  page: {
    limit: number;
    next_cursor: string | null;
    has_more: boolean;
  };
  change_cursor: string;
  aspects: AspectCounts;
}

export interface MessageChanges {
  items: ConversationMessage[];
  next_since: string;
  has_more: boolean;
  aspects: AspectCounts;
}

export interface MessageRevision {
  revision: number;
  content: string;
  created_at: string;
}

interface ErrorPayload {
  code?: unknown;
  message?: unknown;
  current?: unknown;
}

function canonicalUtcTimestamp(value: string): string {
  const match = value.match(
    /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(?:\.(\d{1,9}))?Z$/,
  );
  if (!match) return value;
  return `${match[1]}.${(match[2] ?? "").padEnd(9, "0")}Z`;
}

export function compareApiTimestamps(left: string, right: string): number {
  return canonicalUtcTimestamp(left).localeCompare(
    canonicalUtcTimestamp(right),
  );
}

export class NodeConversationApiError extends Error {
  constructor(
    public readonly status: number,
    public readonly code: string,
    message: string,
    public readonly current?: ConversationMessage,
  ) {
    super(message);
    this.name = "NodeConversationApiError";
  }
}

export async function conversationRequest<T>(
  path: string,
  init?: RequestInit,
): Promise<T> {
  const response = await fetch(path, {
    credentials: "include",
    ...init,
    headers: {
      ...(init?.body ? { "Content-Type": "application/json" } : {}),
      ...init?.headers,
    },
  });
  if (!response.ok) {
    const payload = (await response.json().catch(() => ({}))) as ErrorPayload;
    throw new NodeConversationApiError(
      response.status,
      typeof payload.code === "string" ? payload.code : "request_failed",
      typeof payload.message === "string"
        ? payload.message
        : `HTTP ${response.status}`,
      payload.current as ConversationMessage | undefined,
    );
  }
  return response.json() as Promise<T>;
}

export function getNodeConversation(
  nodeId: string,
  signal?: AbortSignal,
): Promise<ActiveNodeConversation> {
  return conversationRequest<ActiveNodeConversation>(
    `/api/nodes/${encodeURIComponent(nodeId)}/conversation`,
    { signal },
  );
}

export function getConversation(
  conversationId: string,
  signal?: AbortSignal,
): Promise<PublicConversation> {
  return conversationRequest<PublicConversation>(
    `/api/conversations/${encodeURIComponent(conversationId)}`,
    { signal },
  );
}

export function listConversationMessages(
  conversationId: string,
  cursor?: string | null,
  signal?: AbortSignal,
  aspect?: ConversationAspect | null,
): Promise<MessagePage> {
  const query = new URLSearchParams({ limit: "50" });
  if (cursor) query.set("cursor", cursor);
  if (aspect) query.set("aspect", aspect);
  return conversationRequest<MessagePage>(
    `/api/conversations/${encodeURIComponent(conversationId)}/messages?${query}`,
    { signal },
  );
}

/** Everything written, edited or removed since a known position. */
export function listMessageChanges(
  conversationId: string,
  since: string,
  signal?: AbortSignal,
): Promise<MessageChanges> {
  const query = new URLSearchParams({ since });
  return conversationRequest<MessageChanges>(
    `/api/conversations/${encodeURIComponent(conversationId)}/changes?${query}`,
    { signal },
  );
}

export function listMessageRevisions(
  conversationId: string,
  messageId: string,
): Promise<{ items: MessageRevision[]; message: ConversationMessage }> {
  return conversationRequest(
    `/api/conversations/${encodeURIComponent(conversationId)}/messages/${encodeURIComponent(messageId)}/revisions`,
  );
}

export function createConversationMessage(
  conversationId: string,
  content: string,
  idempotencyKey: string,
  options: {
    purpose?: MessagePurpose;
    references?: MessageReferenceInput[];
  } = {},
): Promise<ConversationMessage> {
  return conversationRequest<ConversationMessage>(
    `/api/conversations/${encodeURIComponent(conversationId)}/messages`,
    {
      method: "POST",
      headers: { "Idempotency-Key": idempotencyKey },
      body: JSON.stringify({ content, ...options }),
    },
  );
}

export function updateConversationMessage(
  conversationId: string,
  messageId: string,
  changes: string | { purpose: MessagePurpose | null },
  updatedAt: string,
): Promise<ConversationMessage> {
  return conversationRequest<ConversationMessage>(
    `/api/conversations/${encodeURIComponent(conversationId)}/messages/${encodeURIComponent(messageId)}`,
    {
      method: "PATCH",
      headers: { "If-Match": `"${updatedAt}"` },
      body: JSON.stringify(
        typeof changes === "string" ? { content: changes } : changes,
      ),
    },
  );
}

export function tombstoneConversationMessage(
  conversationId: string,
  messageId: string,
  updatedAt: string,
): Promise<ConversationMessage> {
  return conversationRequest<ConversationMessage>(
    `/api/conversations/${encodeURIComponent(conversationId)}/messages/${encodeURIComponent(messageId)}`,
    {
      method: "DELETE",
      headers: { "If-Match": `"${updatedAt}"` },
    },
  );
}
