<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    conversationHref,
    listConversations,
    newConversationHref,
    type ConversationListItem,
  } from "$lib/api/conversations";
  import { navigateSiteLink } from "$lib/stores/siteNavigation";
  import { formatRecent } from "$lib/utils/conversationTime";

  let items: ConversationListItem[] = $state([]);
  let cursor: string | null = $state(null);
  let query = $state("");
  let activeQuery = $state("");
  let loading = $state(true);
  let error = $state("");
  let controller: AbortController | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;

  async function load(more = false) {
    clearTimeout(timer);
    controller?.abort();
    const request = new AbortController();
    controller = request;
    loading = true;
    error = "";
    // Further pages belong to the results on screen, not to a new search.
    if (activeQuery !== query.trim()) more = false;
    activeQuery = query.trim();
    try {
      const page = await listConversations({
        query: activeQuery,
        cursor: more ? cursor : null,
        signal: request.signal,
      });
      if (request.signal.aborted) return;
      // A conversation that moved up while paging must not appear twice.
      const known = new Set(more ? items.map((item) => item.id) : []);
      const added = page.items.filter((item) => !known.has(item.id));
      items = more ? [...items, ...added] : added;
      cursor = page.page.next_cursor;
    } catch (cause) {
      if (request.signal.aborted) return;
      console.error(cause);
      error = "Die Gespräche können gerade nicht geladen werden.";
    } finally {
      if (controller === request) loading = false;
    }
  }

  function searchSoon() {
    clearTimeout(timer);
    timer = setTimeout(() => void load(), 300);
  }

  function follow(event: MouseEvent, href: string) {
    void navigateSiteLink(event, href);
  }

  onMount(() => void load());
  onDestroy(() => {
    clearTimeout(timer);
    controller?.abort();
  });
</script>

<main class="wg-page" data-testid="conversations-page">
  <div class="wg-page__shell">
    <header class="wg-page__header">
      <h1 class="wg-title">Gespräche</h1>
      <p class="wg-lede">
        Neue Gespräche sind öffentlich. Bei privaten Einträgen gilt die Freigabe
        des Eintrags.
      </p>
      <a
        class="wg-button wg-button--primary begin"
        href={newConversationHref()}
        onclick={(event) => follow(event, newConversationHref())}
        >Gespräch beginnen</a
      >
    </header>

    <form
      class="search"
      role="search"
      onsubmit={(event) => {
        event.preventDefault();
        void load();
      }}
    >
      <label class="wg-label" for="conversation-search">Gespräch suchen</label>
      <input
        class="wg-control"
        id="conversation-search"
        type="search"
        maxlength="160"
        bind:value={query}
        oninput={searchSoon}
      />
    </form>

    {#if error}
      <div class="wg-state wg-state--error" role="alert">
        <p>{error}</p>
        <button
          type="button"
          class="wg-button wg-button--secondary"
          onclick={() => void load()}>Erneut versuchen</button
        >
      </div>
    {/if}

    {#if items.length}
      <ul class="conversations" aria-label="Gespräche" aria-busy={loading}>
        {#each items as item (item.id)}
          <li>
            <a
              href={conversationHref(item.id)}
              onclick={(event) => follow(event, conversationHref(item.id))}
            >
              <span class="line">
                <strong>{item.title ?? "Gespräch"}</strong>
                <time datetime={item.last_activity_at}
                  >{formatRecent(item.last_activity_at)}</time
                >
              </span>
              {#if item.last_message}
                <span class="excerpt"
                  >{item.last_message.author_title}: {item.last_message
                    .excerpt}</span
                >
              {:else}
                <span class="excerpt">Noch kein Beitrag</span>
              {/if}
              <span class="context">
                {#if item.conversation_type === "node"}
                  {item.node_access === "private_reader"
                    ? "Privater Eintrag · Nur lesen"
                    : item.node_access === "private_author"
                      ? "Privater Eintrag"
                      : "Eintrag"}
                {:else if item.conversation_type === "webgemeindezentrum"}
                  Webgemeindezentrum
                {:else if item.conversation_type === "governance_proposal"}
                  {item.lifecycle_state === "closed"
                    ? "Entschiedener Antrag"
                    : "Offener Antrag"}
                {:else if item.related_node_title}
                  Verbunden mit {item.related_node_title}
                {/if}
                {#if item.message_count}
                  <span
                    >{item.message_count}
                    {item.message_count === 1 ? "Beitrag" : "Beiträge"}</span
                  >
                {/if}
              </span>
            </a>
          </li>
        {/each}
      </ul>
      {#if cursor}
        <button
          type="button"
          class="wg-button wg-button--secondary more"
          disabled={loading}
          onclick={() => void load(true)}>Weitere Gespräche</button
        >
      {/if}
    {:else if loading}
      <p class="wg-state wg-state--muted" role="status">
        Gespräche werden geladen…
      </p>
    {:else if !error}
      <p class="wg-state" role="status">
        {activeQuery
          ? `Kein Gespräch mit „${activeQuery}“ im Titel.`
          : "Noch gibt es keine Gespräche. Du kannst das erste beginnen."}
      </p>
    {/if}
  </div>
</main>

<style>
  .begin {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    text-decoration: none;
  }
  .search {
    display: grid;
    gap: 0.45rem;
    margin-bottom: 1rem;
  }
  .conversations {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .conversations li {
    border-bottom: 1px solid var(--wg-border);
  }
  .conversations a {
    display: grid;
    gap: 0.3rem;
    padding: 1.1rem 0.5rem;
    border-radius: 8px;
    color: var(--text);
    text-decoration: none;
  }
  .conversations a:hover {
    background: var(--accent-soft);
  }
  .conversations a:focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }
  .line {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 1rem;
  }
  strong {
    font-size: 1.15rem;
    line-height: 1.35;
    overflow-wrap: anywhere;
  }
  time,
  .context {
    color: var(--muted);
    font-size: 0.88rem;
  }
  time {
    flex: none;
  }
  .excerpt {
    display: -webkit-box;
    overflow: hidden;
    overflow-wrap: anywhere;
    line-height: 1.5;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  .context {
    display: flex;
    flex-wrap: wrap;
    gap: 0.2rem 1rem;
  }
  .context:empty {
    display: none;
  }
  .more {
    margin-top: 1.25rem;
  }
</style>
