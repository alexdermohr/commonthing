<script lang="ts">
  import { hasRenderableMapPosition } from "$lib/map/coordinates";
  import { browser } from "$app/environment";
  import { goto, invalidateAll } from "$app/navigation";
  import {
    kompositionDraft,
    lastCreatedNodeId,
    leaveToNavigation,
    systemState,
  } from "$lib/stores/uiView";
  import { authStore } from "$lib/auth/store";
  import { sensitiveSession } from "$lib/auth/sensitiveSession";
  import { rememberGarnrolleLocation } from "$lib/garnrolle/locationHandoff";
  import { createNode, ApiRequestError } from "$lib/api/domainWrites";
  import { listMyCircles, type AudienceCircle } from "$lib/api/audienceCircles";
  import {
    getNodeAudience,
    setNodeAudience,
    type NodeAudienceScope,
  } from "$lib/api/nodeAudience";
  import { combineKnottingTags, type KnottingTopic } from "$lib/knottingTopics";
  import { NODE_KIND_OPTIONS, isNodeKind } from "$lib/ui/productLanguage";
  import KnottingTopicsSelector from "$lib/components/KnottingTopicsSelector.svelte";
  import { onMount, tick } from "svelte";

  let {
    onPickPlace = undefined,
  }: {
    /** Clears the map for choosing a place where the panel covers it. */
    onPickPlace?: (() => void) | undefined;
  } = $props();

  let title = $state("");
  let description = $state("");
  let address = $state("");
  import EventTimeFields from "./EventTimeFields.svelte";
  import { eventInput } from "$lib/ui/eventTime";
  let nodeType = $state("");
  let from = $state("");
  let until = $state("");
  const timing = $derived(eventInput(from, until));
  let topics: KnottingTopic[] = $state([]);
  let isSubmitting = $state(false);
  let audienceScope: NodeAudienceScope = $state("public");
  let availableCircleList: AudienceCircle[] = $state([]);
  let chosenCircleIds: string[] = $state([]);
  let circleLoadError = $state("");
  let privateCreatedNodeId: string | null = $state(null);
  let createdNodeId: string | null = $state(null);
  let staleCreatedNode = $state(false);
  let activeCircles = $derived(
    availableCircleList.filter(
      (circle) =>
        circle.state === "active" && circle.membership_status === "active",
    ),
  );
  let titleInput: HTMLInputElement | null = $state(null);

  let titleError = $state(false);
  let geographic = $state(true);
  let formError: string | null = $state(null);

  // One operation id identifies one semantic user action. A transport failure
  // may hide a successful server write, so retries reuse the same id while the
  // payload stays unchanged. Editing the form starts a new semantic action.
  let nodeOperationId: string | null = null;
  let nodeOperationSignature: string | null = null;

  let canWrite = $derived($authStore.authenticated);
  let placingGarnrolle = $derived(
    $kompositionDraft?.mode === "place-garnrolle",
  );
  let canSubmit = $derived.by(() => {
    const selected: NodeAudienceScope = audienceScope;
    return (
      privateCreatedNodeId === null &&
      createdNodeId === null &&
      !!title.trim() &&
      isNodeKind(nodeType) &&
      (nodeType !== "event" || !timing.error) &&
      (!geographic || !!$kompositionDraft?.lngLat) &&
      (selected !== "circles" ||
        (chosenCircleIds.length > 0 && chosenCircleIds.length <= 8))
    );
  });

  onMount(async () => {
    await tick();
    titleInput?.focus();
  });

  // The circle picker is a view onto the existing confirmed memberships,
  // not a location-derived list or a second house resource store.
  $effect(() => {
    const actor = $authStore.authenticated ? $authStore.account_id : null;
    availableCircleList = [];
    chosenCircleIds = [];
    circleLoadError = "";
    if (!actor) return;
    const controller = new AbortController();
    void listMyCircles(controller.signal)
      .then((circles) => {
        if (!controller.signal.aborted) availableCircleList = circles;
      })
      .catch(() => {
        if (!controller.signal.aborted)
          circleLoadError = "Gemeinschaften konnten nicht geladen werden.";
      });
    return () => controller.abort();
  });

  function toggleAudienceCircle(id: string, checked: boolean) {
    chosenCircleIds = checked
      ? [...chosenCircleIds, id]
      : chosenCircleIds.filter((value) => value !== id);
    formError = null;
  }

  function operationIdForNode(payload: {
    title: string;
    kind: string;
    address: string | null;
    location: { lat: number; lon: number } | null;
    summary?: string;
    tags: string[];
    search_visibility?: "private";
    audience_scope: NodeAudienceScope;
    circle_ids: string[];
  }): string {
    const signature = JSON.stringify(payload);
    if (!nodeOperationId || nodeOperationSignature !== signature) {
      nodeOperationId = crypto.randomUUID();
      nodeOperationSignature = signature;
    }
    return nodeOperationId;
  }

  async function returnToGarnrolleSettings(withLocation: boolean) {
    formError = null;
    const location = withLocation ? $kompositionDraft?.lngLat : undefined;
    const accountId = $authStore.account_id;
    if (withLocation) {
      if (!browser || !location || !accountId) {
        formError =
          "Der private Kartenanker konnte nicht für die Rückkehr gespeichert werden. Bitte versuche es erneut.";
        return;
      }
      const selected = { lat: location[1], lon: location[0] };
      const memoryReady = rememberGarnrolleLocation(accountId, selected);
      const stored = sensitiveSession.write(
        accountId,
        `weltgewebe:garnrolle-return-location:${accountId}`,
        JSON.stringify(selected),
      );
      if (!stored && !memoryReady) {
        formError =
          "Der private Kartenanker konnte nicht sicher an dein Profil übergeben werden. Bitte melde dich erneut an.";
        return;
      }
    }
    leaveToNavigation();
    await goto("/settings#meine-garnrolle");
  }

  export function requestClose() {
    handleCancel();
  }

  function handleCancel() {
    if (placingGarnrolle) {
      void returnToGarnrolleSettings(false);
      return;
    }
    leaveToNavigation();
  }

  function describeCreateNodeError(err: unknown): string {
    if (err instanceof ApiRequestError) {
      if (err.status === 401 || err.status === 403) {
        return "Du hast keine Berechtigung, einen Knoten anzulegen.";
      }
      if (err.status === 400) {
        return "Bitte prüfe deine Eingaben: Name und Knotenart sowie ein gültiger optionaler Ort werden benötigt.";
      }
      if (err.status === 409) {
        return "Dieser Knoten existiert bereits.";
      }
    }
    return "Der Knoten konnte nicht gespeichert werden. Bitte versuche es später erneut.";
  }

  async function finalizeSuccess(nodeId: string) {
    await invalidateAll();
    if (geographic) lastCreatedNodeId.set(nodeId);
    leaveToNavigation();
    if (!geographic)
      await goto(`/map?focus=node:${encodeURIComponent(nodeId)}`);
  }

  async function handleSubmit(e: Event) {
    e.preventDefault();
    // Creation has already succeeded: never re-POST this canonical node after
    // its separate audience grant fails. Open the persisted private node.
    if (privateCreatedNodeId !== null || createdNodeId !== null) return;
    formError = null;
    titleError = !title.trim();

    if (!canSubmit || titleError || !canWrite) {
      return;
    }

    isSubmitting = true;
    try {
      // Create a local snapshot to guard against stale state transitions
      const submitDraft = $kompositionDraft;
      const location =
        geographic && submitDraft?.lngLat
          ? { lat: submitDraft.lngLat[1], lon: submitDraft.lngLat[0] }
          : null;
      if (location && !hasRenderableMapPosition(location)) {
        formError = "Die Koordinaten sind ungültig.";
        return;
      }

      const creator = $authStore.account_id;
      const selectedCircleIds =
        audienceScope === "circles" ? [...chosenCircleIds].sort() : [];
      const nodePayload = {
        title: title.trim(),
        kind: nodeType,
        ...(nodeType === "event" && timing.time
          ? { event_time: timing.time }
          : {}),
        address: address.trim() || null,
        location,
        summary: description.trim() || undefined,
        tags: combineKnottingTags(topics, []),
        // A restricted node must be private from its FIRST canonical INSERT.
        // Giving it to a circle happens only after this durable owner-only step.
        ...(audienceScope === "public"
          ? {}
          : { search_visibility: "private" as const }),
      };
      const node = await createNode({
        ...nodePayload,
        operation_id: operationIdForNode({
          ...nodePayload,
          audience_scope: audienceScope,
          circle_ids: selectedCircleIds,
        }),
      });
      createdNodeId = node.id;

      if (audienceScope === "circles") {
        if (!creator || $authStore.account_id !== creator) {
          privateCreatedNodeId = node.id;
          formError =
            "Der Knoten ist privat gespeichert. Nach einem Kontowechsel kann er nicht automatisch freigegeben werden.";
          return;
        }
        try {
          const initial = await getNodeAudience(node.id);
          await setNodeAudience(node.id, "circles", selectedCircleIds, {
            scope: initial.scope,
            circle_ids: initial.circle_ids,
          });
        } catch {
          // Never fall back to creating a public node or a new duplicate.
          privateCreatedNodeId = node.id;
          formError =
            "Der Knoten wurde privat gespeichert, aber die Gemeinschaftsfreigabe ist fehlgeschlagen. Du kannst sie direkt am Knoten nachholen.";
          return;
        }
      }

      // Guard: only proceed if we are still in komposition state and the
      // draft hasn't been replaced in the meantime.
      if ($systemState === "komposition" && $kompositionDraft === submitDraft) {
        // Der Faden ist keine zweite Nutzeraktion. Der Server hat ihn bereits
        // als Projektion derselben Webungsaktion erzeugt oder die Anfrage
        // fehlgeschlagen zurückgegeben.
        await finalizeSuccess(node.id);
      } else if ($systemState === "komposition") {
        // A new map point replaced this draft while the earlier POST was
        // pending. Keep the committed result visible without re-posting it.
        staleCreatedNode = true;
      }
    } catch (err) {
      formError = createdNodeId
        ? "Der Knoten wurde gespeichert, aber die Anzeige konnte nicht aktualisiert werden. Öffne den gespeicherten Knoten über den Link."
        : describeCreateNodeError(err);
    } finally {
      isSubmitting = false;
    }
  }
</script>

<div class="fp">
  {#if !canWrite}
    <div class="fp-stack">
      {#if $authStore.state === "checking"}
        <p class="fp-note" role="status">Anmeldung wird geprüft…</p>
      {:else if $authStore.state === "degraded"}
        <p role="status">Anmeldung konnte nicht geprüft werden.</p>
        <button
          type="button"
          class="fp-button primary"
          onclick={() => authStore.checkAuth({ force: true })}
          >Erneut prüfen</button
        >
      {:else}
        <p>Zum Beitragen brauchst du eine Anmeldung.</p>
        <a class="fp-button primary" href="/login">Mit E-Mail anmelden</a>
      {/if}
      <button type="button" class="fp-button" onclick={handleCancel}
        >Schließen</button
      >
    </div>
  {:else if staleCreatedNode && createdNodeId}
    <div class="fp-stack" role="status" data-testid="node-creation-stale-draft">
      <h3 class="fp-title">Knoten gespeichert</h3>
      <p>
        Während des Speicherns wurde ein anderer Kartenort gewählt. Der Knoten
        liegt am ursprünglich gewählten Ort.
      </p>
      <a
        class="fp-button primary"
        href={"/map?focus=node:" + encodeURIComponent(createdNodeId)}
      >
        Gespeicherten Knoten öffnen
      </a>
      <button type="button" class="fp-button" onclick={handleCancel}>
        Zur Karte
      </button>
    </div>
  {:else if placingGarnrolle}
    <div class="fp-stack" data-testid="garnrolle-placement">
      {#if formError}
        <p class="fp-error" role="alert">{formError}</p>
      {/if}
      {#if $kompositionDraft?.lngLat}
        <div class="place set">
          <strong>Privater Kartenanker gewählt</strong>
          <span class="fp-note"
            >Zum Verschieben eine andere Stelle antippen.</span
          >
        </div>
      {:else}
        <div class="place">
          <strong>Ort ausstehend</strong>
          <span class="fp-note"
            >Tippe auf die Karte. Veröffentlicht wird erst, was du danach in den
            Einstellungen wählst und speicherst.</span
          >
        </div>
      {/if}
      <div class="fp-actions">
        <button
          type="button"
          class="fp-button"
          onclick={() => returnToGarnrolleSettings(false)}
        >
          Abbrechen
        </button>
        <button
          type="button"
          class="fp-button primary"
          disabled={!$kompositionDraft?.lngLat}
          onclick={() => returnToGarnrolleSettings(true)}
          data-testid="confirm-garnrolle-location"
        >
          Punkt übernehmen
        </button>
      </div>
      <p class="fp-note fp-full">
        Andere Garnrollen und Knoten sind während der Wahl durchlässig. Ein Tipp
        nahe einer genau und öffentlich verorteten Garnrolle übernimmt deren
        Punkt.
      </p>
    </div>
  {:else}
    <form onsubmit={handleSubmit} class="fp-form">
      <div class="fp-field fp-full">
        <label for="title">Name</label>
        <input
          type="text"
          id="title"
          bind:this={titleInput}
          bind:value={title}
          class="fp-control"
          disabled={isSubmitting}
          required
          aria-invalid={titleError}
          aria-describedby={titleError ? "title-error" : undefined}
        />
        {#if titleError}
          <span id="title-error" class="fp-error">Name ist erforderlich</span>
        {/if}
      </div>

      <div class="fp-field fp-full">
        <label for="nodeType">Knotenart</label>
        <select
          id="nodeType"
          bind:value={nodeType}
          class="fp-control"
          disabled={isSubmitting}
        >
          <option value="" disabled>Art auswählen</option>
          {#each NODE_KIND_OPTIONS as option}
            <option value={option.id}>{option.label}</option>
          {/each}
        </select>
      </div>

      {#if nodeType === "event"}
        <div class="fp-full">
          <EventTimeFields
            bind:from
            bind:until
            error={timing.error}
            disabled={isSubmitting}
          />
        </div>
      {/if}

      <div class="place-group">
        <label class="check"
          ><input
            type="checkbox"
            bind:checked={geographic}
            disabled={isSubmitting}
          />Mit Kartenort</label
        >
        {#if geographic}
          {#if $kompositionDraft?.lngLat}
            <div class="place state-set">
              <strong>Ort gewählt</strong>
              <span class="fp-note"
                >Zum Ändern eine andere Stelle auf der Karte gedrückt halten.</span
              >
            </div>
          {:else}
            <div class="place state-pending">
              <strong>Ort ausstehend</strong>
              <span class="fp-note"
                >Halte die Stelle auf der Karte etwa eine Sekunde gedrückt.</span
              >
            </div>
          {/if}
          {#if onPickPlace}
            <button
              type="button"
              class="fp-button pick"
              onclick={onPickPlace}
              disabled={isSubmitting}
              >{$kompositionDraft?.lngLat
                ? "Anderen Ort wählen"
                : "Karte zeigen"}</button
            >
          {/if}
        {:else}
          <p class="fp-hint">
            Der Knoten erscheint nicht auf der Karte, bleibt aber über Einträge,
            Suche und Link erreichbar.
          </p>
        {/if}
      </div>

      <div class="fp-full">
        <KnottingTopicsSelector
          id="create-knot-topics"
          bind:value={topics}
          disabled={isSubmitting}
        />
      </div>

      <div class="fp-field fp-full">
        <label for="description">Kurze Beschreibung</label>
        <textarea
          id="description"
          bind:value={description}
          class="fp-control"
          rows="3"
          disabled={isSubmitting}></textarea>
      </div>

      <div class="fp-field fp-full">
        <label for="address">Adresse (optional)</label>
        <input
          type="text"
          id="address"
          bind:value={address}
          class="fp-control"
          disabled={isSubmitting}
        />
      </div>

      <div class="fp-field fp-full">
        <label for="new-node-audience-scope"
          >Sichtbarkeit des neuen Knotens</label
        >
        <select
          id="new-node-audience-scope"
          bind:value={audienceScope}
          class="fp-control"
          disabled={isSubmitting}
        >
          <option value="public">Öffentlich</option>
          <option value="private">Nur ich</option>
          <option value="circles">Nur ausgewählte Gemeinschaften</option>
        </select>
        {#if audienceScope === "circles"}
          <fieldset disabled={isSubmitting}>
            <legend>Gemeinschaften auswählen</legend>
            {#each activeCircles as circle (circle.id)}
              <label class="check">
                <input
                  type="checkbox"
                  checked={chosenCircleIds.includes(circle.id)}
                  disabled={!chosenCircleIds.includes(circle.id) &&
                    chosenCircleIds.length >= 8}
                  onchange={(event) =>
                    toggleAudienceCircle(
                      circle.id,
                      event.currentTarget.checked,
                    )}
                />
                {circle.name}
              </label>
            {:else}
              <p class="fp-hint">Keine bestätigte Gemeinschaft verfügbar.</p>
            {/each}
            {#if circleLoadError}
              <p class="fp-error" role="alert">{circleLoadError}</p>
            {/if}
          </fieldset>
        {/if}
      </div>

      <div class="finish fp-full">
        {#if formError}
          <div class="fp-error" role="alert">
            {formError}
            {#if privateCreatedNodeId}
              <a
                class="fp-link"
                href={`/map?focus=node:${encodeURIComponent(privateCreatedNodeId)}`}
              >
                Privat gespeicherten Knoten öffnen
              </a>
            {:else if createdNodeId}
              <a
                class="fp-link"
                href={"/map?focus=node:" + encodeURIComponent(createdNodeId)}
              >
                Gespeicherten Knoten öffnen
              </a>
            {/if}
          </div>
        {/if}
        <p class="publication fp-hint" role="status">
          {audienceScope === "public"
            ? "Öffentlich sichtbar"
            : audienceScope === "private"
              ? "Nur für dich sichtbar"
              : "Nur für ausgewählte Gemeinschaften"}
          · {geographic
            ? $kompositionDraft?.lngLat
              ? "Mit Kartenort"
              : "Kartenort fehlt"
            : "Ohne Kartenort"}
          {#if address.trim()}
            · Mit Adresse{/if}
        </p>
        <div class="fp-actions">
          <button
            type="button"
            class="fp-button"
            onclick={handleCancel}
            disabled={isSubmitting}
          >
            Abbrechen
          </button>
          <button
            type="submit"
            class="fp-button primary"
            disabled={isSubmitting || !canSubmit}
          >
            {isSubmitting
              ? "Wird gespeichert…"
              : audienceScope === "public"
                ? "Öffentlich eintragen"
                : audienceScope === "private"
                  ? "Privat speichern"
                  : "Mit Gemeinschaften teilen"}
          </button>
        </div>
      </div>
    </form>
  {/if}
</div>

<style>
  .place-group {
    display: grid;
    gap: 0.5rem;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    min-height: 44px;
    font-weight: 600;
  }
  .check input {
    flex: none;
    width: 1.15rem;
    height: 1.15rem;
    margin: 0;
    accent-color: var(--accent);
  }
  .place {
    display: grid;
    gap: 0.15rem;
    padding: 0.7rem 0.9rem;
    border: 1px dashed var(--panel-border-strong);
    border-radius: 10px;
  }
  .place.set,
  .place.state-set {
    border: 1px solid var(--accent);
  }
  .pick {
    display: none;
  }
  fieldset {
    min-width: 0;
    margin: 0.4rem 0 0;
    padding: 0;
    border: 0;
  }
  legend {
    padding: 0;
  }
  /* Abschluss und Fehlermeldung bleiben beim Ausfüllen erreichbar. */
  .finish {
    position: sticky;
    bottom: -1.5rem;
    display: grid;
    gap: 0.6rem;
    margin: 0 -1.25rem -1.5rem;
    padding: 0.8rem 1.25rem 1rem;
    border-top: 1px solid var(--panel-border);
    background: var(--context-material);
  }
  @media (max-width: 768px), (max-height: 500px) and (pointer: coarse) {
    .pick {
      display: inline-flex;
    }
    :global(.stage-compact) .pick,
    :global(.stage-compact) .check {
      display: none;
    }
  }
</style>
