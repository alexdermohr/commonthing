<script lang="ts">
  import { parseOptionalNodeLocation } from "$lib/api/nodeLocation";
  import { createEventDispatcher, onDestroy, tick } from "svelte";
  import { invalidate } from "$app/navigation";
  import { leaveToNavigation, selection } from "$lib/stores/uiView";
  import { authStore } from "$lib/auth/store";
  import { ApiRequestError, replaceNode } from "$lib/api/domainWrites";
  import {
    buildPanelEndpoint,
    createPanelDetailsLoader,
  } from "$lib/panels/panelDetails";
  import { formatDate } from "$lib/utils/formatDate";
  import type { MapDomainChanged } from "$lib/components/map/mapRouteEvents";
  import {
    nodeKindLabel,
    NODE_KIND_OPTIONS,
    isNodeKind,
  } from "$lib/ui/productLanguage";
  import type { MapEntityViewModel, Node as MapNode } from "$lib/map/types";
  import {
    combineKnottingTags,
    knottingTopicTag,
    splitKnottingTags,
    type KnottingTopic,
  } from "$lib/knottingTopics";
  import KnottingTopicsSelector from "$lib/components/KnottingTopicsSelector.svelte";
  import NodeGovernance from "$lib/components/governance/NodeGovernance.svelte";
  import ConversationPreview from "$lib/components/conversation/ConversationPreview.svelte";
  import NodeAudienceControls from "./NodeAudienceControls.svelte";
  import PanelEmblem from "./PanelEmblem.svelte";
  import { weaveTopicColor } from "$lib/map/weaveTheme";
  import type { Snippet } from "svelte";

  let { threads }: { threads?: Snippet } = $props();

  const dispatch = createEventDispatcher<{
    selectRelated: {
      type: "node" | "garnrolle";
      id: string;
      title?: string;
      data?: MapEntityViewModel;
    };
    domainChanged: MapDomainChanged;
  }>();

  type NodeTab =
    | "uebersicht"
    | "gespraech"
    | "antraege"
    | "verlauf"
    | "bearbeiten";
  let activeTab: NodeTab = $state("uebersicht");
  let overviewTab: HTMLButtonElement | null = $state(null);
  let editTab: HTMLButtonElement | null = $state(null);
  let deleteTriggerButton: HTMLButtonElement | null = $state(null);
  let deleteCancelButton: HTMLButtonElement | null = $state(null);
  let titleInput: HTMLInputElement | null = $state(null);
  let editing = $state(false);
  let saving = $state(false);
  let deleting = $state(false);
  let deleteConfirmationOpen = $state(false);
  let mutationError = $state("");
  let archiveHref = $state("");
  let formTitle = $state("");
  import EventTimeFields from "./EventTimeFields.svelte";
  import type { EventTime } from "$lib/map/types";
  import {
    eventInput,
    eventLabel,
    eventPhase,
    localMinute,
  } from "$lib/ui/eventTime";
  import { minuteClock } from "$lib/stores/minuteClock";
  let formKind = $state("");
  let from = $state("");
  let until = $state("");
  let originalTime: EventTime | undefined = $state();
  const timing = $derived(eventInput(from, until, originalTime));
  let formSummary = $state("");
  let formInfo = $state("");
  let formAddress = $state("");
  let formLat = $state("");
  let formLon = $state("");
  let formTopics: KnottingTopic[] = $state([]);
  let formKeywords = $state("");
  let conflictNode: NodeDetails | null = $state(null);
  // A selection can return to the same ID while an earlier mutation is pending.
  let mutationGeneration = 0;
  let SimilarNodesComponent:
    | typeof import("./SimilarNodes.svelte").default
    | null = $state(null);
  let similarNodesLoadStarted = $state(false);

  type NodeHistoryEvent = {
    date: string;
    event: string;
    kind?: "created" | "updated";
  };

  interface NodeDetails {
    search_visibility?: MapNode["search_visibility"];
    event_time?: EventTime;
    id: string;
    title: string;
    summary?: string | null;
    info?: string | null;
    tags?: string[];
    address?: string | null;
    location?: { lat: number; lon: number } | null;
    created_at?: string;
    updated_at?: string;
    created_by_account_id?: string | null;
    created_by_account_current_title?: string | null;
    kind?: string;
    participants?: {
      account_title?: string;
      account_id: string;
      edge_kind?: string;
    }[];
    history?: NodeHistoryEvent[];
  }

  function resetMutationState() {
    mutationGeneration += 1;
    conflictNode = null;
    activeTab = "uebersicht";
    editing = false;
    saving = false;
    deleting = false;
    deleteConfirmationOpen = false;
    mutationError = "";
    archiveHref = "";
  }

  const detailsLoader = createPanelDetailsLoader<NodeDetails>(selection, {
    buildEndpoint: (id) => buildPanelEndpoint("node", id),
    onSelectionChange: resetMutationState,
    resourceLabel: "node details",
  });
  const nodeDetailsStore = detailsLoader.details;
  const isLoadingDetailsStore = detailsLoader.isLoading;
  onDestroy(() => {
    mutationGeneration += 1;
    detailsLoader.destroy();
  });

  function mutationIsCurrent(id: string, generation: number): boolean {
    return (
      generation === mutationGeneration &&
      $selection?.type === "node" &&
      $selection.id === id
    );
  }

  async function ensureSimilarNodesComponent() {
    if (similarNodesLoadStarted) return;
    similarNodesLoadStarted = true;
    SimilarNodesComponent = (await import("./SimilarNodes.svelte")).default;
  }

  async function focusAfterRender(
    resolveTarget: () => HTMLElement | null,
  ): Promise<void> {
    await tick();
    resolveTarget()?.focus();
  }

  async function describeMutationError(
    error: unknown,
    action: "save" | "delete",
  ): Promise<string> {
    const { nodeMutationMessage } = await import("./nodeMutationMessage");
    return nodeMutationMessage(error, action);
  }

  function setTab(tab: NodeTab) {
    if (tab !== "bearbeiten") deleteConfirmationOpen = false;
    // Mutation feedback survives ordinary tab changes so a conflict cannot be
    // dismissed accidentally. A new mutation, cancellation, selection change
    // or permission loss clears it explicitly.
    activeTab = tab;
  }

  function handleKeydown(e: KeyboardEvent) {
    const currentIndex = tabs.indexOf(activeTab);
    let nextIndex = currentIndex;
    if (e.key === "ArrowRight") nextIndex = (currentIndex + 1) % tabs.length;
    else if (e.key === "ArrowLeft")
      nextIndex = (currentIndex - 1 + tabs.length) % tabs.length;
    else if (e.key === "Home") nextIndex = 0;
    else if (e.key === "End") nextIndex = tabs.length - 1;
    else return;
    e.preventDefault();
    setTab(tabs[nextIndex]);
    const buttons = (e.currentTarget as HTMLElement)
      ?.closest(".tabs")
      ?.querySelectorAll<HTMLButtonElement>('button[role="tab"]');
    const nextButton = buttons?.item(nextIndex);
    nextButton?.focus();
    if (nextButton) {
      // Labels retain a readable width. Keyboard navigation scrolls the
      // selected tab into view rather than clipping or shrinking its text.
      void tick().then(() =>
        nextButton.scrollIntoView({ inline: "nearest", block: "nearest" }),
      );
    }
  }

  function beginEdit() {
    const fallback = $selection?.data;
    const location = nodeDetails
      ? nodeDetails.location
      : typeof fallback?.lat === "number" && typeof fallback?.lon === "number"
        ? { lat: fallback.lat, lon: fallback.lon }
        : undefined;
    formTitle = nodeDetails?.title || fallback?.title || "";
    formKind = nodeDetails?.kind || fallback?.kind || "";
    formSummary = nodeDetails?.summary || fallback?.summary || "";
    formInfo = nodeDetails?.info || fallback?.info || "";
    formAddress = nodeDetails?.address || "";
    originalTime = nodeDetails?.event_time;
    from = localMinute(originalTime?.start);
    until = localMinute(originalTime?.end);
    formLat = location ? String(location.lat) : "";
    formLon = location ? String(location.lon) : "";
    const splitTags = splitKnottingTags(
      nodeDetails?.tags || fallback?.tags || [],
    );
    formTopics = splitTags.topics;
    formKeywords = splitTags.keywords.join(", ");
    mutationError = "";
    conflictNode = null;
    editing = true;
    void focusAfterRender(() => titleInput);
  }

  function cancelEdit() {
    editing = false;
    mutationError = "";
    conflictNode = null;
    void focusAfterRender(() => editTab);
  }

  function applyNodeSnapshot(node: NodeDetails) {
    // PUT and conflict snapshots omit an empty event_time. A shallow merge
    // alone would resurrect a removed time the next time we edit the node.
    const next = { ...(nodeDetails ?? {}), ...node };
    if (!node.event_time) delete next.event_time;
    detailsLoader.setDetails(next);
  }

  async function saveNode() {
    const id = $selection?.type === "node" ? $selection.id : undefined;
    const location = parseOptionalNodeLocation(formLat, formLon);
    if (!id || saving || deleting || (nodeDetails && nodeDetails.id !== id))
      return;
    const generation = mutationGeneration;
    const revision = nodeDetails?.updated_at;
    if (!formTitle.trim() || !isNodeKind(formKind)) {
      mutationError = "Titel und eine gültige Knotenart werden benötigt.";
      return;
    }
    if (formKind === "event" && timing.error) return;
    if (location === undefined) {
      mutationError = "Bitte beide Koordinaten angeben oder beide leer lassen.";
      return;
    }

    saving = true;
    mutationError = "";
    try {
      const updatedNode = await replaceNode(
        id,
        {
          title: formTitle.trim(),
          kind: formKind.trim(),
          ...(formKind === "event" && (timing.time || originalTime)
            ? { event_time: timing.time }
            : {}),
          address: formAddress.trim() || null,
          location,
          summary: formSummary.trim() || undefined,
          info: formInfo.trim() || undefined,
          tags: combineKnottingTags(formTopics, formKeywords.split(",")),
        },
        revision,
      );
      // The canonical map still needs the update, but another selection must
      // never inherit this operation's result or form state.
      dispatch("domainChanged", {
        kind: "node",
        id,
        action: "updated",
        node: updatedNode,
      });
      if (!mutationIsCurrent(id, generation)) return;
      applyNodeSnapshot(updatedNode);
      conflictNode = null;
      editing = false;
      activeTab = "uebersicht";
      void focusAfterRender(() =>
        mutationIsCurrent(id, generation) ? overviewTab : null,
      );
    } catch (error) {
      if (!mutationIsCurrent(id, generation)) return;
      if (
        error instanceof ApiRequestError &&
        error.status === 412 &&
        error.body
      ) {
        const currentNode = error.body as NodeDetails;
        mutationError =
          "Der Knoten wurde in der Zwischenzeit geändert. Dein Entwurf bleibt erhalten. Vergleiche ihn mit dem aktuellen Stand und speichere anschließend erneut.";
        conflictNode = currentNode;
        applyNodeSnapshot(currentNode);
      } else {
        const message = await describeMutationError(error, "save");
        if (mutationIsCurrent(id, generation)) mutationError = message;
      }
    } finally {
      if (mutationIsCurrent(id, generation)) saving = false;
    }
  }

  function requestNodeRemoval() {
    if (deleting) return;
    mutationError = "";
    deleteConfirmationOpen = true;
    void focusAfterRender(() => deleteCancelButton);
  }

  function cancelNodeRemoval() {
    if (deleting) return;
    deleteConfirmationOpen = false;
    void focusAfterRender(() => deleteTriggerButton);
  }

  function handleDeleteConfirmationKeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || deleting) return;
    event.preventDefault();
    event.stopPropagation();
    cancelNodeRemoval();
  }

  async function removeNode() {
    const id = $selection?.type === "node" ? $selection.id : undefined;
    if (!id || deleting || saving || (nodeDetails && nodeDetails.id !== id))
      return;
    const generation = mutationGeneration;
    const revision = nodeDetails?.updated_at;

    deleting = true;
    mutationError = "";
    try {
      const { deleteNode } = await import("$lib/api/nodeDelete");
      const receipt = await deleteNode(id, revision);
      if (!mutationIsCurrent(id, generation)) {
        // A successful removal is authoritative for the node, even if its
        // original form generation is stale. Never close an unrelated panel.
        if ($selection?.type === "node" && $selection.id === id) {
          leaveToNavigation();
        }
        await invalidate("weltgewebe:domain-data");
        return;
      }
      let action: "deleted" | "archived" = "deleted";
      if (receipt.conversation.effect === "archived") {
        archiveHref = `/archive?id=${encodeURIComponent(receipt.conversation.archive_id)}`;
        action = "archived";
      }
      dispatch("domainChanged", { kind: "node", id, action, receipt });
    } catch (error) {
      if (!mutationIsCurrent(id, generation)) return;
      if (
        error instanceof ApiRequestError &&
        error.status === 412 &&
        error.body
      ) {
        mutationError =
          "Der Knoten wurde in der Zwischenzeit geändert und konnte nicht gelöscht werden. Die Ansicht zeigt nun den aktuellen Stand.";
        applyNodeSnapshot(error.body as NodeDetails);
      } else {
        const message = await describeMutationError(error, "delete");
        if (mutationIsCurrent(id, generation)) mutationError = message;
      }
    } finally {
      if (mutationIsCurrent(id, generation)) {
        deleting = false;
        deleteConfirmationOpen = false;
        void focusAfterRender(() =>
          mutationIsCurrent(id, generation) ? deleteTriggerButton : null,
        );
      }
    }
  }
  let nodeDetails = $derived.by(() => $nodeDetailsStore);
  let isLoadingDetails = $derived.by(() => $isLoadingDetailsStore);
  let summary = $derived.by(
    () => nodeDetails?.summary || $selection?.data?.summary,
  );
  let kind = $derived.by(() =>
    nodeKindLabel(nodeDetails?.kind || $selection?.data?.kind),
  );
  let nodeCreator = $derived.by(
    () =>
      nodeDetails?.created_by_account_id ||
      ($selection?.data?.created_by_account_id as string | undefined),
  );
  let currentCreatorTitle = $derived.by(
    () => nodeDetails?.created_by_account_current_title || "",
  );
  let timelineEvents = $derived.by(() => nodeDetails?.history || []);
  let visibleTagSplit = $derived.by(() =>
    splitKnottingTags(nodeDetails?.tags || $selection?.data?.tags || []),
  );
  let address = $derived.by(() => nodeDetails?.address || "");
  let createdAt = $derived.by(
    () => nodeDetails?.created_at || $selection?.data?.created_at,
  );
  let canMutate = $derived.by(
    () =>
      $authStore.authenticated &&
      ($authStore.role === "weber" ||
        $authStore.role === "admin" ||
        (!!nodeCreator && nodeCreator === $authStore.account_id)),
  );
  let tabs: NodeTab[] = $derived(
    canMutate
      ? ["uebersicht", "gespraech", "verlauf", "antraege", "bearbeiten"]
      : ["uebersicht", "gespraech", "verlauf", "antraege"],
  );
  $effect.pre(() => {
    if (!canMutate) {
      const shouldRestoreFocus = activeTab === "bearbeiten" || editing;
      if (activeTab === "bearbeiten") activeTab = "uebersicht";
      if (editing) editing = false;
      mutationError = "";
      conflictNode = null;
      if (shouldRestoreFocus) void focusAfterRender(() => overviewTab);
    }
  });
  let conflictTagSplit = $derived.by(() =>
    splitKnottingTags(conflictNode?.tags || []),
  );
  $effect.pre(() => {
    if ($selection?.type === "node" && !similarNodesLoadStarted) {
      void ensureSimilarNodesComponent();
    }
  });
</script>

<div class="fp node-mode" class:editing>
  {#if archiveHref}
    <a class="fp-link" href={archiveHref} aria-live="polite"
      >Knoten entfernt: Archiv öffnen</a
    >
  {:else}
    <div class="fp-identity">
      <PanelEmblem
        kind="node"
        tags={nodeDetails?.tags || $selection?.data?.tags || []}
        nodeKind={nodeDetails?.kind || $selection?.data?.kind}
      />
      <div>
        <h3 class="fp-title">
          {nodeDetails?.title || $selection?.data?.title || $selection?.id}
        </h3>
        <p class="fp-meta">{kind}</p>
      </div>
    </div>
    {#if !editing && nodeDetails?.kind === "event"}
      <p
        class="when"
        class:past={!nodeDetails.event_time ||
          eventPhase(nodeDetails.event_time, $minuteClock) === "past"}
      >
        {eventLabel(nodeDetails.event_time, $minuteClock)}
      </p>
    {/if}
    {#if summary}<p class="fp-lead node-summary">{summary}</p>{/if}
    <div
      class="fp-compact fp-note"
      data-testid="node-compact-summary"
      role="region"
      aria-label="Knotenübersicht"
    >
      {address || (createdAt ? `Geknüpft am ${formatDate(createdAt)}` : kind)}
    </div>

    {#if editing}
      <form
        class="fp-form fp-full"
        onsubmit={(event) => {
          event.preventDefault();
          void saveNode();
        }}
      >
        <label class="fp-field">
          Titel
          <input
            class="fp-control"
            bind:this={titleInput}
            bind:value={formTitle}
            maxlength="200"
            required
          />
        </label>
        <label class="fp-field">
          Knotenart
          <select class="fp-control" bind:value={formKind} required>
            <option value="" disabled>Art auswählen</option>
            {#each NODE_KIND_OPTIONS as option}
              <option value={option.id}>{option.label}</option>
            {/each}
          </select>
        </label>
        {#if formKind === "event"}
          <EventTimeFields
            bind:from
            bind:until
            error={timing.error}
            disabled={saving}
          />
        {:else if originalTime}
          <p class="fp-hint">
            Beim Wechsel der Knotenart wird der Termin entfernt.
          </p>
        {/if}
        <label class="fp-field">
          Kurzbeschreibung
          <textarea
            class="fp-control"
            bind:value={formSummary}
            maxlength="500"
            rows="3"></textarea>
        </label>
        <label class="fp-field">
          Ausführliche Information
          <textarea
            class="fp-control"
            bind:value={formInfo}
            maxlength="20000"
            rows="6"></textarea>
        </label>
        <label class="fp-field">
          Adresse
          <input class="fp-control" bind:value={formAddress} maxlength="500" />
        </label>
        <div class="coordinates">
          <label class="fp-field">
            Breitengrad
            <input
              class="fp-control"
              bind:value={formLat}
              inputmode="decimal"
            />
          </label>
          <label class="fp-field">
            Längengrad
            <input
              class="fp-control"
              bind:value={formLon}
              inputmode="decimal"
            />
          </label>
          <p class="fp-hint">Ohne Kartenort: beide Koordinaten leer lassen.</p>
        </div>
        <KnottingTopicsSelector
          id="edit-knot-topics"
          bind:value={formTopics}
          disabled={saving}
        />
        <label class="fp-field">
          Weitere Schlagwörter, durch Kommas getrennt
          <input class="fp-control" bind:value={formKeywords} />
        </label>

        {#if mutationError}<p class="fp-error" role="alert">
            {mutationError}
          </p>{/if}
        {#if conflictNode}
          <section class="conflict" aria-label="Aktueller Serverstand">
            <h4 class="fp-heading">Aktueller Stand in commonThing</h4>
            <dl class="fp-facts">
              <div>
                <dt>Titel</dt>
                <dd>{conflictNode.title}</dd>
              </div>
              <div>
                <dt>Knotenart</dt>
                <dd>{nodeKindLabel(conflictNode.kind)}</dd>
              </div>
              {#if conflictNode.kind === "event"}<div>
                  <dt>Termin</dt>
                  <dd>{eventLabel(conflictNode.event_time, $minuteClock)}</dd>
                </div>{/if}
              {#if conflictNode.summary}<div>
                  <dt>Kurzbeschreibung</dt>
                  <dd>{conflictNode.summary}</dd>
                </div>{/if}
              {#if conflictNode.info}<div>
                  <dt>Information</dt>
                  <dd>{conflictNode.info}</dd>
                </div>{/if}
              {#if conflictNode.address}<div>
                  <dt>Adresse</dt>
                  <dd>{conflictNode.address}</dd>
                </div>{/if}
              {#if conflictTagSplit.topics.length}<div>
                  <dt>Themen</dt>
                  <dd>{conflictTagSplit.topics.join(", ")}</dd>
                </div>{/if}
              {#if conflictTagSplit.keywords.length}<div>
                  <dt>Schlagwörter</dt>
                  <dd>{conflictTagSplit.keywords.join(", ")}</dd>
                </div>{/if}
            </dl>
          </section>
        {/if}
        <div class="fp-actions">
          <button
            type="button"
            class="fp-button"
            onclick={cancelEdit}
            disabled={saving}>Abbrechen</button
          >
          <button type="submit" class="fp-button primary" disabled={saving}
            >{saving ? "Speichert…" : "Änderungen speichern"}</button
          >
        </div>
      </form>
    {:else}
      <div class="tabs fp-full" role="tablist" aria-label="Knoten-Tabs">
        <button
          class:active={activeTab === "uebersicht"}
          onclick={() => setTab("uebersicht")}
          onkeydown={handleKeydown}
          role="tab"
          aria-selected={activeTab === "uebersicht"}
          aria-controls="panel-uebersicht"
          id="tab-uebersicht"
          bind:this={overviewTab}
          tabindex={activeTab === "uebersicht" ? 0 : -1}>Übersicht</button
        >
        <button
          class:active={activeTab === "gespraech"}
          onclick={() => setTab("gespraech")}
          onkeydown={handleKeydown}
          role="tab"
          aria-selected={activeTab === "gespraech"}
          aria-controls="panel-gespraech"
          id="tab-gespraech"
          tabindex={activeTab === "gespraech" ? 0 : -1}>Gespräch</button
        >
        <button
          class:active={activeTab === "verlauf"}
          onclick={() => setTab("verlauf")}
          onkeydown={handleKeydown}
          role="tab"
          aria-selected={activeTab === "verlauf"}
          aria-controls="panel-verlauf"
          id="tab-verlauf"
          tabindex={activeTab === "verlauf" ? 0 : -1}>Verlauf</button
        >
        <button
          class:active={activeTab === "antraege"}
          onclick={() => setTab("antraege")}
          onkeydown={handleKeydown}
          role="tab"
          aria-selected={activeTab === "antraege"}
          aria-controls="panel-antraege"
          id="tab-antraege"
          tabindex={activeTab === "antraege" ? 0 : -1}>Anträge</button
        >
        {#if canMutate}
          <button
            class="edit-tab"
            class:active={activeTab === "bearbeiten"}
            onclick={() => setTab("bearbeiten")}
            onkeydown={handleKeydown}
            role="tab"
            aria-selected={activeTab === "bearbeiten"}
            aria-controls="panel-bearbeiten"
            aria-label="Bearbeiten"
            title="Bearbeiten"
            id="tab-bearbeiten"
            bind:this={editTab}
            tabindex={activeTab === "bearbeiten" ? 0 : -1}
          >
            <svg viewBox="0 0 20 20" aria-hidden="true">
              <path d="M4 16l.8-3.4L13.4 4l2.6 2.6-8.6 8.6zM11.7 5.7l2.6 2.6" />
            </svg>
          </button>
        {/if}
      </div>

      <div class="fp-full">
        <div
          class="fp-stack"
          id="panel-uebersicht"
          role="tabpanel"
          aria-labelledby="tab-uebersicht"
          tabindex={activeTab === "uebersicht" ? 0 : -1}
          hidden={activeTab !== "uebersicht"}
        >
          {#if activeTab === "uebersicht"}
            {#if isLoadingDetails}<p class="fp-note">Lade Details…</p>
            {:else}
              {#if nodeDetails?.info}<p class="long-info">
                  {nodeDetails.info}
                </p>{/if}
              {#if visibleTagSplit.topics.length}
                <ul class="fp-chips" aria-label="Themen">
                  {#each visibleTagSplit.topics as topic (topic)}<li>
                      <i
                        style:--chip-color={weaveTopicColor(
                          knottingTopicTag(topic),
                        )}
                        aria-hidden="true"
                      ></i>{topic}
                    </li>{/each}
                </ul>
              {/if}
              {#if visibleTagSplit.keywords.length}
                <ul class="fp-chips quiet" aria-label="Schlagwörter">
                  {#each visibleTagSplit.keywords as keyword (keyword)}<li>
                      {keyword}
                    </li>{/each}
                </ul>
              {/if}
              {#if address || createdAt}
                <dl class="fp-facts">
                  {#if address}<div>
                      <dt>Adresse</dt>
                      <dd>{address}</dd>
                    </div>{/if}
                  {#if createdAt}<div>
                      <dt>Geknüpft</dt>
                      <dd>{formatDate(createdAt)}</dd>
                    </div>{/if}
                </dl>
              {/if}
              {#if nodeDetails?.participants?.length}
                <section class="fp-section" aria-labelledby="node-people">
                  <h4 id="node-people">Beteiligte</h4>
                  <ul class="fp-rows">
                    {#each nodeDetails.participants as participant}<li>
                        <button
                          type="button"
                          class="fp-row"
                          onclick={() =>
                            dispatch("selectRelated", {
                              type: "garnrolle",
                              id: participant.account_id,
                            })}
                          ><span
                            >{participant.account_title ||
                              participant.account_id}</span
                          ></button
                        >
                      </li>{/each}
                  </ul>
                </section>
              {/if}
              {@render threads?.()}
              {#if SimilarNodesComponent}
                <SimilarNodesComponent
                  sourceId={nodeDetails?.id || $selection?.id || ""}
                  title={nodeDetails?.title || $selection?.data?.title}
                  kind={nodeDetails?.kind || $selection?.data?.kind}
                  summary={nodeDetails?.summary || $selection?.data?.summary}
                  info={nodeDetails?.info || $selection?.data?.info}
                  tags={nodeDetails?.tags || $selection?.data?.tags}
                  on:select={(event) => dispatch("selectRelated", event.detail)}
                />
              {/if}
            {/if}
          {/if}
        </div>

        <div
          id="panel-gespraech"
          role="tabpanel"
          aria-labelledby="tab-gespraech"
          tabindex={activeTab === "gespraech" ? 0 : -1}
          hidden={activeTab !== "gespraech"}
        >
          {#if activeTab === "gespraech"}
            {#key nodeDetails?.id || $selection?.id || ""}
              <ConversationPreview
                nodeId={nodeDetails?.id || $selection?.id || ""}
                publicNodeTitle={nodeDetails?.search_visibility === "public"
                  ? nodeDetails.title
                  : undefined}
                heading="Gespräch zu diesem Eintrag"
                headingHidden
              />
            {/key}
          {/if}
        </div>

        <div
          id="panel-verlauf"
          role="tabpanel"
          aria-labelledby="tab-verlauf"
          tabindex={activeTab === "verlauf" ? 0 : -1}
          hidden={activeTab !== "verlauf"}
        >
          {#if activeTab === "verlauf"}
            {#if isLoadingDetails}<p class="fp-note">Lade Verlauf…</p>
            {:else if timelineEvents.length}<ul class="timeline">
                {#each timelineEvents as event}<li>
                    <span class="date">{formatDate(event.date)}</span><span
                      class="event">{event.event}</span
                    >
                    {#if event.kind === "created" && currentCreatorTitle && nodeCreator}<span
                        class="creator"
                      >
                        <span>Urheber:</span>
                        <button
                          type="button"
                          class="fp-link"
                          aria-label={`Garnrolle ${currentCreatorTitle} öffnen`}
                          onclick={() =>
                            dispatch("selectRelated", {
                              type: "garnrolle",
                              id: nodeCreator,
                              title: currentCreatorTitle,
                            })}>{currentCreatorTitle}</button
                        >
                      </span>{/if}
                  </li>{/each}
              </ul>
            {:else}<p class="fp-note">Noch kein Verlauf.</p>{/if}
          {/if}
        </div>

        <div
          id="panel-antraege"
          role="tabpanel"
          aria-labelledby="tab-antraege"
          tabindex={activeTab === "antraege" ? 0 : -1}
          hidden={activeTab !== "antraege"}
        >
          {#if activeTab === "antraege"}
            {#if nodeDetails?.search_visibility === "public" && nodeDetails.id === $selection?.id}
              {#key nodeDetails.id}
                <NodeGovernance nodeId={nodeDetails.id} />
              {/key}
            {:else if isLoadingDetails}
              <p class="fp-note" role="status">Lade Details…</p>
            {:else}
              <p class="fp-note">
                Sachanträge können sich nur auf öffentliche Einträge beziehen.
              </p>
            {/if}
          {/if}
        </div>

        {#if canMutate}
          <div
            class="fp-stack"
            id="panel-bearbeiten"
            role="tabpanel"
            aria-labelledby="tab-bearbeiten"
            tabindex={activeTab === "bearbeiten" ? 0 : -1}
            hidden={activeTab !== "bearbeiten"}
          >
            {#if activeTab === "bearbeiten"}
              {#if mutationError}<p class="fp-error" role="alert">
                  {mutationError}
                </p>{/if}
              <button
                type="button"
                class="fp-button primary"
                onclick={beginEdit}>Angaben ändern</button
              >
              {#if nodeDetails?.created_by_account_id && nodeDetails.created_by_account_id === $authStore.account_id}
                {#key nodeDetails.id}
                  <NodeAudienceControls
                    nodeId={nodeDetails.id}
                    onChanged={(id, isPublic) => {
                      if (nodeDetails?.id !== id) return;
                      detailsLoader.setDetails({
                        ...nodeDetails,
                        search_visibility: isPublic ? "public" : "private",
                      });
                      dispatch("domainChanged", {
                        kind: "node",
                        id,
                        action: "visibility_changed",
                      });
                    }}
                  />
                {/key}
              {/if}
              <div class="fp-section">
                {#if deleteConfirmationOpen}
                  <div class="delete-confirmation" aria-live="polite">
                    <p><strong>Knoten wirklich entfernen?</strong></p>
                    <p>
                      Alle verbundenen Fäden werden entfernt. Bestehende
                      Gesprächsbeiträge bleiben als schreibgeschütztes Archiv
                      erhalten.
                    </p>
                    <div class="fp-actions">
                      <button
                        type="button"
                        class="fp-button"
                        bind:this={deleteCancelButton}
                        onclick={cancelNodeRemoval}
                        onkeydown={handleDeleteConfirmationKeydown}
                        disabled={deleting}>Abbrechen</button
                      >
                      <button
                        type="button"
                        class="fp-button danger solid"
                        onclick={removeNode}
                        onkeydown={handleDeleteConfirmationKeydown}
                        disabled={deleting}
                        >{deleting
                          ? "Wird entfernt…"
                          : "Jetzt entfernen"}</button
                      >
                    </div>
                  </div>
                {:else}
                  <button
                    type="button"
                    class="fp-button danger start"
                    bind:this={deleteTriggerButton}
                    onclick={requestNodeRemoval}
                    disabled={deleting}>Aus dem Gewebe entfernen</button
                  >
                {/if}
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  {/if}
</div>

<style>
  .node-mode.editing .node-summary {
    display: none;
  }
  [hidden] {
    display: none;
  }
  .when {
    font-weight: 650;
  }
  .when.past {
    color: var(--muted);
    font-weight: 400;
  }
  .long-info {
    line-height: 1.55;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .tabs .edit-tab {
    flex: 0 0 44px;
    display: grid;
    place-items: center;
  }
  .edit-tab svg {
    width: 18px;
    height: 18px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .creator {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.35rem;
    color: var(--muted);
    font-size: 0.9rem;
  }
  .creator button {
    min-width: 44px;
    max-width: 100%;
    padding: 0;
    border: 0;
    background: transparent;
    overflow-wrap: anywhere;
    text-align: left;
    cursor: pointer;
  }
  .coordinates {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.4rem 0.75rem;
  }
  .coordinates p {
    grid-column: 1 / -1;
  }
  .conflict,
  .delete-confirmation {
    display: grid;
    gap: 0.75rem;
    padding: 1rem;
    border: 1px solid color-mix(in srgb, var(--danger) 40%, transparent);
    border-radius: var(--radius);
  }
  .conflict dd {
    white-space: pre-wrap;
  }
</style>
