<script lang="ts">
  import "$lib/styles/focus-panel.css";
  import { createEventDispatcher, tick } from "svelte";
  import {
    FADEN_TYPE_LABELS,
    type MapEdge,
    type MapEntityViewModel,
  } from "$lib/map/types";
  import {
    selection,
    systemState,
    contextPanelOpen,
    kompositionDraft,
    leaveToNavigation,
    enterFokus,
  } from "$lib/stores/uiView";
  import { isSearchOpen } from "$lib/stores/searchStore";
  import { isFilterOpen } from "$lib/stores/filterStore";
  import type {
    KompositionDraft,
    Selection,
    SystemState,
  } from "$lib/stores/uiView";
  import type {
    MapDomainChanged,
    RelatedMapSelection,
  } from "$lib/components/map/mapRouteEvents";

  import NodePanel from "./panels/NodePanel.svelte";
  import EdgePanel from "./panels/EdgePanel.svelte";
  import KompositionPanel from "./panels/KompositionPanel.svelte";

  type KompositionPanelHandle = { requestClose: () => void };
  type SheetStage = "compact" | "full";

  const dispatch = createEventDispatcher<{
    selectRelated: RelatedMapSelection;
    domainChanged: MapDomainChanged;
  }>();
  const DRAG_THRESHOLD_PX = 6;
  let {
    panelEdges = [],
    panelMarkers = [],
  }: {
    panelEdges?: MapEdge[];
    panelMarkers?: MapEntityViewModel[];
  } = $props();
  // A Faden is recognised by what waits at its other end, not by a number.
  let threadRows = $derived.by(() => {
    const ends = new Map<string, MapEntityViewModel | null>();
    for (const edge of panelEdges) {
      ends.set(edge.source_id, null);
      ends.set(edge.target_id, null);
    }
    if (ends.size)
      for (const marker of panelMarkers) {
        const key =
          marker.type === "webgemeindezentrum"
            ? marker.faden_endpoint_id
            : marker.id;
        if (ends.has(key)) ends.set(key, marker);
      }
    return panelEdges.map((edge) => ({
      id: edge.id,
      label: edge.faden_type ? FADEN_TYPE_LABELS[edge.faden_type] : "Faden",
      title: [edge.source_id, edge.target_id]
        .map((key) => ends.get(key))
        .find((marker) => marker && marker.id !== $selection?.id)?.title,
    }));
  });
  let panelContent = $state<HTMLDivElement>();
  // A hairline below the header appears only while content runs beneath it.
  let scrolled = $state(false);
  let lastEdge = $state<string | null>(null);
  async function follow(next: NonNullable<Selection>) {
    lastEdge = $selection?.type === "edge" ? $selection.id : null;
    enterFokus(next);
    await tick();
    if ($selection !== next || !panelContent?.isConnected) return;
    panelContent.scrollTop = 0;
    panelContent.focus({ preventScroll: true });
  }

  let kompositionPanel: KompositionPanelHandle | null = $state(null);
  // Choosing a map point needs the map, not a sheet covering 88% of it.
  let placingGarnrolle = $derived(
    $systemState === "komposition" &&
      $kompositionDraft?.mode === "place-garnrolle",
  );
  let sheetStage: SheetStage = $state(
    $systemState === "komposition" &&
      $kompositionDraft?.mode !== "place-garnrolle"
      ? "full"
      : "compact",
  );
  let previousPanelIdentity = $state(
    $systemState === "komposition"
      ? `komposition:${$kompositionDraft?.mode ?? "unknown"}`
      : $selection
        ? `${$selection.type}:${$selection.id}`
        : "",
  );
  let panelTitle = $derived.by(() =>
    derivePanelTitle($systemState, $kompositionDraft, $selection),
  );
  let dragStartY = 0;
  let dragStartHeight = 0;
  let dragHeight: number | null = $state(null);
  let dragging = $state(false);
  let dragMoved = false;
  let activePointerId: number | null = null;

  function resetSheetPointerState(): void {
    dragHeight = null;
    dragging = false;
    dragMoved = false;
    activePointerId = null;
  }

  function derivePanelTitle(
    state: SystemState,
    draft: KompositionDraft,
    currentSelection: Selection,
  ): string {
    if (state === "komposition") {
      return draft?.mode === "place-garnrolle"
        ? "Garnrolle platzieren"
        : "Knoten knüpfen";
    }

    if (currentSelection?.type === "node") return "Knoten";
    if (currentSelection?.type === "webgemeindezentrum")
      return "Webgemeindezentrum";
    if (
      currentSelection?.type === "account" ||
      currentSelection?.type === "garnrolle"
    ) {
      return "Garnrolle";
    }
    if (currentSelection?.type === "edge") return "Faden";
    return "Details";
  }

  $effect.pre(() => {
    const nextPanelIdentity =
      $systemState === "komposition"
        ? `komposition:${$kompositionDraft?.mode ?? "unknown"}`
        : $selection
          ? `${$selection.type}:${$selection.id}`
          : "";

    if (nextPanelIdentity !== previousPanelIdentity) {
      previousPanelIdentity = nextPanelIdentity;
      sheetStage =
        $systemState === "komposition" &&
        $kompositionDraft?.mode !== "place-garnrolle"
          ? "full"
          : "compact";
      resetSheetPointerState();
      scrolled = false;
      pickingPlace = false;
    }
  });

  // On a phone the open form covers the map. Lower the sheet for the choice
  // of a place and raise it again as soon as the place is set.
  let pickingPlace = false;
  function pickPlace(): void {
    pickingPlace = true;
    setSheetStage("compact");
  }
  $effect.pre(() => {
    if ($kompositionDraft?.lngLat && pickingPlace) {
      pickingPlace = false;
      setSheetStage("full");
    }
  });

  function setSheetStage(stage: SheetStage): void {
    sheetStage = stage;
    resetSheetPointerState();
  }

  function toggleSheetStage(): void {
    setSheetStage(sheetStage === "compact" ? "full" : "compact");
  }

  function nearestSheetStage(height: number): SheetStage {
    const viewport = window.innerHeight;
    const compact = Math.min(270, Math.max(190, viewport * 0.29));
    return Math.abs(height - compact) <= Math.abs(height - viewport * 0.88)
      ? "compact"
      : "full";
  }

  function handleSheetPointerDown(event: PointerEvent): void {
    if (!event.isPrimary || event.button !== 0 || dragging) return;
    const handle = event.currentTarget as HTMLElement;
    if (handle.getClientRects().length === 0) return;
    const aside = handle.closest<HTMLElement>('[data-testid="context-panel"]');
    if (!aside) return;
    event.preventDefault();
    handle.setPointerCapture(event.pointerId);
    activePointerId = event.pointerId;
    dragStartY = event.clientY;
    dragStartHeight = aside.getBoundingClientRect().height;
    dragHeight = dragStartHeight;
    dragging = true;
    dragMoved = false;
  }

  function handleSheetPointerMove(event: PointerEvent): void {
    if (!dragging || event.pointerId !== activePointerId) return;
    const delta = dragStartY - event.clientY;
    if (Math.abs(delta) >= DRAG_THRESHOLD_PX) dragMoved = true;
    if (!dragMoved) return;

    event.preventDefault();
    const minHeight = 190;
    const maxHeight = window.innerHeight * 0.88;
    dragHeight = Math.min(
      maxHeight,
      Math.max(minHeight, dragStartHeight + delta),
    );
  }

  function finishSheetPointer(event: PointerEvent, cancelled: boolean): void {
    if (!dragging || event.pointerId !== activePointerId) return;
    const moved = dragMoved;
    const finalHeight = dragHeight ?? dragStartHeight;
    const handle = event.currentTarget as HTMLElement;

    // Reset before releasePointerCapture(): browsers may synchronously dispatch
    // lostpointercapture, which must then observe an already-clean state.
    resetSheetPointerState();
    if (handle.hasPointerCapture(event.pointerId)) {
      handle.releasePointerCapture(event.pointerId);
    }

    if (cancelled) return;
    if (moved) setSheetStage(nearestSheetStage(finalHeight));
    else toggleSheetStage();
  }

  function handleSheetPointerUp(event: PointerEvent): void {
    finishSheetPointer(event, false);
  }

  function handleSheetPointerCancel(event: PointerEvent): void {
    finishSheetPointer(event, true);
  }

  function handleSheetLostPointerCapture(event: PointerEvent): void {
    if (!dragging || event.pointerId !== activePointerId) return;
    resetSheetPointerState();
  }

  function handleSheetHandleClick(event: MouseEvent): void {
    if (event.detail !== 0) return;
    const handle = event.currentTarget as HTMLElement;
    if (handle.getClientRects().length === 0) return;
    toggleSheetStage();
  }

  function handleSheetKeydown(event: KeyboardEvent): void {
    const handle = event.currentTarget as HTMLElement;
    if (handle.getClientRects().length === 0) return;
    if (event.key === "ArrowUp" || event.key === "End") {
      event.preventDefault();
      setSheetStage("full");
    } else if (event.key === "ArrowDown" || event.key === "Home") {
      event.preventDefault();
      setSheetStage("compact");
    }
  }

  function closePanel() {
    if ($systemState === "komposition") {
      kompositionPanel?.requestClose();
      return;
    }
    leaveToNavigation();
  }

  function handleRelated(event: CustomEvent<RelatedMapSelection>) {
    dispatch("selectRelated", event.detail);
  }

  function handleDomainChanged(event: CustomEvent<MapDomainChanged>) {
    dispatch("domainChanged", event.detail);
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.repeat || event.defaultPrevented) return;
    if (
      event.key === "Escape" &&
      $contextPanelOpen &&
      !$isSearchOpen &&
      !$isFilterOpen
    )
      closePanel();
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#snippet threads()}
  {#if panelEdges.length}
    <section class="fp-section" aria-label="Sichtbare Fäden">
      <h4>{panelEdges.length === 1 ? "Faden" : "Fäden"}</h4>
      <ul class="fp-rows">
        {#each threadRows as { id, label, title } (id)}
          <li>
            <button
              type="button"
              class="fp-row"
              aria-label={`${title ? `${title}, ` : ""}${label} öffnen`}
              onclick={() => follow({ type: "edge", id })}
            >
              <span
                >{title ?? label}
                {#if title}<small>{label}</small>{/if}</span
              >
            </button>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
{/snippet}

{#if $contextPanelOpen}
  <aside
    class="context-panel"
    class:stage-compact={sheetStage === "compact"}
    class:stage-full={sheetStage === "full"}
    class:composition={$systemState === "komposition"}
    class:placing-garnrolle={placingGarnrolle}
    class:dragging
    data-testid="context-panel"
    data-sheet-stage={sheetStage}
    aria-label={panelTitle}
    style:height={dragHeight === null ? null : `${dragHeight}px`}
  >
    <button
      type="button"
      class="sheet-handle"
      data-testid="sheet-handle"
      aria-controls="context-panel-content"
      aria-expanded={sheetStage === "full"}
      aria-label={sheetStage === "compact"
        ? "Panel vollständig öffnen oder ziehen"
        : "Panel kompakt anzeigen oder ziehen"}
      onpointerdown={handleSheetPointerDown}
      onpointermove={handleSheetPointerMove}
      onpointerup={handleSheetPointerUp}
      onpointercancel={handleSheetPointerCancel}
      onlostpointercapture={handleSheetLostPointerCapture}
      onclick={handleSheetHandleClick}
      onkeydown={handleSheetKeydown}
    >
      <span aria-hidden="true"></span>
    </button>
    <header
      class="panel-header"
      class:composition={$systemState === "komposition"}
      class:scrolled
    >
      <h2 class="panel-title">{panelTitle}</h2>
      <button
        type="button"
        class="mobile-panel-title"
        aria-controls="context-panel-content"
        aria-expanded={sheetStage === "full"}
        aria-label={`${panelTitle}: ${sheetStage === "compact" ? "Details öffnen" : "Verkleinern"}`}
        onclick={toggleSheetStage}
      >
        {#if sheetStage === "compact"}<span>Details</span>{/if}
        <svg viewBox="0 0 20 20" aria-hidden="true">
          <path
            d={sheetStage === "compact" ? "M5 12.5l5-5 5 5" : "M5 7.5l5 5 5-5"}
          />
        </svg>
      </button>
      <button
        type="button"
        class="close-btn"
        onclick={closePanel}
        aria-label="Schließen"
      >
        <svg viewBox="0 0 20 20" aria-hidden="true">
          <path d="M5 5l10 10M15 5L5 15" />
        </svg>
      </button>
    </header>

    <div
      class="panel-content"
      id="context-panel-content"
      bind:this={panelContent}
      tabindex="-1"
      role="group"
      aria-label={panelTitle}
      onscroll={(event) => (scrolled = event.currentTarget.scrollTop > 4)}
    >
      {#if $systemState === "komposition"}
        <KompositionPanel
          bind:this={kompositionPanel}
          onPickPlace={pickPlace}
        />
      {:else if $selection}
        {#if $selection.type !== "edge" && panelEdges.some((edge) => edge.id === lastEdge)}
          <button
            type="button"
            class="back"
            onclick={() => lastEdge && follow({ type: "edge", id: lastEdge })}
            >Zurück zum Faden</button
          >
        {/if}
        {#if $selection.type === "node"}
          <NodePanel
            on:selectRelated={handleRelated}
            on:domainChanged={handleDomainChanged}
            {threads}
          />
        {:else if $selection.type === "account" || $selection.type === "garnrolle"}
          {#await import("./panels/AccountPanel.svelte")}
            <p role="status">Lade Garnrolle…</p>
          {:then accountPanel}
            <accountPanel.default on:selectRelated={handleRelated} {threads} />
          {/await}
        {:else if $selection.type === "webgemeindezentrum"}
          {#await import("./panels/WebgemeindezentrumPanel.svelte")}
            <p role="status">Lade Webgemeindezentrum…</p>
          {:then centerPanel}
            <centerPanel.default {threads} />
          {/await}
        {:else if $selection.type === "edge"}
          {#if panelEdges[0]?.id === $selection.id}
            <EdgePanel edge={panelEdges[0]} markers={panelMarkers} {follow} />
          {:else}
            <p role="status">Dieser Faden ist nicht mehr verfügbar.</p>
          {/if}
        {/if}
      {/if}
    </div>
  </aside>
{/if}

<style>
  .context-panel {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 0;
    width: var(--context-panel-width);
    z-index: var(--z-map-context-panel);
    /* Eine ruhige, deckende Fläche: keine Struktur hinter Schrift. */
    background: var(--context-material);
    color: var(--text);
    box-shadow:
      inset 1px 0 0 var(--context-edge),
      -8px 0 28px var(--context-shade);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    box-sizing: border-box;
  }

  .sheet-handle,
  .mobile-panel-title {
    display: none;
  }

  .panel-header {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    min-height: 56px;
    padding: 0 0.4rem 0 1.25rem;
    border-bottom: 1px solid transparent;
    flex: 0 0 auto;
  }

  .panel-header.scrolled {
    border-bottom-color: var(--panel-border);
  }

  .panel-title {
    flex: 1;
    min-width: 0;
    margin: 0;
    color: var(--muted);
    font-size: 0.9rem;
    font-weight: 600;
  }

  .panel-header.composition .panel-title {
    color: var(--text);
    font-size: 1.25rem;
    font-weight: 700;
    letter-spacing: -0.015em;
  }

  .close-btn,
  .mobile-panel-title {
    align-items: center;
    justify-content: center;
    gap: 0.3rem;
    min-width: 44px;
    min-height: 44px;
    padding: 0;
    border: 0;
    border-radius: 999px;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    font-weight: 600;
    cursor: pointer;
  }

  .close-btn {
    display: flex;
  }

  .close-btn:hover,
  .mobile-panel-title:hover {
    background: var(--accent-soft);
  }

  .panel-header svg {
    width: 20px;
    height: 20px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .panel-content {
    padding: 0.35rem 1.25rem 1.5rem;
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .back {
    min-height: 44px;
    margin-top: -0.5rem;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--accent);
    font: inherit;
    font-size: 0.95rem;
    font-weight: 600;
    cursor: pointer;
  }

  .panel-content:focus-visible {
    outline-offset: -3px;
  }

  @media (max-width: 768px), (max-height: 500px) and (pointer: coarse) {
    .context-panel {
      top: auto;
      left: 0;
      width: auto;
      padding-bottom: env(safe-area-inset-bottom);
      border-radius: 18px 18px 0 0;
      box-shadow:
        inset 0 1px 0 var(--context-edge),
        0 -8px 28px var(--context-shade);
      transition: height var(--motion-ui);
    }

    .context-panel.stage-compact {
      height: clamp(190px, 29dvh, 270px);
    }

    .context-panel.stage-full {
      height: 88dvh;
    }

    .context-panel.dragging {
      transition: none;
      user-select: none;
    }

    /* Die ganze Kopfzeile ist die Greiffläche; nur die Knöpfe liegen darauf. */
    .sheet-handle {
      position: absolute;
      inset: 0 0 auto;
      display: block;
      height: 56px;
      padding: 0;
      border: 0;
      background: transparent;
      cursor: ns-resize;
      touch-action: none;
    }

    .sheet-handle span {
      position: absolute;
      top: 8px;
      left: calc(50% - 18px);
      width: 36px;
      height: 4px;
      border-radius: 999px;
      background: var(--panel-border-strong);
    }

    .sheet-handle:focus-visible {
      outline: 3px solid var(--accent);
      outline-offset: -4px;
      border-radius: 18px 18px 0 0;
    }

    .panel-header {
      position: relative;
      padding-top: 6px;
      min-height: 50px;
      pointer-events: none;
    }

    .panel-header button {
      pointer-events: auto;
    }

    .mobile-panel-title {
      display: flex;
    }

    .stage-compact .mobile-panel-title {
      padding-inline: 0.8rem 0.6rem;
    }
  }

  /*
   * A real iPad portrait may have a 768-1024 CSS-pixel viewport, where the
   * ordinary context panel is otherwise a tall right-hand hit target. Keep
   * Garnrolle point picking in a small bottom sheet across tablet and mobile.
   * All other panels retain their existing layout and full/compact defaults.
   */
  @media (max-width: 1024px), (max-width: 1400px) and (any-pointer: coarse) {
    .context-panel.placing-garnrolle {
      top: auto;
      left: 0;
      width: auto;
      padding-bottom: env(safe-area-inset-bottom);
      border-radius: 18px 18px 0 0;
      box-shadow:
        inset 0 1px 0 var(--context-edge),
        0 -8px 28px var(--context-shade);
    }

    .context-panel.placing-garnrolle.stage-compact {
      /* Keep both 44px action buttons fully visible on small touch screens. */
      height: clamp(240px, 32dvh, 290px);
    }

    .context-panel.placing-garnrolle.stage-full {
      height: 88dvh;
    }

    .context-panel.placing-garnrolle .sheet-handle {
      position: absolute;
      inset: 0 0 auto;
      display: block;
      height: 56px;
      padding: 0;
      border: 0;
      background: transparent;
      cursor: ns-resize;
      touch-action: none;
    }

    .context-panel.placing-garnrolle .sheet-handle span {
      position: absolute;
      top: 8px;
      left: calc(50% - 18px);
      width: 36px;
      height: 4px;
      border-radius: 999px;
      background: var(--panel-border-strong);
    }

    .context-panel.placing-garnrolle .panel-header {
      position: relative;
      padding-top: 6px;
      min-height: 50px;
      pointer-events: none;
    }

    .context-panel.placing-garnrolle .panel-header button {
      pointer-events: auto;
    }

    .context-panel.placing-garnrolle .mobile-panel-title {
      display: flex;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .context-panel {
      transition: none;
    }
  }
</style>
