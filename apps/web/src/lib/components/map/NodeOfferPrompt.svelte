<script lang="ts">
  import { onMount, tick } from "svelte";
  import { page } from "$app/stores";
  import { authStore } from "$lib/auth/store";
  import { takeNodeOffer } from "$lib/map/nodeContribution";
  import { contextPanelOpen, enterKomposition } from "$lib/stores/uiView";
  import { isSearchOpen } from "$lib/stores/searchStore";
  import { mapChrome } from "$lib/stores/mapChrome";
  import { isFilterOpen } from "$lib/stores/filterStore";

  let open = $state(false);
  let prompt: HTMLElement | undefined = $state();
  const busy = $derived(
    $contextPanelOpen ||
      $isSearchOpen ||
      $isFilterOpen ||
      $mapChrome.attentionOverflowOpen ||
      $mapChrome.attentionCardOpen,
  );

  onMount(() => {
    // A login redirect has already staged the contribution; do not consume it
    // on the outbound unauthenticated route.
    if (
      !$authStore.authenticated &&
      $page.url.searchParams.get("compose") === "node"
    )
      return;
    const pending = takeNodeOffer();
    if (!pending) return;
    let handled = false;
    return authStore.subscribe((auth) => {
      if (handled || auth.state === "checking") return;
      handled = true;
      if (auth.state === "authenticated" && !busy) open = true;
    });
  });
  $effect(() => {
    if (open && (busy || !$authStore.authenticated)) open = false;
  });
  function close(restore = false) {
    open = false;
    if (restore)
      void tick().then(() =>
        document
          .querySelector<HTMLElement>('[data-testid="tool-fan-weave"]')
          ?.focus(),
      );
  }
  function outside(event: PointerEvent) {
    if (open && !prompt?.contains(event.target as Node)) close();
  }
  function keydown(event: KeyboardEvent) {
    if (open && !busy && !event.defaultPrevented && event.key === "Escape") {
      event.preventDefault();
      close(!!prompt?.contains(document.activeElement));
    }
  }
</script>

<svelte:window onpointerdown={outside} onkeydown={keydown} />
{#if open && !busy}
  <section
    class="offer-prompt"
    bind:this={prompt}
    aria-label="Eintrag erstellen"
    data-testid="node-offer-prompt"
  >
    <div class="offer-heading">
      <h2>Jetzt einen Knoten erstellen?</h2>
      <button
        type="button"
        aria-label="Angebot schließen"
        onclick={() => close(true)}>×</button
      >
    </div>
    <button
      type="button"
      onclick={() => {
        close();
        enterKomposition({ mode: "new-knoten", source: "tool-fan" });
      }}>Knoten erstellen</button
    >
  </section>
{/if}

<style>
  .offer-prompt {
    position: fixed;
    top: calc(var(--toolbar-offset) + 8px + env(safe-area-inset-top));
    left: 0.75rem;
    z-index: var(--z-map-fan);
    width: min(19rem, calc(100% - 1.5rem));
    padding: 0.65rem;
    box-sizing: border-box;
    background: var(--panel-solid);
    color: var(--text);
    border: 1px solid var(--panel-border);
    border-radius: 14px;
    box-shadow: 0 4px 16px #0003;
  }
  .offer-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
  }
  .offer-heading h2 {
    font: inherit;
    font-weight: 700;
    margin: 0;
  }
  button {
    min-height: 44px;
    min-width: 44px;
    padding: 0.4rem 0.75rem;
    font: inherit;
    color: var(--text);
    background: var(--panel-solid);
    border: 1px solid var(--panel-border);
    border-radius: 8px;
    cursor: pointer;
  }
</style>
