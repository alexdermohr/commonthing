<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { goto } from "$app/navigation";
  import { authStore } from "$lib/auth/store";
  import SiteMenu from "$lib/components/SiteMenu.svelte";
  import { backToPrevious, navigateSiteLink } from "$lib/stores/siteNavigation";
  import {
    removeEmptyConversation,
    updateConversation,
    type NodeReference,
  } from "$lib/api/conversations";
  import {
    compareApiTimestamps,
    createConversationMessage,
    getConversation,
    listConversationMessages,
    NodeConversationApiError,
    tombstoneConversationMessage,
    updateConversationMessage,
    type ConversationMessage,
    type PublicConversation,
  } from "$lib/api/nodeConversation";
  import { dayKey, formatDay, formatTime } from "$lib/utils/conversationTime";
  import NodePicker from "./NodePicker.svelte";

  interface Props {
    conversationId: string;
  }

  let { conversationId }: Props = $props();

  const POLL_INTERVAL_MS = 5_000;
  // Contributions of one author within this span read as one passage.
  const PASSAGE_MS = 10 * 60_000;

  let conversation = $state<PublicConversation | null>(null);
  let messages: ConversationMessage[] = $state([]);
  let olderCursor: string | null = $state(null);
  let loadedOlder = false;
  let loading = $state(true);
  let loadingOlder = $state(false);
  let missing = $state(false);
  let loadError = $state("");
  let draft = $state("");
  let operation = { key: "", content: "" };
  let posting = $state(false);
  let mutationError = $state("");
  let editingId = $state("");
  let editDraft = $state("");
  let busyId = $state("");
  let actionsId = $state("");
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
  let pollTimer: ReturnType<typeof setTimeout> | undefined;
  let controller: AbortController | undefined;
  let generation = 0;
  let left = false;
  let mutations = 0;

  let title = $derived(conversation?.title ?? "Gespräch");
  let archived = $derived(conversation?.lifecycle_state === "archived");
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
  }
  let entries = $derived(
    messages.map((message, index): Entry => {
      const previous = messages[index - 1];
      const sameDay =
        !!previous &&
        dayKey(previous.created_at) === dayKey(message.created_at);
      return {
        message,
        day: sameDay ? "" : formatDay(message.created_at),
        continues:
          sameDay &&
          !previous.deleted_at &&
          !message.deleted_at &&
          !!message.author_account_id &&
          previous.author_account_id === message.author_account_id &&
          Date.parse(message.created_at) - Date.parse(previous.created_at) <
            PASSAGE_MS,
      };
    }),
  );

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

  function merge(incoming: ConversationMessage[]) {
    const merged = new Map(messages.map((message) => [message.id, message]));
    for (const message of incoming) {
      const current = merged.get(message.id);
      if (
        !current ||
        compareApiTimestamps(message.updated_at, current.updated_at) >= 0
      )
        merged.set(message.id, message);
    }
    messages = [...merged.values()].sort(
      (left, right) =>
        compareApiTimestamps(left.created_at, right.created_at) ||
        left.id.localeCompare(right.id),
    );
  }

  function mergeOwnChange(message: ConversationMessage) {
    mutations += 1;
    merge([message]);
  }

  function describe(cause: unknown): string {
    if (cause instanceof NodeConversationApiError) {
      switch (cause.code) {
        case "message_version_conflict":
          return "Der Beitrag wurde inzwischen geändert. Dein Entwurf bleibt erhalten.";
        case "message_deleted":
          return "Der Beitrag wurde bereits entfernt.";
        case "invalid_message_content":
          return "Der Beitrag muss zwischen 1 und 4.000 Zeichen enthalten.";
        case "message_rate_limited":
          return "Zu viele neue Beiträge in kurzer Zeit. Bitte versuche es in einer Minute erneut.";
        case "conversation_archived":
          return "Das Gespräch wurde archiviert. Du kannst es weiter lesen.";
      }
      if (cause.status === 401) return "Bitte melde dich erneut an.";
      if (cause.status === 403)
        return "Du darfst diesen Beitrag derzeit nicht verändern.";
    }
    return "Das konnte nicht gespeichert werden. Dein Entwurf bleibt erhalten.";
  }

  async function refresh(current: number, reloadConversation: boolean) {
    controller?.abort();
    const request = new AbortController();
    controller = request;
    const startedMutations = mutations;
    const isCurrent = () => !request.signal.aborted && current === generation;
    try {
      if (reloadConversation || !conversation) {
        const loaded = await getConversation(conversationId, request.signal);
        if (!isCurrent()) return;
        conversation = loaded;
      }
      const page = await listConversationMessages(
        conversationId,
        null,
        request.signal,
      );
      if (!isCurrent()) return;
      loadError = "";
      missing = false;
      // A list requested before an own change may already be outdated.
      if (mutations !== startedMutations) return;
      const first = loading;
      const known = new Set(messages.map((message) => message.id));
      const arrived = page.items.some((message) => !known.has(message.id));
      const follow = first || (arrived && nearEnd());
      merge(page.items);
      if (!loadedOlder) olderCursor = page.page.next_cursor;
      loading = false;
      if (follow) await scrollToEnd();
      else if (arrived) unseen = true;
    } catch (cause) {
      if (!isCurrent()) return;
      if (cause instanceof NodeConversationApiError && cause.status === 404) {
        missing = true;
        conversation = null;
        messages = [];
      } else {
        loadError =
          "Das Gespräch kann gerade nicht geladen werden. Es wird weiter versucht.";
        console.error(cause);
      }
    } finally {
      if (isCurrent()) loading = false;
    }
  }

  async function poll(current: number, reloadConversation: boolean) {
    await refresh(current, reloadConversation);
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

  async function loadOlder() {
    if (!olderCursor || loadingOlder) return;
    loadingOlder = true;
    const startedMutations = mutations;
    try {
      const page = await listConversationMessages(conversationId, olderCursor);
      if (left || mutations !== startedMutations) return;
      const fromEnd = document.documentElement.scrollHeight - window.scrollY;
      merge(page.items);
      olderCursor = page.page.next_cursor;
      loadedOlder = true;
      await tick();
      window.scrollTo({
        top: document.documentElement.scrollHeight - fromEnd,
      });
    } catch (cause) {
      loadError = "Ältere Beiträge können gerade nicht geladen werden.";
      console.error(cause);
    } finally {
      loadingOlder = false;
    }
  }

  async function submit() {
    const content = draft.trim();
    if (!content || posting) return;
    posting = true;
    mutationError = "";
    // The same text keeps its key, so a retry never posts twice.
    if (operation.content !== content)
      operation = { key: crypto.randomUUID(), content };
    try {
      mergeOwnChange(
        await createConversationMessage(conversationId, content, operation.key),
      );
      if (draft.trim() === content) draft = "";
      operation = { key: "", content: "" };
      await scrollToEnd();
    } catch (cause) {
      mutationError = describe(cause);
    } finally {
      posting = false;
    }
  }

  async function change(
    message: ConversationMessage,
    run: () => Promise<ConversationMessage>,
  ): Promise<boolean> {
    if (busyId) return false;
    busyId = message.id;
    mutationError = "";
    try {
      mergeOwnChange(await run());
      return true;
    } catch (cause) {
      if (cause instanceof NodeConversationApiError && cause.current)
        mergeOwnChange(cause.current);
      mutationError = describe(cause);
      return false;
    } finally {
      busyId = "";
    }
  }

  async function beginEdit(message: ConversationMessage) {
    editingId = message.id;
    editDraft = message.content ?? "";
    actionsId = "";
    mutationError = "";
    await tick();
    document.getElementById(`edit-${message.id}`)?.focus();
  }

  async function saveEdit(message: ConversationMessage) {
    const content = editDraft.trim();
    if (!content) return;
    const saved = await change(message, () =>
      updateConversationMessage(
        conversationId,
        message.id,
        content,
        message.updated_at,
      ),
    );
    if (saved) editingId = "";
  }

  async function askRemoval(message: ConversationMessage, event: MouseEvent) {
    removalSource = event.currentTarget as HTMLElement;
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
    const removed = await change(message, () =>
      tombstoneConversationMessage(
        conversationId,
        message.id,
        message.updated_at,
      ),
    );
    if (removed) actionsId = "";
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

  async function copyLink() {
    const link = `${location.origin}/gespraeche?id=${encodeURIComponent(conversationId)}`;
    try {
      await navigator.clipboard.writeText(link);
      detailsNotice = "Link kopiert.";
    } catch {
      detailsNotice = link;
    }
  }

  function composerKeydown(event: KeyboardEvent) {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      void submit();
    }
  }

  onMount(() => {
    void authStore.checkAuth();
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
                <a {href} onclick={(event) => void navigateSiteLink(event, href)}
                  >{conversation.conversation_type === "node"
                    ? "Auf der Karte zeigen"
                    : `${place.title} auf der Karte zeigen`}</a
                >
              {/if}
              <button type="button" onclick={copyLink}>Link kopieren</button>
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
        {:else if messages.length === 0 && !loadError}
          <p class="quiet">
            Hier ist noch nichts geschrieben. Ein kurzer Gedanke genügt als
            Anfang.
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
        <ol
          role="log"
          aria-live="polite"
          aria-relevant="additions text"
          aria-label="Gesprächsbeiträge"
        >
          {#each entries as { message, day, continues } (message.id)}
            <li class:continues class:deleted={message.deleted_at !== null}>
              {#if day}<p class="day">{day}</p>{/if}
              <div class="meta" class:visually-hidden={continues}>
                <strong>{message.author_title}</strong>
                <time datetime={message.created_at}
                  >{formatTime(message.created_at)}</time
                >
              </div>
              {#if message.deleted_at}
                <p class="tombstone">Beitrag entfernt.</p>
              {:else if editingId === message.id}
                <form
                  class="edit"
                  onsubmit={(event) => {
                    event.preventDefault();
                    void saveEdit(message);
                  }}
                >
                  <label class="visually-hidden" for={`edit-${message.id}`}
                    >Beitrag bearbeiten</label
                  >
                  <textarea
                    class="wg-control"
                    id={`edit-${message.id}`}
                    maxlength="4000"
                    rows="4"
                    required
                    bind:value={editDraft}
                  ></textarea>
                  <div class="wg-actions">
                    <button
                      type="button"
                      class="wg-button wg-button--secondary"
                      onclick={() => (editingId = "")}>Abbrechen</button
                    >
                    <button
                      type="submit"
                      class="wg-button wg-button--primary"
                      disabled={busyId === message.id || !editDraft.trim()}
                      >{busyId === message.id
                        ? "Speichert…"
                        : "Änderung speichern"}</button
                    >
                  </div>
                </form>
              {:else}
                <div class="passage">
                  <p class="content">{message.content}</p>
                  {#if isOwn(message) || isAdmin}
                    <button
                      type="button"
                      class="icon more"
                      aria-label={`Aktionen für Beitrag von ${message.author_title}, ${formatTime(message.created_at)}`}
                      aria-expanded={actionsId === message.id}
                      onclick={() =>
                        (actionsId =
                          actionsId === message.id ? "" : message.id)}
                    >
                      <svg viewBox="0 0 24 24" aria-hidden="true"
                        ><path d="M5 12h.01M12 12h.01M19 12h.01" /></svg
                      >
                    </button>
                  {/if}
                </div>
                {#if actionsId === message.id}
                  <div class="message-actions">
                    {#if isOwn(message) && !archived}
                      <button type="button" onclick={() => beginEdit(message)}
                        >Bearbeiten</button
                      >
                    {/if}
                    <button
                      type="button"
                      class="danger"
                      disabled={busyId === message.id}
                      onclick={(event) => void askRemoval(message, event)}
                      >{busyId === message.id
                        ? "Entfernt…"
                        : "Entfernen"}</button
                    >
                  </div>
                {/if}
              {/if}
            </li>
          {/each}
        </ol>
      {/if}
    </div>
  </main>

  {#if conversation && (!archived || mutationError)}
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
        {#if archived}
          <!-- Only the message above: an archive takes no contributions. -->
        {:else if $authStore.authenticated}
          <form
            onsubmit={(event) => {
              event.preventDefault();
              void submit();
            }}
          >
            <label class="visually-hidden" for="room-draft">Neuer Beitrag</label
            >
            <textarea
              id="room-draft"
              maxlength="4000"
              rows="1"
              placeholder="Schreibe einen Beitrag…"
              title="Mit Strg und Eingabetaste veröffentlichen"
              required
              bind:value={draft}
              onkeydown={composerKeydown}
            ></textarea>
            <button
              type="submit"
              class="icon send"
              aria-label="Beitrag veröffentlichen"
              disabled={posting || !draft.trim()}
            >
              <svg viewBox="0 0 24 24" aria-hidden="true"
                ><path d="M12 19V5M6 11l6-6 6 6" /></svg
              >
            </button>
          </form>
        {:else}
          <p class="join">
            <a href="/login">Melde dich an</a>, um mitzuschreiben.
          </p>
        {/if}
      </div>
    </footer>
  {/if}

  <dialog
    bind:this={removalDialog}
    role="alertdialog"
    aria-label="Beitrag entfernen"
    onclose={removalClosed}
  >
    <h2>Beitrag wirklich entfernen?</h2>
    <p>
      Der Inhalt wird durch „Beitrag entfernt.“ ersetzt. Das lässt sich nicht
      rückgängig machen.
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
  .detail-actions,
  .message-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0 1.25rem;
    margin-top: 0.4rem;
  }
  .detail-actions > *,
  .message-actions button {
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
  .detail-actions > :hover,
  .message-actions button:hover {
    text-decoration: underline;
  }
  .detail-actions .danger,
  .message-actions .danger,
  .error {
    color: var(--danger);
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
  ol {
    margin: 0;
    padding: 0;
    list-style: none;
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
  .day {
    margin: 0 0 1.4rem;
    color: var(--muted);
    font-size: 0.85rem;
    text-align: center;
  }
  li:not(:first-child) .day {
    margin-top: 2.2rem;
  }
  .meta {
    display: flex;
    align-items: baseline;
    gap: 0.6rem;
    margin-bottom: 0.2rem;
    font-size: 0.92rem;
  }
  time,
  .tombstone,
  .quiet,
  .join {
    color: var(--muted);
  }
  time {
    font-size: 0.85rem;
  }
  .passage {
    display: flex;
    align-items: flex-start;
    gap: 0.5rem;
  }
  .content {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: 1.06rem;
    line-height: 1.6;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .more {
    margin-block: -0.55rem;
    color: var(--muted);
  }
  .more svg {
    stroke-width: 3;
  }
  .tombstone {
    margin: 0;
    font-style: italic;
  }
  .edit {
    display: grid;
    gap: 0.6rem;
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
  .composer form {
    display: flex;
    align-items: flex-end;
    gap: 0.4rem;
    padding: 0.25rem 0.25rem 0.25rem 1rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 24px;
    background: var(--panel-solid);
  }
  .composer form:focus-within {
    outline: 3px solid var(--accent);
    outline-offset: 1px;
  }
  .composer textarea {
    flex: 1;
    min-width: 0;
    min-height: 44px;
    max-height: 38vh;
    padding: 0.65rem 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    line-height: 1.45;
    resize: none;
    field-sizing: content;
  }
  .composer textarea::placeholder {
    color: var(--muted);
  }
  .send {
    background: var(--accent);
    color: var(--bg);
  }
  .send:hover {
    background: var(--accent);
  }
  .send:disabled {
    background: var(--accent-soft);
    color: var(--muted);
    cursor: default;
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
  :is(.icon, .heading, .detail-actions > *, .message-actions button, .room
      a):focus-visible {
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
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: -1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  @media (min-width: 720px) {
    .stream {
      padding-block: 2.5rem 3rem;
    }
    /* A quiet page: actions appear where the pointer or focus is. */
    @media (hover: hover) {
      .more {
        opacity: 0;
      }
      li:is(:hover, :focus-within) .more,
      .more[aria-expanded="true"] {
        opacity: 1;
      }
    }
  }
</style>
