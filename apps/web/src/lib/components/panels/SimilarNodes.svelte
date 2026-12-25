<script lang="ts">
  import { createEventDispatcher, onDestroy } from "svelte";
  import InfoHeading from "$lib/components/InfoHeading.svelte";
  import { nodeKindLabel } from "$lib/ui/productLanguage";
  import {
    buildSimilarNodeQuery,
    nodeToMapEntity,
    searchNodes,
    searchErrorStatus,
    searchErrorMessage,
  } from "$lib/api/search";
  import type { Node, MapEntityViewModel } from "$lib/map/types";

  interface Props {
    sourceId: string;
    title?: string | null | undefined;
    kind?: string | null | undefined;
    summary?: string | null | undefined;
    info?: string | null | undefined;
    tags?: string[] | null | undefined;
  }

  let {
    sourceId,
    title = null,
    kind = null,
    summary = null,
    info = null,
    tags = null,
  }: Props = $props();

  const dispatch = createEventDispatcher<{
    select: {
      type: "node";
      id: string;
      data?: MapEntityViewModel;
      title?: string;
    };
  }>();

  let similarNodes: Node[] = $state([]);
  let requested = $state(false);
  let loading = $state(false);
  let error = $state("");
  let mode: string | null = $state(null);
  let previousKey = $state("");
  let abortController: AbortController | null = $state(null);
  let requestSequence = $state(0);

  let query = $derived(
    buildSimilarNodeQuery({ title, kind, summary, info, tags }),
  );

  async function load(query: string) {
    if (!sourceId || !query) return;
    abortController?.abort();
    const controller = new AbortController();
    abortController = controller;
    const sequence = ++requestSequence;
    requested = true;
    loading = true;
    error = "";
    mode = null;
    similarNodes = [];
    try {
      const response = await searchNodes(query, {
        limit: 6,
        signal: controller.signal,
      });
      if (controller.signal.aborted || sequence !== requestSequence) return;
      mode = response.mode;
      similarNodes = response.items
        .filter((item) => item.id !== sourceId)
        .slice(0, 4);
    } catch (cause) {
      if (controller.signal.aborted || sequence !== requestSequence) return;
      const status = searchErrorStatus(cause);
      error =
        status === "error"
          ? "Maschinell berechnete ähnliche Knoten sind gerade nicht verfügbar."
          : searchErrorMessage(status);
    } finally {
      if (sequence === requestSequence) loading = false;
      if (abortController === controller) abortController = null;
    }
  }

  $effect.pre(() => {
    const key = sourceId && query ? `${sourceId}\u0000${query}` : "";
    if (key !== previousKey) {
      previousKey = key;
      requestSequence += 1;
      abortController?.abort();
      abortController = null;
      similarNodes = [];
      requested = false;
      loading = false;
      error = "";
      mode = null;
    }
  });

  onDestroy(() => {
    requestSequence += 1;
    abortController?.abort();
  });
</script>

<section
  class="fp-section similar-nodes"
  aria-labelledby="similar-nodes-heading"
  aria-busy={requested && loading}
>
  <div class="similar-heading-row">
    <InfoHeading id="similar-nodes-heading" label="Ähnliche Knoten" level={4}>
      <p class="similar-explainer">
        Maschinell aus Inhalt und Schlagwörtern dieses Knotens berechnet. Das
        sind Vorschläge – keine Fäden, keine kuratierten Beziehungen und keine
        Aussage über gemeinsame Autorenschaft.
      </p>
      <p class="similar-explainer">
        Die Suche wird erst nach deinem ausdrücklichen Klick an den Server
        gesendet.
      </p>
    </InfoHeading>
    {#if !requested}
      <button
        class="fp-button similar-trigger"
        type="button"
        aria-label="Ähnliche Knoten suchen"
        disabled={!sourceId || !query}
        onclick={() => void load(query)}>Ähnliche suchen</button
      >
    {/if}
  </div>
  {#if !requested}
    <!-- Heading, explanation and button say it all. -->
  {:else if loading}
    <p class="fp-note" role="status" aria-live="polite">
      Ähnliche Knoten werden berechnet…
    </p>
  {:else if error}
    <p class="fp-error" role="status" aria-live="polite">{error}</p>
    <button
      class="fp-button start"
      type="button"
      onclick={() => void load(query)}>Erneut versuchen</button
    >
  {:else}
    {#if mode === "lexical_fallback"}
      <p class="fp-note" role="status" aria-live="polite">
        Die semantische Ergänzung ist gerade nicht verfügbar; die Vorschläge
        beruhen nur auf gleichen Wörtern.
      </p>
    {/if}
    {#if similarNodes.length > 0}
      <p class="fp-note" role="status" aria-live="polite">
        {similarNodes.length}
        {similarNodes.length === 1 ? "Vorschlag" : "Vorschläge"}
      </p>
      <ul class="fp-rows" aria-label="Vorgeschlagene ähnliche Knoten">
        {#each similarNodes as similar}
          <li>
            <button
              type="button"
              class="fp-row"
              onclick={() =>
                dispatch("select", {
                  type: "node",
                  id: similar.id,
                  title: similar.title,
                  data: nodeToMapEntity(similar) ?? undefined,
                })}
            >
              <span
                >{similar.title}
                <small>{nodeKindLabel(similar.kind)}</small></span
              >
            </button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="fp-note" role="status" aria-live="polite">
        Keine ähnlichen Knoten gefunden.
      </p>
    {/if}
  {/if}
</section>

<style>
  .similar-heading-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }
  .similar-nodes :global(.info-heading-title) {
    font-size: 1rem;
    font-weight: 700;
  }
  .similar-explainer {
    margin: 0 0 0.65rem;
    color: var(--muted);
    font-size: 0.9rem;
    line-height: 1.45;
  }
  .similar-trigger {
    flex: none;
    max-width: 48%;
    padding-inline: 0.9rem;
    font-size: 0.95rem;
  }
</style>
