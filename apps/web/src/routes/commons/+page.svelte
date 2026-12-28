<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { afterNavigate, beforeNavigate, replaceState } from "$app/navigation";
  import { page } from "$app/stores";
  import { nodeKindLabel } from "$lib/ui/productLanguage";
  import { eventLabel, eventPhase } from "$lib/ui/eventTime";
  import { minuteClock } from "$lib/stores/minuteClock";
  import {
    createEmptyMapContentFilters,
    hasActiveMapContentFilters,
    nodeSearchFilters,
  } from "$lib/map/contentFilters";
  import { parseMapUrlState } from "$lib/map/urlState";
  import { searchNodesStaged } from "$lib/api/search";
  import {
    stageDiscoverySearch,
    enterDiscoveryHistory,
    rememberDiscoveryHistory,
    onDiscoveryAccountChange,
  } from "$lib/stores/searchStore";
  import type { Node } from "$lib/map/types";

  let query = $state("");
  let filters = $state.raw(createEmptyMapContentFilters());
  let scope = $derived(nodeSearchFilters(filters));
  let nodes: Node[] = $state([]);
  let cursor: string | null = $state(null);
  let loading = $state(true);
  let error = $state("");
  let activeQuery = $state("");
  let searching = $derived(Boolean(activeQuery));
  let controller: AbortController | undefined;
  let resultHeading: HTMLHeadingElement | undefined = $state();

  async function load(more = false, returnTo?: string) {
    controller?.abort();
    const request = new AbortController();
    controller = request;
    loading = true;
    error = "";
    // Non-append loads may switch between owner-only search and public listing.
    // Clear previous results before the request so private owner hits cannot
    // linger in the public catalog while a slow request or retry is in flight.
    if (!more) {
      nodes = [];
      cursor = null;
    }
    const term = query.trim();
    activeQuery = term;
    try {
      let items: Node[];
      let nextCursor: string | null = null;
      if (term && !scope.enabled) return;
      if (term) {
        const result = await searchNodesStaged(
          term,
          { kinds: scope.kinds, tags: scope.tags, signal: request.signal },
          (lexical) => {
            if (!request.signal.aborted) nodes = lexical.items;
          },
        );
        items = result.items;
      } else {
        filters = createEmptyMapContentFilters();
        const params = new URLSearchParams({
          pagination: "cursor",
          limit: "50",
        });
        if (more && cursor) params.set("cursor", cursor);
        const base = import.meta.env.PUBLIC_GEWEBE_API_BASE ?? "";
        const response = await fetch(`${base}/api/public/nodes?${params}`, {
          signal: request.signal,
        });
        if (!response.ok)
          throw new Error("Knoten konnten nicht geladen werden.");
        const result = await response.json();
        // Older APIs do not have this route, and therefore fail with 404
        // rather than returning private node data from GET /nodes.
        if (!result || !Array.isArray(result.items) || !result.page)
          throw new Error("Invalid public node list response.");
        const candidates: Node[] = result.items;
        // Even a misconfigured new backend must not be allowed to advance
        // through private/hidden/revoked pages via an untrusted next_cursor.
        if (candidates.some((node) => node?.search_visibility !== "public"))
          throw new Error("Public node list contains non-public records.");
        if (
          result.page.next_cursor != null &&
          typeof result.page.next_cursor !== "string"
        )
          throw new Error("Invalid public node cursor.");
        items = candidates;
        nextCursor = result.page.next_cursor ?? null;
      }
      if (request.signal.aborted) return;
      nodes = more ? [...nodes, ...items] : items;
      cursor = nextCursor;
      if (returnTo) {
        await tick();
        // Keep a user's new focus while the list loads. Only current results
        // are candidates, even when a previous link has since disappeared.
        if (
          !request.signal.aborted &&
          document.activeElement === document.body
        ) {
          const link = document.getElementById(`commons-node-${returnTo}`);
          (link ?? resultHeading)?.focus();
        }
      }
    } catch {
      if (!request.signal.aborted)
        error = "Knoten konnten nicht geladen werden. Bitte erneut versuchen.";
    } finally {
      if (controller === request) loading = false;
    }
  }

  async function resetPublicCatalog() {
    query = "";
    void load();
    await tick();
    resultHeading?.focus();
  }

  let discoveryHistoryId: string | undefined;
  beforeNavigate(({ to, type }) => {
    // The map consumes its focus URL on close. Keep the return target with
    // this account-bound in-memory entry, never in the browser history state.
    const focus =
      to?.route.id === "/map"
        ? parseMapUrlState(to.url.searchParams).focus
        : null;
    // Only the explicit “Auf Karte weitersuchen” link submits the current
    // draft. Back/Forward and result links must never send an unfinished edit.
    const continueSearch =
      type === "link" &&
      to?.route.id === "/map" &&
      !focus &&
      to.url.searchParams.get("lens") === "search";
    rememberDiscoveryHistory(
      discoveryHistoryId,
      "commons",
      continueSearch ? query.trim() : activeQuery,
      focus?.type === "node" ? focus.id : undefined,
      undefined,
      filters,
    );
  });
  afterNavigate(({ type, from }) => {
    const previousId = $page.state.discoveryHistoryId;
    const entry = enterDiscoveryHistory("commons", previousId, type);
    discoveryHistoryId = entry.id;
    if (previousId !== entry.id) {
      replaceState("", { ...$page.state, discoveryHistoryId: entry.id });
    }
    query = entry.query ?? "";
    filters = entry.filters ?? createEmptyMapContentFilters();
    // Only the original in-memory entry can restore focus after browser Back.
    const returnNode =
      type === "popstate" &&
      from?.route.id === "/map" &&
      entry.id === previousId
        ? entry.returnNode
        : undefined;
    void load(false, returnNode);
  });
  onMount(() =>
    onDiscoveryAccountChange(() => {
      // The old entry was invalidated. Reset the visible search and renew only
      // the current entry, never a historical entry from the previous account.
      query = "";
      filters = createEmptyMapContentFilters();
      if ($page.route.id !== "/commons") return;
      if (
        discoveryHistoryId &&
        $page.state.discoveryHistoryId === discoveryHistoryId
      ) {
        const entry = enterDiscoveryHistory("commons", undefined, "enter");
        discoveryHistoryId = entry.id;
        replaceState("", { ...$page.state, discoveryHistoryId: entry.id });
      }
      // load aborts the old owner search and immediately clears its results.
      void load();
    }),
  );
  onDestroy(() => controller?.abort());
</script>

<svelte:head><title>Einträge · commonThing</title></svelte:head>
<main>
  <h1>Einträge</h1>
  <nav aria-label="Knotenansichten">
    {#if query.trim()}
      <a
        href="/map?lens=search"
        onclick={(event) => stageDiscoverySearch(event, "map", query, filters)}
        >Auf Karte weitersuchen</a
      >{/if}
    <a href="/map?compose=node">Beitragen</a>
  </nav>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void load();
    }}
  >
    <label for="commons-query">Eintrag suchen</label>
    <input
      id="commons-query"
      type="search"
      maxlength="512"
      bind:value={query}
    />
    <button type="submit" disabled={loading}>Suchen</button>
    {#if searching || query.trim()}
      <button type="button" onclick={resetPublicCatalog}
        >Alle öffentlichen Einträge</button
      >
    {/if}
    {#if hasActiveMapContentFilters(filters)}
      <span
        >{[...scope.kinds.map(nodeKindLabel), ...filters.topics].join(" · ")}
        {#if filters.contentTypes.size > scope.kinds.length}
          Garnrollen und Zentren sind nur auf der Karte sichtbar.
        {/if}</span
      >
      <button
        type="button"
        onclick={() => {
          filters = createEmptyMapContentFilters();
          void load();
        }}>Ohne Filter suchen</button
      >
    {/if}
  </form>
  <h2 tabindex="-1" bind:this={resultHeading}>
    {searching ? `Suchergebnisse für „${activeQuery}“` : "Öffentliche Einträge"}
  </h2>
  {#if loading}<p role="status">
      {searching && nodes.length > 0
        ? "Weitere passende Knoten werden gesucht…"
        : "Knoten werden geladen…"}
    </p>{/if}
  {#if error}
    <p role="alert">{error}</p>
    <button onclick={() => void load()}>Erneut versuchen</button>
  {:else}
    <ul aria-label="Knoten">
      {#each nodes as node (node.id)}
        <li>
          <a
            id={`commons-node-${node.id}`}
            href={`/map?focus=node:${encodeURIComponent(node.id)}`}
            onclick={(event) =>
              stageDiscoverySearch(event, "map", activeQuery, filters)}
            aria-labelledby={`node-title-${node.id}`}
            aria-describedby={node.kind === "event"
              ? `node-when-${node.id} node-description-${node.id}`
              : `node-description-${node.id}`}
          >
            <strong id={`node-title-${node.id}`}>{node.title}</strong>
            {#if node.kind === "event"}<span
                id={`node-when-${node.id}`}
                class="when"
                class:past={eventPhase(node.event_time, $minuteClock) ===
                  "past"}>{eventLabel(node.event_time, $minuteClock)}</span
              >{/if}
            <span id={`node-description-${node.id}`}
              >{node.summary?.trim() ||
                nodeKindLabel(node.kind)}{#if !node.location}<span
                  class="no-place">Ohne Kartenort</span
                >{/if}</span
            >
          </a>
        </li>
      {/each}
    </ul>
    {#if !loading && !error && nodes.length === 0}
      <p role="status">
        Keine Knoten gefunden.{searching
          ? " Suchst du eine Garnrolle oder ein Zentrum? Auf der Karte bleibt dein Suchbegriff erhalten."
          : ""}
      </p>
    {/if}
    {#if cursor && !searching && !query.trim()}<button
        disabled={loading}
        onclick={() => void load(true)}>Weitere Knoten</button
      >{/if}
  {/if}
</main>

<style>
  main {
    max-width: 48rem;
    margin: 0.5rem auto;
    padding: 1rem;
  }
  h1,
  h2 {
    margin: 0.5rem 0;
  }
  h2 {
    font-size: 1.15rem;
    overflow-wrap: anywhere;
  }
  p {
    line-height: 1.5;
    color: var(--muted);
  }
  ul {
    list-style: none;
    padding: 0;
    margin: 0;
  }
  li {
    border-bottom: 1px solid var(--panel-border);
  }
  li a {
    padding-inline: 0.4rem;
    border-radius: 0.5rem;
  }
  li a:hover {
    background: var(--accent-soft);
  }
  a,
  a:visited {
    color: var(--accent);
  }
  form label {
    flex-basis: 100%;
    font-weight: 600;
  }
  input,
  button,
  nav a {
    padding: 0.55rem 0.85rem;
    color: var(--text);
    background: var(--panel-solid);
    font: inherit;
    border: 1px solid var(--panel-border-strong);
    border-radius: 12px;
  }
  nav a,
  button {
    min-height: 44px;
    padding-inline: 1.1rem;
    border-radius: 999px;
    background: transparent;
    font-weight: 600;
    text-decoration: none;
    cursor: pointer;
  }
  button:disabled {
    cursor: wait;
  }
  button[type="submit"] {
    border-color: transparent;
    background: var(--accent);
    color: var(--bg);
  }
  nav,
  form {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin: 1rem 0;
    align-items: center;
  }
  input {
    flex: 1;
    min-width: 7rem;
  }
  nav a,
  li a,
  input,
  form button {
    box-sizing: border-box;
    min-height: 44px;
  }
  nav a,
  li a {
    min-width: 44px;
    display: inline-flex;
    align-items: center;
    max-width: 100%;
    overflow-wrap: anywhere;
  }
  li {
    padding: 0.125rem 0;
  }
  li a {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    justify-content: center;
    gap: 0.25rem;
    padding-block: 0.9rem;
    text-decoration: none;
  }
  li a strong {
    color: var(--text);
    font-size: 1.1rem;
  }
  li a span {
    color: var(--text);
    line-height: 1.5;
  }
  li a .no-place {
    color: var(--muted);
  }
  li a .no-place::before {
    content: " · ";
  }
  li a .when {
    font-weight: 600;
  }
  li a .when.past {
    font-weight: 400;
    color: var(--muted);
  }
  li a:focus-visible {
    outline: 2px solid currentColor;
    outline-offset: 2px;
  }
</style>
