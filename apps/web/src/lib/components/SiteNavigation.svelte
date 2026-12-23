<script lang="ts">
  import SiteMenu from "./SiteMenu.svelte";
  import { backToPrevious, navigateSiteLink } from "$lib/stores/siteNavigation";
</script>

<header class="site-navigation" aria-label="Seitennavigation">
  <button type="button" onclick={() => void backToPrevious()} aria-label="Zurück"
    >← Zurück</button
  >
  <a href="/map" onclick={(event) => navigateSiteLink(event, "/map")}
    >Zur Karte</a
  >
  <div class="navigation-menu"><SiteMenu /></div>
</header>

<style>
  /* Keep anchor targets visible below the sticky navigation in document flow. */
  :global(html:has(.site-navigation)) {
    scroll-padding-top: calc(44px + 0.7rem + 9px);
  }
  .site-navigation {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    position: sticky;
    top: 0;
    z-index: 50;
    padding: 0.35rem 0.75rem;
    background: var(--bg);
    color: var(--text);
    border-bottom: 1px solid var(--panel-border);
    box-sizing: border-box;
  }
  .site-navigation > a,
  .site-navigation > button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-height: 44px;
    padding: 0 0.6rem;
    color: var(--text);
    border: 1px solid var(--panel-border);
    border-radius: 999px;
    font: inherit;
    background: var(--panel);
    text-decoration: none;
    cursor: pointer;
  }
  .navigation-menu {
    position: relative;
    margin-left: auto;
  }
  :is(a, button):focus-visible {
    outline: 3px solid var(--accent, currentColor);
    outline-offset: 2px;
  }
  @media (max-width: 360px) {
    .site-navigation {
      gap: 0.25rem;
      padding-inline: 0.4rem;
    }
    .site-navigation > a,
    .site-navigation > button {
      padding-inline: 0.4rem;
    }
  }
</style>
