<script lang="ts">
  import { onDestroy } from "svelte";
  import { page } from "$app/stores";
  import CenterGovernance from "$lib/components/governance/CenterGovernance.svelte";
  import ConversationPreview from "$lib/components/conversation/ConversationPreview.svelte";
  import { selection } from "$lib/stores/uiView";
  import {
    buildPanelEndpoint,
    createPanelDetailsLoader,
  } from "$lib/panels/panelDetails";
  import type { Snippet } from "svelte";
  import PanelEmblem from "./PanelEmblem.svelte";
  import { formatDate } from "$lib/utils/formatDate";
  import type { MapEntityWebgemeindezentrum } from "$lib/map/types";
  import {
    webgemeindezentrumTruthHeading,
    type WebgemeindezentrumDetails,
  } from "$lib/webgemeindezentrum/details";

  let { threads }: { threads?: Snippet } = $props();

  let detailsLoadFailed = $state(false);
  function focusHeading(node: HTMLHeadingElement): void {
    node.focus();
  }
  const detailsLoader = createPanelDetailsLoader<WebgemeindezentrumDetails>(
    selection,
    {
      buildEndpoint: (id) => buildPanelEndpoint("webgemeindezentrum", id),
      resourceLabel: "Webgemeindezentrum",
      onSelectionChange: () => {
        detailsLoadFailed = false;
      },
      onError: (error) => {
        console.error(error);
        detailsLoadFailed = true;
      },
    },
  );
  const detailsStore = detailsLoader.details;
  const loadingStore = detailsLoader.isLoading;
  onDestroy(detailsLoader.destroy);

  let fallback = $derived(
    $selection?.data as MapEntityWebgemeindezentrum | undefined,
  );
  let details = $derived($detailsStore);
  let title = $derived(
    details?.title || fallback?.title || "Webgemeindezentrum",
  );
  let locationState = $derived(
    details?.location_state || fallback?.location_state,
  );
  let locationStateLabel = $derived(
    details?.location_state_label || fallback?.location_state_label,
  );
  let locationLabel = $derived(
    details?.location_label || fallback?.location_label,
  );
  let meetingNote = $derived(details?.meeting_note || fallback?.meeting_note);
  let accessNote = $derived(details?.access_note || fallback?.access_note);
  let ortsweberei = $derived(details?.ortsweberei || fallback?.ortsweberei);
  let location = $derived(
    details?.location ||
      (fallback ? { lat: fallback.lat, lon: fallback.lon } : undefined),
  );
  let history = $derived(details?.location_history || []);
  let centerId = $derived(details?.id || fallback?.id);
  let conversationId = $derived(
    details?.conversation_id || fallback?.conversation_id,
  );
  let truthHeading = $derived(webgemeindezentrumTruthHeading(locationState));
  // The kind stays part of the heading for assistive technology. Visibly the
  // line above already says it, so the place name can stand alone.
  const KIND = "Webgemeindezentrum ";
  let placeName = $derived(
    title.startsWith(KIND) ? title.slice(KIND.length) : title,
  );
  // The state is shown once, beside the name; the note need not repeat it.
  let openQuestion = $derived.by(() => {
    const prefix = `${locationStateLabel}: `;
    return accessNote?.startsWith(prefix)
      ? accessNote.slice(prefix.length)
      : accessNote;
  });
  let fullViewMode = $derived(
    $page.url.searchParams.get("view") === "webgemeindezentrum",
  );
  let mapHref = $derived(
    centerId
      ? `/map?focus=webgemeindezentrum:${encodeURIComponent(centerId)}`
      : "/map",
  );
  let fullViewHref = $derived(
    centerId ? `${mapHref}&view=webgemeindezentrum` : "/map",
  );
</script>

{#snippet name()}{#if placeName !== title}<span class="sr-only">{KIND}</span
    >{/if}{placeName}{/snippet}

{#snippet status(testId: string)}
  {#if locationStateLabel}
    <p class="status" data-location-state={locationState}>
      <span class="state" data-testid={testId}>{locationStateLabel}</span>
      {#if truthHeading !== locationStateLabel}<span class="fp-note"
          >{truthHeading}</span
        >{/if}
    </p>
  {/if}
{/snippet}

{#snippet place(level: 2 | 4)}
  <section class="fp-section" aria-labelledby="center-place-heading">
    <h4 id="center-place-heading" class="fp-heading" aria-level={level}>
      Treffort
    </h4>
    {#if locationLabel}<p>{locationLabel}</p>{/if}
    {#if meetingNote}<p>{meetingNote}</p>{/if}
    {#if openQuestion}<p class="fp-note">{openQuestion}</p>{/if}
  </section>
{/snippet}

{#snippet background()}
  <details class="fp-section fp-disclosure">
    <summary>Hintergrund</summary>
    <div class="fp-stack">
      {#if history.length > 0}
        <ol class="timeline" aria-label="Standortverlauf">
          {#each history as event (event.event_id)}
            <li>
              <time class="date" datetime={event.decided_at}
                >{formatDate(event.decided_at)}</time
              >
              <span class="event"
                >{event.location_state_label}. {event.reason}</span
              >
            </li>
          {/each}
        </ol>
      {:else if detailsLoadFailed}
        <p class="fp-note">Der Standortverlauf ist gerade nicht verfügbar.</p>
      {:else if !$loadingStore}
        <p class="fp-note">Noch keine Änderung am Standort.</p>
      {/if}
      <dl class="fp-facts">
        {#if ortsweberei}
          <div>
            <dt>Gewebezelle</dt>
            <dd>{ortsweberei.gewebezelle_id}</dd>
          </div>
        {/if}
        {#if location}
          <div>
            <dt>Kartenpunkt</dt>
            <dd>{location.lat.toFixed(4)}, {location.lon.toFixed(4)}</dd>
          </div>
        {/if}
      </dl>
    </div>
  </details>
{/snippet}

{#snippet loadState()}
  {#if detailsLoadFailed}
    <p
      class="fp-note"
      role="alert"
      data-testid="webgemeindezentrum-details-error"
    >
      Aktuelle Angaben konnten nicht geladen werden. Gezeigt wird der Stand der
      Karte.
    </p>
  {/if}
{/snippet}

{#if fullViewMode}
  <section
    class="center-full-view"
    aria-labelledby="webgemeindezentrum-full-heading"
    data-testid="webgemeindezentrum-full-view"
  >
    <div class="fp full-shell">
      <a
        class="fp-button start"
        href={mapHref}
        data-testid="webgemeindezentrum-map-link">Zur Karte</a
      >
      <header class="full-header">
        <PanelEmblem kind="center" large />
        <div>
          <p class="fp-meta">Webgemeindezentrum</p>
          <h1
            id="webgemeindezentrum-full-heading"
            use:focusHeading
            tabindex="-1"
          >
            {@render name()}
          </h1>
          {#if ortsweberei}<p class="fp-meta">{ortsweberei.name}</p>{/if}
          {@render status("webgemeindezentrum-full-location-state")}
        </div>
      </header>
      {@render loadState()}

      <div class="work-grid">
        <div class="fp-stack">
          {#if centerId}
            <CenterGovernance {centerId} headingLevel={2} />
          {/if}
        </div>
        <div class="fp-stack">
          <div class="fp-section">
            {#if conversationId}
              {#key conversationId}
                <ConversationPreview
                  {conversationId}
                  heading="Gespräch"
                  headingLevel={2}
                  testId="webgemeindezentrum-full-conversation"
                />
              {/key}
            {:else}
              <h2 class="fp-heading">Gespräch</h2>
              <p class="fp-note">Noch kein Gesprächsraum veröffentlicht.</p>
            {/if}
          </div>
          {@render place(2)}
          {@render background()}
        </div>
      </div>
    </div>
  </section>
{:else}
  <section class="fp" aria-labelledby="webgemeindezentrum-heading">
    <div class="fp-identity">
      <PanelEmblem kind="center" />
      <div>
        <h3
          class="fp-title"
          id="webgemeindezentrum-heading"
          use:focusHeading
          tabindex="-1"
          data-testid="webgemeindezentrum-heading"
        >
          {@render name()}
        </h3>
        {#if ortsweberei}<p class="fp-meta">{ortsweberei.name}</p>{/if}
      </div>
    </div>
    {@render status("webgemeindezentrum-location-state")}
    {#if locationLabel}
      <div
        class="fp-compact fp-note"
        role="region"
        aria-label="Webgemeindezentrum im Überblick"
        data-testid="webgemeindezentrum-compact-summary"
      >
        {locationLabel}
      </div>
    {/if}

    <div class="fp-stack fp-full">
      {#if centerId}
        <a
          class="fp-button primary"
          href={fullViewHref}
          data-testid="webgemeindezentrum-full-view-link">Zentrum öffnen</a
        >
      {/if}
      {@render loadState()}
      {#if centerId}<CenterGovernance {centerId} />{/if}
      {#if conversationId}
        <div class="fp-section">
          {#key conversationId}
            <ConversationPreview
              {conversationId}
              heading="Gespräch"
              testId="webgemeindezentrum-conversation"
            />
          {/key}
        </div>
      {/if}
      {@render place(4)}
      {@render threads?.()}
      {@render background()}
    </div>
  </section>
{/if}

<style>
  h1,
  h3 {
    position: relative;
  }

  .status {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.35rem 0.65rem;
  }

  .state {
    padding: 0.2rem 0.7rem;
    border: 1px solid var(--accent);
    border-radius: 999px;
    font-size: 0.9rem;
    font-weight: 600;
  }

  /* Gestrichelt heißt überall im Gewebe: gewünscht, noch nicht beschlossen. */
  .status:is(
      [data-location-state="desired"],
      [data-location-state="provisional"],
      [data-location-state="relocation_proposed"]
    )
    .state {
    border-style: dashed;
  }

  .center-full-view {
    position: fixed;
    inset: 0;
    z-index: var(--z-map-modal);
    overflow: auto;
    box-sizing: border-box;
    padding: clamp(1rem, 3vw, 2rem) 0 clamp(2rem, 5vw, 4rem);
    background: var(--context-material);
    color: var(--text);
  }

  .full-shell {
    width: min(68rem, calc(100% - 2.5rem));
    margin-inline: auto;
  }

  .full-header {
    display: flex;
    align-items: center;
    gap: clamp(1rem, 3vw, 2rem);
    padding-block: clamp(0.5rem, 3vw, 2rem);
  }

  .full-header .status {
    margin-top: 0.8rem;
  }

  h1 {
    font-size: clamp(1.9rem, 4.5vw, 3rem);
    line-height: 1.08;
    letter-spacing: -0.03em;
    overflow-wrap: anywhere;
  }

  .work-grid {
    display: grid;
    grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr);
    align-items: start;
    gap: 1.1rem clamp(2rem, 6vw, 5rem);
  }

  @media (max-width: 820px) {
    .work-grid {
      grid-template-columns: minmax(0, 1fr);
    }
    .full-header {
      align-items: flex-start;
    }
  }
</style>
