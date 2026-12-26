<script lang="ts">
  interface Props {
    panelOpen?: boolean;
    searchOpen?: boolean;
    filterOpen?: boolean;
    loading?: boolean;
    mapElement?: HTMLDivElement | null;
    children?: import("svelte").Snippet;
  }

  let {
    panelOpen = false,
    searchOpen = false,
    filterOpen = false,
    loading = true,
    mapElement = $bindable(null),
    children,
  }: Props = $props();
</script>

<main
  class="shell"
  class:panel-open={panelOpen}
  class:search-open={searchOpen}
  class:filter-open={filterOpen}
>
  {@render children?.()}
  <div
    id="map"
    class:panel-open={panelOpen}
    class:search-open={searchOpen}
    class:filter-open={filterOpen}
    class:map-loading={loading}
    bind:this={mapElement}
  ></div>
</main>

<style>
  .shell {
    position: relative;
    height: 100dvh;
    height: calc(
      100dvh - env(safe-area-inset-top) - env(safe-area-inset-bottom)
    );
    width: 100vw;
    overflow: hidden;
    background: var(--bg);
    color: var(--text);
    padding-top: env(safe-area-inset-top);
    padding-bottom: env(safe-area-inset-bottom);
  }
  #map {
    position: absolute;
    inset: 0;
  }
  #map.map-loading {
    opacity: 0;
    pointer-events: none;
  }
  /* The canvas colour grade is applied to the colours before MapLibre draws
     them (src/lib/map/canvasColorGrade.ts); a CSS filter here would cost a
     full-screen compositor pass per map frame. */

  #map :global(.maplibregl-ctrl-bottom-right) {
    right: calc(
      env(safe-area-inset-right) + var(--map-control-edge)
    ) !important;
    bottom: calc(
      env(safe-area-inset-bottom) + var(--map-control-edge)
    ) !important;
  }

  #map :global(.maplibregl-ctrl-bottom-left) {
    left: calc(env(safe-area-inset-left) + var(--map-control-edge)) !important;
    bottom: calc(
      env(safe-area-inset-bottom) + var(--map-control-edge)
    ) !important;
  }

  #map :global(.maplibregl-ctrl-group) {
    background: var(--panel-solid);
    border-radius: 14px;
    box-shadow: 0 2px 12px #0002;
    border: 1px solid var(--panel-border-strong);
  }
  :global([data-color-scheme="dark"])
    #map
    :global(
      :is(
        .maplibregl-ctrl-group .maplibregl-ctrl-icon,
        .maplibregl-ctrl-attrib-button
      )
    ) {
    filter: invert(1);
  }
  #map :global(.maplibregl-ctrl-group button + button) {
    border-top-color: var(--panel-border-strong);
  }
  /* The source note follows the colour scheme instead of staying a white box. */
  #map :global(.maplibregl-ctrl-attrib) {
    background: var(--panel);
    color: var(--text);
  }
  #map :global(.maplibregl-ctrl-attrib a) {
    color: inherit;
  }
  #map :global(.maplibregl-ctrl-attrib-button) {
    background-color: transparent;
  }
  #map :global(.maplibregl-ctrl-group button) {
    width: 44px;
    height: 44px;
  }

  /* Narrow maps reserve the bottom for the action dock and attribution.
   * Keep native zoom controls accessible below the toolbar. */
  @media (max-width: 520px) {
    #map:not(.panel-open) :global(.maplibregl-ctrl-bottom-right) {
      top: calc(env(safe-area-inset-top) + var(--toolbar-offset) + 8px);
      bottom: auto !important;
    }
  }

  /* Keep the native 44px controls and their MapLibre margin outside the
     lenses. On touch layouts the lens can scroll, but must not cover the
     zoom buttons; the same rail works for top and bottom control placement. */
  @media (max-width: 768px) {
    .shell:not(.panel-open) {
      --lens-control-rail: calc(
        env(safe-area-inset-right) + var(--map-control-edge) + 44px + 10px + 8px
      );
    }

    .shell:not(.panel-open) :global(.search-overlay),
    .shell:not(.panel-open) :global(.filter-overlay) {
      left: auto;
      right: var(--lens-control-rail);
      max-width: calc(
        100vw - var(--lens-control-rail) - 10px - env(safe-area-inset-left)
      );
      transform: none;
    }

    .shell:not(.panel-open) :global(.filter-overlay) {
      width: min(380px, calc(100vw - 20px));
    }
  }

  @media (min-width: 769px) {
    #map.panel-open :global(.maplibregl-ctrl-bottom-right) {
      right: calc(
        var(--context-panel-width) + env(safe-area-inset-right) +
          var(--map-control-edge)
      ) !important;
    }
  }

  @media (max-width: 768px) {
    #map.panel-open :global(.maplibregl-ctrl-bottom-right),
    #map.panel-open :global(.maplibregl-ctrl-bottom-left) {
      top: calc(env(safe-area-inset-top) + var(--toolbar-offset) + 8px);
      bottom: auto !important;
    }

    #map.panel-open :global(.maplibregl-ctrl-bottom-right) {
      right: calc(env(safe-area-inset-right) + 10px) !important;
    }

    #map.panel-open :global(.maplibregl-ctrl-bottom-left) {
      left: calc(env(safe-area-inset-left) + 10px) !important;
    }
  }
</style>
