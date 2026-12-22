import { hasRenderableMapPosition } from "../map/coordinates";
import { knottingTagDisplayLabel } from "../knottingTopics";
import type { MapEntityNode, Node } from "$lib/map/types";

export const MAX_SEARCH_QUERY_CHARS = 512;
const DEFAULT_SEARCH_LIMIT = 10;

export type NodeSearchStatus =
  | "idle"
  | "loading"
  // Lexical results are shown; the semantic addition is still on its way.
  | "refining"
  | "ready"
  | "invalid"
  | "rate_limited"
  | "unavailable"
  | "error";

export interface NodeSearchResponse {
  items: Node[];
  mode: string;
  fallback_reason?: string;
  generation_id: string;
  offset: number;
}

export interface SearchNodesOptions {
  kinds?: string[];
  tags?: string[];
  limit?: number;
  /** `lexical` answers without waiting for the query embedding. */
  stage?: "lexical";
  signal?: AbortSignal;
  fetcher?: typeof fetch;
  apiBase?: string;
}

export class SearchApiError extends Error {
  constructor(
    public readonly status: number,
    public readonly retryAfterSeconds: number | null = null,
  ) {
    super(`Search request failed with HTTP ${status}`);
    this.name = "SearchApiError";
  }
}

export function searchErrorStatus(error: unknown): NodeSearchStatus {
  if (!(error instanceof SearchApiError)) return "error";
  if (error.status === 429) return "rate_limited";
  if (error.status === 400) return "invalid";
  if (error.status === 503) return "unavailable";
  return "error";
}

export function searchErrorMessage(status: NodeSearchStatus): string {
  switch (status) {
    case "rate_limited":
      return "Zu viele Suchanfragen. Bitte versuche es in wenigen Sekunden erneut.";
    case "invalid":
      return "Der Suchbegriff ist ungültig. Bitte passe deine Eingabe an.";
    case "unavailable":
      return "Die Suche ist vorübergehend nicht verfügbar. Bitte versuche es später erneut.";
    default:
      return "Die sichere Knotensuche ist gerade nicht verfügbar. Es wird nicht auf eine lokale Knotensuche zurückgefallen.";
  }
}

function retryAfterSeconds(response: Response): number | null {
  if (response.status !== 429) return null;
  const header = response.headers.get("Retry-After");
  if (!header || !/^\d+$/.test(header.trim())) return null;
  const seconds = Number(header.trim());
  return Number.isSafeInteger(seconds) && seconds > 0 && seconds <= 86_400
    ? seconds
    : null;
}

export function nodeToMapEntity(node: Node): MapEntityNode | null {
  const location = node.location;
  if (!location || !hasRenderableMapPosition(location)) return null;
  return {
    type: "node",
    id: node.id,
    title: node.title,
    lat: location.lat,
    lon: location.lon,
    summary: node.summary,
    info: node.info,
    kind: node.kind,
    tags: node.tags,
    modules: node.modules,
    created_at: node.created_at,
    updated_at: node.updated_at,
  };
}

export function normalizeSearchQuery(query: string): string {
  return Array.from(query.trim()).slice(0, MAX_SEARCH_QUERY_CHARS).join("");
}

export async function searchNodes(
  query: string,
  options: SearchNodesOptions = {},
): Promise<NodeSearchResponse> {
  const normalizedQuery = normalizeSearchQuery(query);
  if (!normalizedQuery) {
    throw new Error("Search query must not be empty");
  }

  const params = new URLSearchParams({
    q: normalizedQuery,
    limit: String(options.limit ?? DEFAULT_SEARCH_LIMIT),
  });
  if (options.stage) params.set("stage", options.stage);
  const kinds = Array.from(
    new Set((options.kinds ?? []).map((kind) => kind.trim()).filter(Boolean)),
  ).sort();
  if (kinds.length > 0) params.set("kinds", kinds.join(","));
  const tags = Array.from(
    new Set((options.tags ?? []).map((tag) => tag.trim()).filter(Boolean)),
  ).sort();
  if (tags.length > 0) params.set("tags", tags.join(","));

  const apiBase =
    options.apiBase ?? import.meta.env.PUBLIC_GEWEBE_API_BASE ?? "";
  const fetcher = options.fetcher ?? fetch;
  const response = await fetcher(`${apiBase}/api/search?${params.toString()}`, {
    credentials: "include",
    headers: { Accept: "application/json" },
    signal: options.signal,
  });
  if (!response.ok) {
    throw new SearchApiError(response.status, retryAfterSeconds(response));
  }
  return (await response.json()) as NodeSearchResponse;
}

/**
 * Reports lexical results through `onLexical` as soon as they exist, then
 * resolves with the complete ones.
 *
 * The stages run one after the other on purpose. Semantic results are only
 * appended behind lexical ones, so a full lexical page is final and the server
 * is spared the embedding, as it is for every query replaced while typing.
 */
export async function searchNodesStaged(
  query: string,
  options: Omit<SearchNodesOptions, "stage">,
  onLexical: (response: NodeSearchResponse) => void,
): Promise<NodeSearchResponse> {
  const lexical = await searchNodes(query, { ...options, stage: "lexical" });
  // A server without stages ignores the parameter and answers completely.
  if (lexical.mode !== "lexical") return lexical;
  if (lexical.items.length >= (options.limit ?? DEFAULT_SEARCH_LIMIT))
    return lexical;
  if (options.signal?.aborted) return lexical;
  onLexical(lexical);
  try {
    return await searchNodes(query, options);
  } catch (error) {
    // An overloaded or unreachable semantic stage must not take away valid
    // results. Any other refusal, such as a lost session, still counts.
    const degraded =
      error instanceof SearchApiError
        ? error.status === 429 || error.status >= 500
        : !options.signal?.aborted;
    if (!degraded) throw error;
    return { ...lexical, mode: "lexical_fallback" };
  }
}

export interface SimilarNodeSource {
  title?: string | null;
  kind?: string | null;
  summary?: string | null;
  info?: string | null;
  tags?: string[] | null;
}

export function buildSimilarNodeQuery(source: SimilarNodeSource): string {
  const readableTags = (source.tags ?? []).map(knottingTagDisplayLabel);
  const parts = [
    source.title,
    source.kind,
    source.summary,
    source.info,
    ...readableTags,
  ]
    .map((part) => part?.trim())
    .filter((part): part is string => Boolean(part));
  return Array.from(parts.join(" · "))
    .slice(0, MAX_SEARCH_QUERY_CHARS)
    .join("");
}
