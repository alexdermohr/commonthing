import {
  conversationRequest,
  type PublicConversation,
} from "./nodeConversation";

export interface ConversationListItem extends PublicConversation {
  last_activity_at: string;
  message_count: number;
  last_message: {
    author_title: string;
    excerpt: string;
    created_at: string;
  } | null;
}

export interface ConversationPage {
  items: ConversationListItem[];
  page: { limit: number; next_cursor: string | null; has_more: boolean };
}

export interface NodeReference {
  id: string;
  title: string;
}

export function conversationHref(id: string, messageId?: string): string {
  const query = new URLSearchParams({ id });
  if (messageId) query.set("beitrag", messageId);
  return `/gespraeche?${query}`;
}

export function newConversationHref(node?: NodeReference): string {
  const query = new URLSearchParams({ neu: "1" });
  if (node) {
    query.set("knoten", node.id);
    query.set("titel", node.title);
  }
  return `/gespraeche?${query}`;
}

export function listConversations(
  options: {
    query?: string;
    nodeId?: string;
    cursor?: string | null;
    limit?: number;
    signal?: AbortSignal;
  } = {},
): Promise<ConversationPage> {
  const params = new URLSearchParams({ limit: String(options.limit ?? 20) });
  if (options.query?.trim()) params.set("q", options.query.trim());
  if (options.nodeId) params.set("node_id", options.nodeId);
  if (options.cursor) params.set("cursor", options.cursor);
  return conversationRequest<ConversationPage>(`/api/conversations?${params}`, {
    signal: options.signal,
  });
}

export function createConversation(
  input: { title: string; content?: string; related_node_id?: string },
  idempotencyKey: string,
): Promise<PublicConversation> {
  return conversationRequest<PublicConversation>("/api/conversations", {
    method: "POST",
    headers: { "Idempotency-Key": idempotencyKey },
    body: JSON.stringify(input),
  });
}

export function updateConversation(
  conversation: PublicConversation,
  changes: { title?: string; related_node_id?: string | null },
): Promise<PublicConversation> {
  return conversationRequest<PublicConversation>(
    `/api/conversations/${encodeURIComponent(conversation.id)}`,
    {
      method: "PATCH",
      headers: { "If-Match": `"${conversation.updated_at}"` },
      body: JSON.stringify(changes),
    },
  );
}

export function removeEmptyConversation(
  conversation: PublicConversation,
): Promise<{ id: string; effect: string }> {
  return conversationRequest(
    `/api/conversations/${encodeURIComponent(conversation.id)}`,
    {
      method: "DELETE",
      headers: { "If-Match": `"${conversation.updated_at}"` },
    },
  );
}
