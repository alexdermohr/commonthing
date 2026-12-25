<script lang="ts">
  import { updateStore } from "$lib/stores/updateStore";

  let later = $state(false);
</script>

{#if $updateStore && !later}
  <div class="update-banner" role="status">
    Eine neue Version ist verfügbar.
    <button onclick={() => window.location.reload()} type="button"
      >Neu laden</button
    >
    <button
      class="later"
      onclick={() => (later = true)}
      type="button"
      aria-label="Später">×</button
    >
  </div>
{/if}

<style>
  /* Map and open conversation: below their bar, clear of dock and composer. */
  .update-banner {
    position: fixed;
    top: calc(64px + env(safe-area-inset-top));
    left: 50%;
    z-index: 9999;
    display: flex;
    align-items: center;
    gap: 0.25rem;
    box-sizing: border-box;
    width: max-content;
    max-width: calc(100% - 1.5rem);
    padding: 0.25rem 0.25rem 0.25rem 1rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 999px;
    background: var(--panel-solid);
    color: var(--text);
    font-size: 0.85rem;
    box-shadow: var(--shadow);
    transform: translateX(-50%);
  }
  /* Pages: at the lower edge, so no heading or control is covered. */
  :global(body:has(.site-navigation):not(:has(.reading))) .update-banner {
    top: auto;
    bottom: calc(1rem + env(safe-area-inset-bottom));
  }
  button {
    flex: none;
    min-width: 44px;
    min-height: 44px;
    padding: 0 0.6rem;
    border: 0;
    border-radius: 999px;
    background: transparent;
    color: var(--accent);
    font: inherit;
    font-weight: 700;
    cursor: pointer;
  }
  .later {
    color: var(--muted);
    font-size: 1.2rem;
  }
  button:focus-visible {
    outline: 3px solid var(--accent);
  }
</style>
