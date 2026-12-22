import { describe, expect, it, vi } from "vitest";
import {
  buildSimilarNodeQuery,
  MAX_SEARCH_QUERY_CHARS,
  SearchApiError,
  nodeToMapEntity,
  searchErrorMessage,
  searchErrorStatus,
  searchNodes,
  searchNodesStaged,
} from "./search";
import type { Node } from "$lib/map/types";

const NODE: Node = {
  id: "node-1",
  kind: "Werkstatt",
  title: "Radwerkstatt",
  created_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-02T00:00:00Z",
  summary: "Gemeinsam Fahrräder reparieren",
  info: "Offene Werkstatt",
  tags: ["Fahrrad", "Hilfe"],
  location: { lat: 54.9, lon: 8.3 },
};

function searchResponse(): Response {
  return new Response(
    JSON.stringify({
      items: [NODE],
      mode: "hybrid",
      generation_id: "generation-1",
      offset: 0,
    }),
    { status: 200, headers: { "Content-Type": "application/json" } },
  );
}

describe("searchNodes", () => {
  it.each([null, undefined])(
    "retains a nongeographic search result (%j) without a map entity",
    async (location) => {
      const node = { ...NODE, location };
      const response = await searchNodes("Commons", {
        fetcher: vi.fn<typeof fetch>(
          async () => new Response(JSON.stringify({ items: [node] })),
        ),
      });
      expect(response.items).toEqual([node]);
      expect(nodeToMapEntity(node)).toBeNull();
    },
  );

  it.each([
    { lat: NaN, lon: 10 },
    { lat: 91, lon: 10 },
    { lat: 53, lon: Infinity },
  ])("refuses invalid coordinates %j at the map boundary", (location) => {
    expect(nodeToMapEntity({ ...NODE, location })).toBeNull();
  });
  it("calls the authorized server search with credentials and stable kind filters", async () => {
    const fetcher = vi.fn<typeof fetch>(async () => searchResponse());

    const response = await searchNodes("  Fahrrad Hilfe  ", {
      kinds: ["Werkstatt", "Treffpunkt", "Werkstatt"],
      apiBase: "https://api.example.test",
      fetcher: fetcher as typeof fetch,
    });

    expect(response.items).toEqual([NODE]);
    expect(fetcher).toHaveBeenCalledOnce();
    const [url, init] = fetcher.mock.calls[0];
    expect(String(url)).toBe(
      "https://api.example.test/api/search?q=Fahrrad+Hilfe&limit=10&kinds=Treffpunkt%2CWerkstatt",
    );
    expect(init).toMatchObject({ credentials: "include" });
  });

  it("passes stable topic tags to the server before result limiting", async () => {
    const fetcher = vi.fn<typeof fetch>(async () => searchResponse());

    await searchNodes("Fahrrad", {
      tags: ["thema:natur", " thema:bildung ", "thema:natur"],
      apiBase: "https://api.example.test",
      fetcher: fetcher as typeof fetch,
    });

    const [url] = fetcher.mock.calls[0];
    expect(String(url)).toBe(
      "https://api.example.test/api/search?q=Fahrrad&limit=10&tags=thema%3Abildung%2Cthema%3Anatur",
    );
  });

  it("bounds overlong queries before they reach the server contract", async () => {
    const fetcher = vi.fn<typeof fetch>(async () => searchResponse());

    await searchNodes(`  ${"😀".repeat(MAX_SEARCH_QUERY_CHARS + 20)}  `, {
      apiBase: "https://api.example.test",
      fetcher: fetcher as typeof fetch,
    });

    const [url] = fetcher.mock.calls[0];
    const query = new URL(String(url)).searchParams.get("q");
    expect(Array.from(query ?? "")).toHaveLength(MAX_SEARCH_QUERY_CHARS);
    expect(query).toBe("😀".repeat(MAX_SEARCH_QUERY_CHARS));
  });

  it("preserves Retry-After on 429 and never retries automatically", async () => {
    const fetcher = vi.fn<typeof fetch>(
      async () =>
        new Response("search_rate_limited", {
          status: 429,
          headers: { "Retry-After": "7" },
        }),
    );
    await expect(searchNodes("Garten", { fetcher })).rejects.toMatchObject({
      status: 429,
      retryAfterSeconds: 7,
    });
    expect(fetcher).toHaveBeenCalledOnce();
  });

  it.each(["0", "-1", "invalid", "999999999999999999"])(
    "ignores invalid Retry-After value %s",
    async (retryAfter) => {
      const fetcher = vi.fn<typeof fetch>(
        async () =>
          new Response("search_rate_limited", {
            status: 429,
            headers: { "Retry-After": retryAfter },
          }),
      );
      await expect(searchNodes("Garten", { fetcher })).rejects.toMatchObject({
        status: 429,
        retryAfterSeconds: null,
      });
    },
  );

  it("distinguishes throttling, invalid input, temporary outage and other errors", () => {
    expect(searchErrorStatus(new SearchApiError(429))).toBe("rate_limited");
    expect(searchErrorStatus(new SearchApiError(400))).toBe("invalid");
    expect(searchErrorStatus(new SearchApiError(503))).toBe("unavailable");
    expect(searchErrorStatus(new SearchApiError(500))).toBe("error");
    expect(searchErrorStatus(new Error("offline"))).toBe("error");
    expect(searchErrorMessage("rate_limited")).toContain(
      "Zu viele Suchanfragen",
    );
    expect(searchErrorMessage("unavailable")).toContain("vorübergehend");
  });

  it("maps server nodes to canonical map entities", () => {
    expect(nodeToMapEntity(NODE)).toMatchObject({
      type: "node",
      id: "node-1",
      lat: 54.9,
      lon: 8.3,
      kind: "Werkstatt",
    });
  });
});

describe("buildSimilarNodeQuery", () => {
  it("uses node content as bounded machine-similarity context", () => {
    expect(buildSimilarNodeQuery(NODE)).toBe(
      "Radwerkstatt · Werkstatt · Gemeinsam Fahrräder reparieren · Offene Werkstatt · Fahrrad · Hilfe",
    );
  });
  it("uses readable labels for stable knotting-topic tags", () => {
    expect(
      buildSimilarNodeQuery({ title: "Küche", tags: ["thema:ernährung"] }),
    ).toBe("Küche · Ernährung");
  });

  it("never exceeds the T006 query contract", () => {
    expect(buildSimilarNodeQuery({ title: "x".repeat(600) })).toHaveLength(
      MAX_SEARCH_QUERY_CHARS,
    );
  });
});

describe("searchNodesStaged", () => {
  const nodes = (count: number): Node[] =>
    Array.from({ length: count }, (_, index) => ({
      ...NODE,
      id: `node-${index}`,
    }));
  const answer = (mode: string, items: Node[]) =>
    new Response(
      JSON.stringify({ items, mode, generation_id: "g", offset: 0 }),
    );
  const stageOf = (call: Parameters<typeof fetch>) =>
    new URL(String(call[0]), "https://example.test").searchParams.get("stage");

  it("reports lexical results first and resolves with the hybrid ones", async () => {
    const fetcher = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(answer("lexical", nodes(2)))
      .mockResolvedValueOnce(answer("hybrid", nodes(3)));
    const onLexical = vi.fn();

    const result = await searchNodesStaged("Rad", { fetcher }, onLexical);

    expect(fetcher.mock.calls.map(stageOf)).toEqual(["lexical", null]);
    expect(onLexical).toHaveBeenCalledOnce();
    expect(onLexical.mock.calls[0][0].items).toHaveLength(2);
    expect(result).toMatchObject({ mode: "hybrid", items: nodes(3) });
  });

  it("skips the semantic stage once lexical results fill the page", async () => {
    const fetcher = vi.fn<typeof fetch>(async () =>
      answer("lexical", nodes(10)),
    );
    const onLexical = vi.fn();
    const result = await searchNodesStaged("Rad", { fetcher }, onLexical);
    expect(result.items).toHaveLength(10);
    expect(fetcher).toHaveBeenCalledOnce();
    expect(onLexical).not.toHaveBeenCalled();
  });

  it("accepts the complete answer of a server without stages", async () => {
    const fetcher = vi.fn<typeof fetch>(async () => answer("hybrid", nodes(1)));
    const result = await searchNodesStaged("Rad", { fetcher }, vi.fn());
    expect(result.mode).toBe("hybrid");
    expect(fetcher).toHaveBeenCalledOnce();
  });

  it.each([429, 503])(
    "keeps lexical results when the semantic stage answers %d",
    async (status) => {
      const fetcher = vi
        .fn<typeof fetch>()
        .mockResolvedValueOnce(answer("lexical", nodes(1)))
        .mockResolvedValueOnce(new Response("", { status }));
      await expect(
        searchNodesStaged("Rad", { fetcher }, vi.fn()),
      ).resolves.toMatchObject({ mode: "lexical_fallback", items: nodes(1) });
    },
  );

  it("does not keep results when the session was lost between stages", async () => {
    const fetcher = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(answer("lexical", nodes(1)))
      .mockResolvedValueOnce(new Response("", { status: 401 }));
    await expect(
      searchNodesStaged("Rad", { fetcher }, vi.fn()),
    ).rejects.toMatchObject({ status: 401 });
  });

  it("does not start the semantic stage for an aborted search", async () => {
    const controller = new AbortController();
    const fetcher = vi.fn<typeof fetch>(async () => {
      controller.abort();
      return answer("lexical", nodes(1));
    });
    const onLexical = vi.fn();
    await searchNodesStaged(
      "Rad",
      { fetcher, signal: controller.signal },
      onLexical,
    );
    expect(fetcher).toHaveBeenCalledOnce();
    expect(onLexical).not.toHaveBeenCalled();
  });
});
