<script lang="ts">
  import { onDestroy } from "svelte";
  import { searchNodes } from "$lib/api/search";
  import type { NodeReference } from "$lib/api/conversations";

  interface Props {
    value: NodeReference | null;
  }

  let { value = $bindable() }: Props = $props();

  let query = $state("");
  let results: NodeReference[] = $state([]);
  let status = $state("");
  let input: HTMLInputElement | undefined = $state();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let controller: AbortController | undefined;

  function search() {
    clearTimeout(timer);
    controller?.abort();
    status = "";
    if (!query.trim()) {
      results = [];
      return;
    }
    timer = setTimeout(async () => {
      const request = new AbortController();
      controller = request;
      try {
        const found = await searchNodes(query, {
          stage: "lexical",
          limit: 5,
          signal: request.signal,
        });
        if (request.signal.aborted) return;
        results = found.items.map(({ id, title }) => ({ id, title }));
        status = results.length ? "" : "Kein passender Eintrag gefunden.";
      } catch {
        if (request.signal.aborted) return;
        results = [];
        status = "Die Suche ist gerade nicht verfügbar.";
      }
    }, 250);
  }

  function choose(node: NodeReference) {
    value = node;
    query = "";
    search();
  }

  onDestroy(() => {
    clearTimeout(timer);
    controller?.abort();
  });
</script>

{#if value}
  <p class="chosen">
    <span>Verbunden mit <strong>{value.title}</strong></span>
    <button
      type="button"
      class="wg-button wg-button--secondary"
      onclick={() => {
        value = null;
        setTimeout(() => input?.focus());
      }}>Lösen</button
    >
  </p>
{:else}
  <div class="wg-field">
    <label class="wg-label" for="conversation-node-search"
      >Mit einem Eintrag auf der Karte verbinden (freiwillig)</label
    >
    <input
      bind:this={input}
      class="wg-control"
      id="conversation-node-search"
      type="search"
      autocomplete="off"
      placeholder="Eintrag suchen"
      bind:value={query}
      oninput={search}
      onkeydown={(event) => {
        // Searching must not send the surrounding form.
        if (event.key === "Enter") event.preventDefault();
      }}
    />
    {#if results.length}
      <ul aria-label="Gefundene Einträge">
        {#each results as node (node.id)}
          <li>
            <button type="button" onclick={() => choose(node)}
              >{node.title}</button
            >
          </li>
        {/each}
      </ul>
    {/if}
    <p class="status" role="status">{status}</p>
  </div>
{/if}

<style>
  .chosen {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    margin: 0;
    overflow-wrap: anywhere;
  }
  ul {
    display: grid;
    margin: 0;
    padding: 0;
    border: 1px solid var(--panel-border);
    border-radius: 12px;
    list-style: none;
    overflow: hidden;
  }
  li + li {
    border-top: 1px solid var(--panel-border);
  }
  li button {
    width: 100%;
    min-height: 44px;
    padding: 0.6rem 0.85rem;
    border: 0;
    background: var(--panel-solid);
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  li button:is(:hover, :focus-visible) {
    background: var(--accent-soft);
  }
  li button:focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: -3px;
  }
  .status {
    margin: 0;
    color: var(--muted);
    font-size: 0.9rem;
  }
  .status:empty {
    display: none;
  }
</style>
