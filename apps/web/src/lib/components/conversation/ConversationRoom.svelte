<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import { goto } from "$app/navigation";
  import { authStore } from "$lib/auth/store";
  import { invalidateAccountAttention } from "$lib/accountAttention";
  import SiteMenu from "$lib/components/SiteMenu.svelte";
  import { backToPrevious, navigateSiteLink } from "$lib/stores/siteNavigation";
  import {
    conversationHref,
    removeEmptyConversation,
    updateConversation,
    type NodeReference,
  } from "$lib/api/conversations";
  import { readDraft } from "$lib/api/conversationDrafts";
  import {
    compareApiTimestamps,
    createConversationMessage,
    getConversation,
    listConversationMessages,
    listMessageChanges,
    NodeConversationApiError,
    tombstoneConversationMessage,
    updateConversationMessage,
    type AspectCounts,
    type ConversationAspect,
    type ConversationMessage,
    type MessagePage,
    type PublicConversation,
    type TitleChange,
  } from "$lib/api/nodeConversation";
  import {
    remainingLabel,
    getProposal,
    listProposals,
    proposalStatusLabel,
    proposalTitle,
    type Proposal,
    type ProposalDetail,
  } from "$lib/api/governance";
  import { dayKey, formatDay, formatRecent } from "$lib/utils/conversationTime";
  import {
    applyMessageChanges,
    hasAspect,
    mergeMessages,
  } from "$lib/utils/conversationMessages";
  import NodePicker from "./NodePicker.svelte";
  import ProposeDialog from "./ProposeDialog.svelte";
  import RoomComposer, { type Contribution } from "./RoomComposer.svelte";
  import RoomMessage from "./RoomMessage.svelte";

  interface Props {
    conversationId: string;
    /** A contribution that a link points to. */
    messageId?: string | null;
  }

  let { conversationId, messageId = null }: Props = $props();

  const POLL_INTERVAL_MS = 5_000;
  // State and proposals change far less often than a conversation grows.
  const CONTEXT_INTERVAL_MS = 30_000;
  // Contributions of one author within this span read as one passage.
  const PASSAGE_MS = 10 * 60_000;
  const ASPECTS: [ConversationAspect, string][] = [
    ["frage", "Fragen"],
    ["quelle", "Quellen"],
    ["einwand", "Einwände"],
  ];

  let conversation = $state<PublicConversation | null>(null);
  // The decision this conversation belongs to, if there is one.
  let proposal = $state<ProposalDetail | null>(null);
  let contextAskedAt = 0;
  // What this conversation led to.
  let proposals = $state<Proposal[]>([]);
  let proposalsOpen = $state(false);
  let proposing = $state<{ message: ConversationMessage | null } | null>(null);
  let proposingSource: HTMLElement | null = null;
  let messages: ConversationMessage[] = $state([]);
  // Kept apart from the messages, which a chosen area narrows down.
  let removedIds = $state<string[]>([]);
  let olderCursor: string | null = $state(null);
  // The oldest contribution read so far; null once there is nothing before it.
  let loadedFrom: ConversationMessage | null = null;
  // Where the next question for changes continues; empty before the first page.
  let changeCursor = "";
  let aspect = $state<ConversationAspect | null>(null);
  let aspects = $state<AspectCounts>({ frage: 0, quelle: 0, einwand: 0 });
  let loading = $state(true);
  let loadingOlder = $state(false);
  let missing = $state(false);
  let loadError = $state("");
  let composer: RoomComposer | undefined = $state();
  let drafted = $state(false);
  let mutationError = $state("");
  let busyId = $state("");
  let removalCandidate = $state<ConversationMessage | null>(null);
  let removalDialog: HTMLDialogElement | undefined = $state();
  let removalSource: HTMLElement | null = null;
  let detailsOpen = $state(false);
  let renaming = $state(false);
  let titleDraft = $state("");
  let nodeDraft = $state<NodeReference | null>(null);
  let savingDetails = $state(false);
  let detailsNotice = $state("");
  let unseen = $state(false);
  let openedLink = false;
  let pollTimer: ReturnType<typeof setTimeout> | undefined;
  let controller: AbortController | undefined;
  let generation = 0;
  // Older pages belong to the view they were asked for, not to a later one.
  let view = 0;
  let left = false;

  let title = $derived(conversation?.title ?? "Gespräch");
  let archived = $derived(conversation?.lifecycle_state === "archived");
  // visibility describes the conversation, not the current audience of its node.
  let restricted = $derived(
    conversation?.conversation_type === "node" &&
      !archived &&
      conversation.node_access !== "public",
  );
  let nodeReadOnly = $derived(
    restricted && conversation?.node_access !== "private_author",
  );
  let readOnly = $derived(
    nodeReadOnly ||
      (!!conversation && conversation.lifecycle_state !== "active"),
  );
  let accountId = $derived(
    $authStore.authenticated ? $authStore.account_id : undefined,
  );
  // A room may close while a draft waits for its author to come back.
  let unsent = $derived(
    drafted ||
      (readOnly && !!accountId && !!readDraft(accountId, conversationId)),
  );
  let place = $derived.by((): NodeReference | null => {
    if (conversation?.conversation_type === "node" && conversation.node_id)
      return { id: conversation.node_id, title };
    if (conversation?.related_node_id)
      return {
        id: conversation.related_node_id,
        title: conversation.related_node_title ?? "Eintrag",
      };
    return null;
  });
  let isAdmin = $derived(
    $authStore.authenticated && $authStore.role === "admin",
  );
  let mayPropose = $derived(
    !!conversation &&
      !restricted &&
      $authStore.authenticated &&
      ($authStore.role === "weber" || isAdmin),
  );
  let mayChangeRoom = $derived(
    conversation?.conversation_type === "standalone" &&
      $authStore.authenticated &&
      (isAdmin ||
        (!!conversation.created_by_account_id &&
          conversation.created_by_account_id === $authStore.account_id)),
  );

  interface Entry {
    message: ConversationMessage;
    day: string;
    continues: boolean;
    /** Renames between this contribution and the next one. */
    renames: TitleChange[];
  }
  /** A rename is only recorded after a contribution, so one always precedes it. */
  function renamesAfter(index: number): TitleChange[] {
    if (aspect) return [];
    const next = messages[index + 1];
    return (conversation?.title_changes ?? []).filter(
      ({ changed_at }) =>
        compareApiTimestamps(changed_at, messages[index].created_at) > 0 &&
        (!next || compareApiTimestamps(changed_at, next.created_at) <= 0),
    );
  }
  let entries = $derived(
    messages.map((message, index): Entry => {
      const previous = messages[index - 1];
      const sameDay =
        !!previous &&
        dayKey(previous.created_at) === dayKey(message.created_at);
      return {
        message,
        renames: renamesAfter(index),
        day: sameDay ? "" : formatDay(message.created_at),
        continues:
          sameDay &&
          !aspect &&
          !message.purpose &&
          !message.revised_at &&
          !message.references.length &&
          !previous.deleted_at &&
          !message.deleted_at &&
          !!message.author_account_id &&
          previous.author_account_id === message.author_account_id &&
          !renamesAfter(index - 1).length &&
          Date.parse(message.created_at) - Date.parse(previous.created_at) <
            PASSAGE_MS,
      };
    }),
  );

  // A kept draft may appear after the page that holds what it refers to.
  $effect(() => {
    const appeared = composer;
    untrack(() => appeared?.follow(messages));
  });

  function isOwn(message: ConversationMessage): boolean {
    return (
      $authStore.authenticated &&
      !!message.author_account_id &&
      message.author_account_id === $authStore.account_id
    );
  }

  function nearEnd(): boolean {
    const page = document.documentElement;
    return page.scrollHeight - window.scrollY - window.innerHeight < 160;
  }

  async function scrollToEnd() {
    await tick();
    if (left) return;
    window.scrollTo({ top: document.documentElement.scrollHeight });
    unseen = false;
  }

  function describe(cause: unknown): string {
    if (cause instanceof NodeConversationApiError) {
      switch (cause.code) {
        case "message_version_conflict":
          return "Der Beitrag wurde inzwischen geändert. Dein Entwurf bleibt erhalten.";
        case "message_deleted":
          return "Der Beitrag wurde bereits entfernt.";
        case "message_revision_limit":
          return "Dieser Beitrag hat schon 100 Fassungen. Schreibe bitte einen neuen.";
        case "reference_target_removed":
          return "Der Beitrag, auf den du dich beziehst, wurde inzwischen entfernt. Ohne den Bezug kannst du weiter veröffentlichen.";
        case "invalid_message_content":
          return "Der Beitrag muss zwischen 1 und 4.000 Zeichen enthalten.";
        case "conversation_write_busy":
          return "In diesem Gespräch wird gerade viel geschrieben. Dein Entwurf bleibt erhalten, bitte versuche es gleich noch einmal.";
        case "message_rate_limited":
          return "Zu viele neue Beiträge in kurzer Zeit. Bitte versuche es in einer Minute erneut.";
        case "conversation_archived":
          return "Das Gespräch wurde archiviert. Du kannst es weiter lesen.";
        case "conversation_closed":
          return "Über den Antrag ist inzwischen entschieden. Du kannst das Gespräch weiter lesen.";
      }
      if (cause.status === 401) return "Bitte melde dich erneut an.";
      if (cause.status === 403)
        return "Du darfst diesen Beitrag derzeit nicht verändern.";
    }
    return "Das konnte nicht gespeichert werden. Dein Entwurf bleibt erhalten.";
  }

  function beginView() {
    view += 1;
    loadingOlder = false;
  }

  function setLoaded(page: MessagePage) {
    olderCursor = page.page.next_cursor;
    loadedFrom = olderCursor ? page.items[0] : null;
  }

  async function loadLatest(request: AbortSignal) {
    const page = await listConversationMessages(
      conversationId,
      null,
      request,
      aspect,
    );
    if (request.aborted) return;
    beginView();
    messages = page.items;
    composer?.follow(page.items);
    setLoaded(page);
    changeCursor = page.change_cursor;
    aspects = page.aspects;
    loading = false;
    if (messageId && !openedLink) {
      openedLink = true;
      await jump(messageId);
    } else await scrollToEnd();
  }

  async function loadChanges(request: AbortSignal) {
    let more = true;
    while (more) {
      const changes = await listMessageChanges(
        conversationId,
        changeCursor,
        request,
      );
      if (request.aborted) return;
      const known = new Set(messages.map((message) => message.id));
      const follow = nearEnd();
      composer?.follow(changes.items);
      const removed = changes.items.filter((item) => item.deleted_at);
      removedIds.push(...removed.map((item) => item.id));
      messages = applyMessageChanges(messages, changes.items, {
        aspect,
        from: loadedFrom,
      });
      changeCursor = changes.next_since;
      aspects = changes.aspects;
      more = changes.has_more;
      if (!messages.some((message) => !known.has(message.id))) continue;
      if (follow) await scrollToEnd();
      else unseen = true;
    }
  }

  async function refresh(reloadConversation: boolean) {
    if (left) return;
    controller?.abort();
    const { signal } = (controller = new AbortController());
    try {
      const contextDue = Date.now() - contextAskedAt >= CONTEXT_INTERVAL_MS;
      if (reloadConversation || !conversation || contextDue) {
        const loaded = await getConversation(conversationId, signal);
        if (signal.aborted) return;
        if (
          loaded.conversation_type === "node" &&
          loaded.node_access !== "public" &&
          loaded.lifecycle_state === "active"
        ) {
          proposing = null;
          if (loaded.node_access !== "private_author") removalDialog?.close();
        }
        conversation = loaded;
        contextAskedAt = Date.now();
        void loadProposal(loaded.proposal_id);
        void loadProposals(signal);
      }
      if (!changeCursor) await loadLatest(signal);
      else
        await loadChanges(signal).catch((cause) => {
          if (
            !(cause instanceof NodeConversationApiError) ||
            cause.code !== "change_cursor_expired"
          )
            throw cause;
          return loadLatest(signal);
        });
      if (signal.aborted) return;
      loadError = "";
      missing = false;
    } catch (cause) {
      if (signal.aborted) return;
      if (cause instanceof NodeConversationApiError && cause.status === 404) {
        beginView();
        missing = true;
        proposing = null;
        removalDialog?.close();
        proposals = [];
        proposal = null;
        aspect = null;
        aspects = { frage: 0, quelle: 0, einwand: 0 };
        olderCursor = null;
        changeCursor = "";
        conversation = null;
        messages = [];
      } else {
        loadError =
          "Das Gespräch kann gerade nicht geladen werden. Es wird weiter versucht.";
        console.error(cause);
      }
    } finally {
      if (!signal.aborted) loading = false;
    }
  }

  /** The conversation stays usable when its proposal cannot be shown. */
  async function loadProposal(id: string | null) {
    if (!id) return;
    const asked = contextAskedAt;
    try {
      const loaded = await getProposal(id);
      if (asked === contextAskedAt) proposal = loaded;
    } catch (cause) {
      console.error(cause);
    }
  }

  async function loadProposals(request: AbortSignal) {
    try {
      const loaded = await listProposals(request, conversationId);
      if (!request.aborted && conversation) proposals = loaded;
    } catch (cause) {
      if (!request.aborted) console.error(cause);
    }
  }

  function propose(message: ConversationMessage | null, source: HTMLElement) {
    proposingSource = source;
    proposing = { message };
  }

  function proposingClosed() {
    proposing = null;
    if (proposingSource?.isConnected) proposingSource.focus();
    proposingSource = null;
  }

  async function poll(current: number, reloadConversation: boolean) {
    await refresh(reloadConversation);
    if (current !== generation || missing) return;
    pollTimer = setTimeout(() => void poll(current, false), POLL_INTERVAL_MS);
  }

  function stopPolling() {
    generation += 1;
    clearTimeout(pollTimer);
    controller?.abort();
  }

  function syncPolling() {
    stopPolling();
    if (document.visibilityState === "visible") void poll(generation, true);
  }

  /**
   * Reads what is new right now, also after a write. The answer to a write is
   * not shown itself: it may arrive after a later change that was already read,
   * and would then bring back what someone removed.
   */
  async function catchUp(reloadConversation = false) {
    stopPolling();
    const current = generation;
    await refresh(reloadConversation);
    if (
      current === generation &&
      !left &&
      !missing &&
      document.visibilityState === "visible"
    )
      pollTimer = setTimeout(() => void poll(current, false), POLL_INTERVAL_MS);
  }

  /** What was open a moment ago may be changed, decided or archived by now. */
  async function followFailure(cause: unknown) {
    if (!(cause instanceof NodeConversationApiError)) return;
    const closed =
      cause.code === "conversation_closed" ||
      cause.code === "conversation_archived";
    if (cause.status === 404) await catchUp(true);
    else if (closed || cause.current) await catchUp(closed);
  }

  /** Narrows the room to one kind of contribution, or opens it fully again. */
  async function show(next: ConversationAspect | null) {
    if (aspect === next) return;
    aspect = next;
    beginView();
    messages = [];
    olderCursor = null;
    changeCursor = "";
    unseen = false;
    loading = true;
    await catchUp();
  }

  async function fetchOlder(keepPosition = false) {
    const requested = view;
    let page: MessagePage;
    let known: string;
    do {
      known = changeCursor;
      page = await listConversationMessages(
        conversationId,
        olderCursor,
        undefined,
        aspect,
      );
      if (left || requested !== view) return;
      // A change taken in meanwhile may be missing in this page and would not
      // be reported again, for example the removal of a quoted contribution.
    } while (known !== changeCursor);
    const fromEnd = document.documentElement.scrollHeight - window.scrollY;
    messages = mergeMessages(messages, page.items);
    setLoaded(page);
    if (!keepPosition) return;
    await tick();
    window.scrollTo({ top: document.documentElement.scrollHeight - fromEnd });
  }

  async function loadOlder() {
    if (!olderCursor || loadingOlder) return;
    const requested = view;
    loadingOlder = true;
    try {
      await fetchOlder(true);
    } catch (cause) {
      if (requested !== view) return;
      loadError = "Ältere Beiträge können gerade nicht geladen werden.";
      console.error(cause);
    } finally {
      if (requested === view) loadingOlder = false;
    }
  }

  async function jump(target: string) {
    const isLoaded = () => messages.some((message) => message.id === target);
    if (!isLoaded()) {
      await show(null);
      const requested = view;
      loadingOlder = true;
      try {
        while (!left && requested === view && !isLoaded() && olderCursor)
          await fetchOlder();
      } catch (cause) {
        console.error(cause);
      } finally {
        if (requested === view) loadingOlder = false;
      }
    }
    await tick();
    const entry = document.getElementById(`beitrag-${target}`);
    entry?.scrollIntoView({ block: "center" });
    entry?.focus({ preventScroll: true });
  }

  async function post(
    { content, ...options }: Contribution,
    key: string,
  ): Promise<boolean> {
    mutationError = "";
    try {
      const message = await createConversationMessage(
        conversationId,
        content,
        key,
        options,
      );
      if (aspect && !hasAspect(message, aspect)) await show(null);
      else await catchUp();
      await scrollToEnd();
      if (conversation?.proposal_id) invalidateAccountAttention();
      return true;
    } catch (cause) {
      mutationError = describe(cause);
      await followFailure(cause);
      return false;
    }
  }

  async function change(
    message: ConversationMessage,
    run: () => Promise<unknown>,
  ): Promise<boolean> {
    if (busyId) return false;
    busyId = message.id;
    mutationError = "";
    try {
      await run();
      await catchUp();
      return true;
    } catch (cause) {
      mutationError = describe(cause);
      await followFailure(cause);
      return false;
    } finally {
      busyId = "";
    }
  }

  async function askRemoval(message: ConversationMessage, source: HTMLElement) {
    removalSource = source;
    removalCandidate = message;
    await tick();
    removalDialog?.showModal();
  }

  function removalClosed() {
    removalCandidate = null;
    if (removalSource?.isConnected) removalSource.focus();
    removalSource = null;
  }

  async function confirmRemoval() {
    const message = removalCandidate;
    if (!message) return;
    removalDialog?.close();
    await change(message, () =>
      tombstoneConversationMessage(
        conversationId,
        message.id,
        message.updated_at,
      ),
    );
  }

  function beginRename() {
    titleDraft = title;
    nodeDraft = place;
    detailsNotice = "";
    renaming = true;
  }

  async function saveDetails() {
    if (!conversation || savingDetails || !titleDraft.trim()) return;
    const changes: { title?: string; related_node_id?: string | null } = {};
    if (titleDraft.trim() !== conversation.title)
      changes.title = titleDraft.trim();
    if ((nodeDraft?.id ?? null) !== conversation.related_node_id)
      changes.related_node_id = nodeDraft?.id ?? null;
    if (!Object.keys(changes).length) {
      renaming = false;
      return;
    }
    savingDetails = true;
    try {
      conversation = await updateConversation(conversation, changes);
      renaming = false;
      detailsNotice = "Gespeichert.";
    } catch (cause) {
      detailsNotice = describeDetails(cause);
    } finally {
      savingDetails = false;
    }
  }

  function describeDetails(cause: unknown): string {
    if (cause instanceof NodeConversationApiError) {
      if (cause.status === 412) {
        void getConversation(conversationId).then((loaded) => {
          conversation = loaded;
        });
        return "Das Gespräch wurde inzwischen geändert. Prüfe den neuen Stand und speichere erneut.";
      }
      if (cause.code === "related_node_not_found")
        return "Dieser Eintrag ist nicht öffentlich und kann nicht verbunden werden.";
      if (cause.code === "conversation_not_empty")
        return "Inzwischen hat jemand etwas geschrieben. Das Gespräch bleibt bestehen.";
    }
    return "Das konnte nicht gespeichert werden.";
  }

  async function removeRoom() {
    if (!conversation || savingDetails) return;
    savingDetails = true;
    try {
      await removeEmptyConversation(conversation);
      if (!left) await goto("/gespraeche", { replaceState: true });
    } catch (cause) {
      detailsNotice = describeDetails(cause);
    } finally {
      savingDetails = false;
    }
  }

  async function copyLink(target?: string): Promise<string> {
    const link = `${location.origin}${conversationHref(conversationId, target)}`;
    try {
      await navigator.clipboard.writeText(link);
      return "Link kopiert.";
    } catch {
      return link;
    }
  }

  onMount(() => {
    document.addEventListener("visibilitychange", syncPolling);
    syncPolling();
  });
  onDestroy(() => {
    left = true;
    stopPolling();
    document.removeEventListener("visibilitychange", syncPolling);
  });
</script>

<svelte:head>
  <title>{title} · commonThing</title>
</svelte:head>
<svelte:window
  onscroll={() => {
    if (unseen && nearEnd()) unseen = false;
  }}
/>

<div class="room" data-testid="conversation-room">
  <div class="top">
    <header class="bar">
      <button
        type="button"
        class="icon"
        aria-label="Zurück"
        onclick={() => void backToPrevious("/gespraeche")}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"
          ><path d="M15 5l-7 7 7 7" /></svg
        >
      </button>
      <h1>
        <button
          type="button"
          class="heading"
          aria-expanded={detailsOpen}
          aria-controls="room-details"
          disabled={!conversation}
          onclick={() => (detailsOpen = !detailsOpen)}
        >
          <span>{missing ? "Nicht gefunden" : title}</span>
          {#if conversation}<svg viewBox="0 0 24 24" aria-hidden="true"
              ><path d="M6 9l6 6 6-6" /></svg
            >{/if}
        </button>
      </h1>
      <SiteMenu />
    </header>

    {#if detailsOpen && conversation}
      <section id="room-details" class="details" aria-label="Über das Gespräch">
        <div class="column">
          {#if renaming}
            <form
              class="wg-stack"
              onsubmit={(event) => {
                event.preventDefault();
                void saveDetails();
              }}
            >
              <div class="wg-field">
                <label class="wg-label" for="room-title">Titel</label>
                <input
                  class="wg-control"
                  id="room-title"
                  maxlength="160"
                  required
                  bind:value={titleDraft}
                />
              </div>
              {#if messages.some((message) => !isOwn(message)) && conversation?.created_by_account_id === $authStore.account_id}
                <p class="quiet">
                  Andere haben schon geschrieben. Der bisherige Titel bleibt
                  deshalb im Gespräch sichtbar.
                </p>
              {/if}
              <NodePicker bind:value={nodeDraft} />
              <div class="wg-actions">
                <button
                  type="button"
                  class="wg-button wg-button--secondary"
                  onclick={() => (renaming = false)}>Abbrechen</button
                >
                <button
                  type="submit"
                  class="wg-button wg-button--primary"
                  disabled={savingDetails || !titleDraft.trim()}
                  >{savingDetails ? "Speichert…" : "Speichern"}</button
                >
              </div>
            </form>
          {:else}
            <p>
              {#if archived}
                Dieses Gespräch ist archiviert. Du kannst es lesen, aber nicht
                mehr darin schreiben.
              {:else if restricted}
                {#if conversation.node_access}
                  Nur wer diesen privaten Eintrag sehen darf, kann hier
                  mitlesen. Schreiben kann nur, wer ihn erstellt hat.
                {:else}
                  Das Schreibrecht für diesen Eintrag ist noch ungeklärt.
                {/if}
              {:else if readOnly}
                Über diesen Antrag ist entschieden. Das Gespräch bleibt lesbar,
                nimmt aber keine Beiträge mehr an.
              {:else}
                Alle können mitlesen. Schreiben kann jede angemeldete Garnrolle.
              {/if}
              {#if conversation.created_by_title}
                Begonnen von {conversation.created_by_title}.
              {/if}
              {#if conversation.title_moderated}
                Der Titel wurde durch die Administration geändert.
              {/if}
            </p>
            <div class="detail-actions">
              {#if place}
                {@const href = `/map?focus=node:${encodeURIComponent(place.id)}`}
                <a
                  {href}
                  onclick={(event) => void navigateSiteLink(event, href)}
                  >{conversation.conversation_type === "node"
                    ? "Auf der Karte zeigen"
                    : `${place.title} auf der Karte zeigen`}</a
                >
              {/if}
              <button
                type="button"
                onclick={() =>
                  void copyLink().then((text) => (detailsNotice = text))}
                >Link kopieren</button
              >
              {#if mayPropose}
                <button
                  type="button"
                  onclick={(event) => propose(null, event.currentTarget)}
                  >Sachantrag stellen</button
                >
              {/if}
              {#if mayChangeRoom}
                <button type="button" onclick={beginRename}
                  >Titel und Verbindung ändern</button
                >
                {#if messages.length === 0 && !loading && !loadError}
                  <button
                    type="button"
                    class="danger"
                    disabled={savingDetails}
                    onclick={removeRoom}>Leeres Gespräch entfernen</button
                  >
                {/if}
              {/if}
            </div>
          {/if}
          <p class="notice" role="status">{detailsNotice}</p>
        </div>
      </section>
    {/if}
    {#if conversation?.proposal_id}
      {@const href = `/antraege?id=${encodeURIComponent(conversation.proposal_id)}`}
      <a
        class="proposal"
        data-testid="room-proposal"
        {href}
        onclick={(event) => void navigateSiteLink(event, href)}
      >
        {#if proposal}
          <span
            ><strong>{proposalStatusLabel(proposal)}</strong>
            {#if proposal.remaining_seconds !== undefined}
              {remainingLabel(proposal.remaining_seconds)}
            {/if}</span
          >
        {/if}
        <span class="open">Zum Antrag</span>
      </a>
    {/if}
    {#if proposals.length || aspect || ASPECTS.some(([key]) => aspects[key])}
      <div class="aspects" role="group" aria-label="Ansicht des Gesprächs">
        {#if aspect || ASPECTS.some(([key]) => aspects[key])}
          <button
            type="button"
            aria-pressed={!aspect}
            onclick={() => void show(null)}>Alles</button
          >
        {/if}
        {#each ASPECTS as [key, label] (key)}
          {#if aspects[key] || aspect === key}
            <button
              type="button"
              aria-pressed={aspect === key}
              onclick={() => void show(key)}
              >{label} <span>{aspects[key]}</span></button
            >
          {/if}
        {/each}
        {#if proposals.length}
          <button
            type="button"
            aria-expanded={proposalsOpen}
            aria-controls="room-proposals"
            onclick={() => (proposalsOpen = !proposalsOpen)}
            >Anträge <span>{proposals.length}</span></button
          >
        {/if}
      </div>
    {/if}
    {#if proposalsOpen && proposals.length}
      <section
        id="room-proposals"
        class="details"
        aria-label="Anträge aus diesem Gespräch"
      >
        <ul class="column">
          {#each proposals as item (item.id)}
            {@const href = `/antraege?id=${encodeURIComponent(item.id)}`}
            <li>
              <a {href} onclick={(event) => void navigateSiteLink(event, href)}
                >{proposalTitle(item)}</a
              >
              <span
                >{proposalStatusLabel(
                  item,
                )}{#if item.remaining_seconds !== undefined}, {remainingLabel(
                    item.remaining_seconds,
                  )}{/if}</span
              >
            </li>
          {/each}
        </ul>
      </section>
    {/if}
  </div>

  <main class="stream">
    <div class="column">
      {#if missing}
        <div class="quiet">
          <p>
            Dieses Gespräch gibt es nicht, oder du darfst es mit dieser
            Garnrolle nicht sehen.
          </p>
          <a href="/gespraeche">Zu allen Gesprächen</a>
        </div>
      {:else}
        {#if loadError}<p class="error" role="alert">{loadError}</p>{/if}
        {#if loading}
          <p class="quiet" role="status">Gespräch wird geladen…</p>
        {:else if messages.length === 0 && aspect}
          <p class="quiet">Hier gibt es gerade nichts mehr.</p>
        {:else if messages.length === 0 && !loadError}
          <p class="quiet">
            Hier ist noch nichts geschrieben.{#if !readOnly}
              Ein kurzer Gedanke genügt als Anfang.{/if}
          </p>
        {/if}
        {#if olderCursor}
          <button
            type="button"
            class="wg-button wg-button--secondary older"
            disabled={loadingOlder}
            onclick={loadOlder}
            >{loadingOlder ? "Lädt…" : "Ältere Beiträge laden"}</button
          >
        {/if}
        <div
          role="log"
          aria-live="polite"
          aria-relevant="additions text"
          aria-label="Gesprächsbeiträge"
        >
          <ol>
            {#each entries as { message, day, continues, renames } (message.id)}
              {#if day}<li class="day">{day}</li>{/if}
              <li id={`beitrag-${message.id}`} tabindex="-1" class:continues>
                {#key readOnly}
                  <RoomMessage
                    {message}
                    accountId={accountId ?? null}
                    {continues}
                    own={isOwn(message)}
                    mayWrite={!readOnly}
                    mayRemove={!nodeReadOnly && (isOwn(message) || isAdmin)}
                    signedIn={$authStore.authenticated}
                    {mayPropose}
                    busy={busyId === message.id}
                    onrefer={(kind) => void composer?.refer(kind, message)}
                    onjump={(target) => void jump(target)}
                    onsave={(content) =>
                      change(message, () =>
                        updateConversationMessage(
                          conversationId,
                          message.id,
                          content,
                          message.updated_at,
                        ),
                      )}
                    onmark={(purpose) =>
                      change(message, () =>
                        updateConversationMessage(
                          conversationId,
                          message.id,
                          { purpose },
                          message.updated_at,
                        ),
                      )}
                    onpropose={(source) => propose(message, source)}
                    onremove={(source) => void askRemoval(message, source)}
                    oncopylink={() => copyLink(message.id)}
                  />
                {/key}
              </li>
              {#each renames as rename (rename.changed_at)}
                <li class="rename">
                  {#if rename.moderated}
                    Die Administration hat den Titel geändert.
                  {:else if rename.previous_title}
                    Titel geändert. Bis hierhin hieß das Gespräch „{rename.previous_title}“.
                  {:else}
                    Titel geändert.
                  {/if}
                  <time datetime={rename.changed_at}
                    >{formatRecent(rename.changed_at)}</time
                  >
                </li>
              {/each}
            {/each}
          </ol>
        </div>
      {/if}
    </div>
  </main>

  {#if conversation && (!readOnly || restricted || unsent || mutationError)}
    <footer class="composer">
      {#if unseen}
        <button
          type="button"
          class="wg-button wg-button--primary unseen"
          onclick={scrollToEnd}>Neue Beiträge ansehen</button
        >
      {/if}
      <div class="column">
        {#if mutationError}<p class="error" role="alert">
            {mutationError}
          </p>{/if}
        {#if restricted}
          <p class="join" role="status">
            {#if conversation.node_access === "private_reader"}
              Privater Eintrag · Du kannst hier nur mitlesen.
            {:else if conversation.node_access === "private_author"}
              Privater Eintrag · Nur du kannst hier schreiben.
            {:else}
              Schreibrecht unklar · Bitte lade das Gespräch neu.
            {/if}
          </p>
        {/if}
        {#if accountId && (!readOnly || unsent)}
          {#key accountId}
            <RoomComposer
              bind:this={composer}
              bind:drafted
              {accountId}
              {conversationId}
              {readOnly}
              onpost={post}
            />
          {/key}
        {:else if !readOnly}
          <p class="join">
            <a href="/login">Melde dich an</a>, um mitzuschreiben.
          </p>
        {/if}
      </div>
    </footer>
  {/if}

  {#if proposing && mayPropose}
    <ProposeDialog
      {conversationId}
      message={proposing.message}
      {removedIds}
      centerId={conversation?.webgemeindezentrum_id ??
        proposal?.webgemeindezentrum_id ??
        null}
      nodeId={conversation?.node_access === "public"
        ? (place?.id ?? null)
        : null}
      onclose={proposingClosed}
    />
  {/if}

  <dialog
    bind:this={removalDialog}
    role="alertdialog"
    aria-label="Beitrag entfernen"
    onclose={removalClosed}
  >
    <h2>Beitrag wirklich entfernen?</h2>
    <p>
      Der Beitrag wird mit allen früheren Fassungen gelöscht. An seiner Stelle
      steht dann „Beitrag entfernt.“ Das lässt sich nicht rückgängig machen.
    </p>
    <div class="wg-actions">
      <button
        type="button"
        class="wg-button wg-button--secondary"
        onclick={() => removalDialog?.close()}>Abbrechen</button
      >
      <button
        type="button"
        class="wg-button confirm"
        onclick={() => void confirmRemoval()}>Beitrag entfernen</button
      >
    </div>
  </dialog>
</div>

<style>
  .room {
    --wg-border: var(--panel-border);
    --wg-border-strong: var(--panel-border-strong);
    --wg-action: var(--accent);
    --wg-on-action: var(--bg);
    --wg-muted: var(--muted);
    display: flex;
    flex-direction: column;
    min-height: 100vh;
    min-height: 100dvh;
    background: var(--panel-solid);
    color: var(--text);
  }
  .room,
  .room :global(*) {
    box-sizing: border-box;
  }
  .column {
    width: min(44rem, 100%);
    margin-inline: auto;
    padding-inline: 1.1rem;
  }
  /* The details open below the bar, wherever the page is scrolled to. */
  .top {
    position: sticky;
    top: 0;
    z-index: 50;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.4rem max(0.6rem, env(safe-area-inset-right)) 0.4rem
      max(0.6rem, env(safe-area-inset-left));
    border-bottom: 1px solid var(--panel-border);
    background: var(--panel-solid);
  }
  .bar :global(.site-menu) {
    position: relative;
    flex: none;
  }
  h1 {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: 1.05rem;
    text-align: center;
  }
  .heading {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    max-width: 100%;
    min-height: 44px;
    padding: 0 0.6rem;
    border: 0;
    border-radius: 10px;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-weight: 700;
    cursor: pointer;
  }
  .heading span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .heading[aria-expanded="true"] span {
    padding-block: 0.4rem;
    overflow-wrap: anywhere;
    white-space: normal;
  }
  .heading:disabled {
    cursor: default;
  }
  svg {
    flex: none;
    width: 22px;
    height: 22px;
    fill: none;
    stroke: currentColor;
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-width: 2;
  }
  .heading svg {
    width: 18px;
    height: 18px;
    color: var(--muted);
  }
  .heading[aria-expanded="true"] svg {
    transform: rotate(180deg);
  }
  .icon {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 44px;
    height: 44px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  .icon:hover,
  .heading:not(:disabled):hover {
    background: var(--accent-soft);
  }
  .details {
    max-height: 65vh;
    overflow-y: auto;
    padding-block: 1.1rem;
    border-bottom: 1px solid var(--panel-border);
    background: var(--bg);
  }
  .details p {
    margin: 0;
    line-height: 1.55;
  }
  .detail-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0 1.25rem;
    margin-top: 0.4rem;
  }
  .detail-actions > * {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--accent);
    font: inherit;
    font-weight: 650;
    text-decoration: none;
    cursor: pointer;
  }
  .detail-actions > :hover {
    text-decoration: underline;
  }
  .detail-actions .danger,
  .error {
    color: var(--danger);
  }
  .proposal {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0 1rem;
    min-height: 44px;
    padding: 0.35rem 1rem;
    border-bottom: 1px solid var(--panel-border);
    background: var(--panel-solid);
    color: var(--text);
    font-size: 0.92rem;
    text-decoration: none;
  }
  .proposal .open {
    color: var(--accent);
    text-decoration: underline;
    text-underline-offset: 0.2em;
  }
  .proposal:focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: -3px;
  }
  .aspects {
    display: flex;
    justify-content: safe center;
    gap: 0.25rem;
    overflow-x: auto;
    padding-inline: 0.6rem;
    border-bottom: 1px solid var(--panel-border);
    background: var(--panel-solid);
  }
  .aspects button {
    flex: none;
    min-height: 44px;
    padding: 0 0.8rem;
    border: 0;
    border-bottom: 3px solid transparent;
    background: transparent;
    color: var(--muted);
    font: inherit;
    font-size: 0.92rem;
    cursor: pointer;
  }
  .aspects button:hover,
  .aspects [aria-expanded="true"],
  .aspects [aria-pressed="true"] {
    color: var(--text);
  }
  .aspects [aria-pressed="true"] {
    border-bottom-color: var(--accent);
    font-weight: 650;
  }
  .notice {
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .notice:empty {
    display: none;
  }
  .stream {
    flex: 1;
    padding-block: 1.25rem 2rem;
  }
  ol,
  .details ul {
    margin-block: 0;
    padding-block: 0;
    list-style: none;
  }
  ol {
    padding: 0;
  }
  .details li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 0.9rem;
    margin: 0;
  }
  .details li a {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    color: var(--accent);
    font-weight: 650;
    overflow-wrap: anywhere;
  }
  .details li span {
    color: var(--muted);
    font-size: 0.92rem;
  }
  li {
    margin-top: 1.6rem;
  }
  li.continues {
    margin-top: 0.55rem;
  }
  li:first-child {
    margin-top: 0;
  }
  /* The contribution someone jumped to. */
  li:focus {
    border-radius: 2px;
    outline: 0;
    background: var(--accent-soft);
    box-shadow: 0 0 0 0.6rem var(--accent-soft);
  }
  .rename {
    margin-top: 1.4rem;
    color: var(--muted);
    font-size: 0.85rem;
    text-align: center;
    overflow-wrap: anywhere;
  }
  .day {
    margin-top: 2.2rem;
    color: var(--muted);
    font-size: 0.85rem;
    text-align: center;
  }
  .quiet,
  .join {
    color: var(--muted);
  }
  .quiet {
    margin: 0;
    padding-block: 18vh 2rem;
    line-height: 1.6;
    text-align: center;
  }
  .quiet p {
    margin: 0 0 0.75rem;
  }
  .quiet a,
  .join a {
    color: var(--accent);
    font-weight: 650;
  }
  .older {
    display: block;
    margin: 0 auto 1.5rem;
  }
  .composer {
    position: sticky;
    bottom: 0;
    z-index: 20;
    padding-block: 0.6rem max(0.6rem, env(safe-area-inset-bottom));
    border-top: 1px solid var(--panel-border);
    background: var(--panel-solid);
  }
  .composer .error {
    margin: 0 0 0.5rem;
  }
  .join {
    margin: 0;
    padding-block: 0.6rem;
    text-align: center;
  }
  .unseen {
    position: absolute;
    bottom: calc(100% + 0.75rem);
    left: 50%;
    transform: translateX(-50%);
    width: auto;
    box-shadow: var(--shadow);
  }
  :is(
    .icon,
    .heading,
    .detail-actions > *,
    .aspects button,
    .room a
  ):focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }
  dialog {
    width: min(28rem, calc(100vw - 2rem));
    padding: 1.4rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 16px;
    background: var(--panel-solid);
    color: var(--text);
    box-shadow: var(--shadow);
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 50%);
  }
  dialog h2 {
    margin: 0 0 0.6rem;
    font-size: 1.15rem;
  }
  dialog p {
    margin: 0 0 1.2rem;
    line-height: 1.55;
  }
  .confirm {
    background: var(--danger);
    color: white;
  }
  @media (min-width: 720px) {
    .stream {
      padding-block: 2.5rem 3rem;
    }
  }
</style>
