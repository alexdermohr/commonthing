<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import { afterNavigate, goto } from "$app/navigation";
  import { page } from "$app/stores";
  import { authStore } from "$lib/auth/store";
  import type { ConversationMessage } from "$lib/api/nodeConversation";
  import {
    compareApiTimestamps,
    NodeConversationApiError,
  } from "$lib/api/nodeConversation";
  import {
    DirectMessagesApiError,
    listDirectConversations,
    listDirectMessages,
    markDirectConversationRead,
    openDirectConversation,
    sendDirectMessage,
    setDirectConversationBlocked,
    type DirectConversation,
  } from "$lib/api/directMessages";
  import "$lib/styles/page-system.css";
  import PersonalEventsInbox from "$lib/components/PersonalEventsInbox.svelte";
  import {
    dayKey,
    formatDay,
    formatRecent,
    formatTime,
  } from "$lib/utils/conversationTime";

  let conversations: DirectConversation[] = $state([]);
  let selected: DirectConversation | null = $state(null);
  let messages: ConversationMessage[] = $state([]);
  let drafts = $state<Record<string, string>>({});
  let draft = $derived.by(() => (selected ? (drafts[selected.id] ?? "") : ""));
  let loadingInbox = $state(true);
  let loadingConversation = $state(false);
  let olderCursor: string | null = $state(null);
  let loadingOlder = $state(false);
  let olderRequest: AbortController | null = null;
  let sendingByConversation = $state<Record<string, boolean>>({});
  let blockingByConversation = $state<Record<string, boolean>>({});
  let sending = $derived.by(() =>
    selected ? !!sendingByConversation[selected.id] : false,
  );
  let changingBlock = $derived.by(() =>
    selected ? !!blockingByConversation[selected.id] : false,
  );
  let error = $state("");
  let initialized = $state(false);
  let handledRecipient: string | null = $state(null);
  let messageList: HTMLElement | null = $state(null);
  let selectionGeneration = 0;
  let accountGeneration = 0;
  let boundAccount: string | null | undefined;
  let authChecked = $state(false);
  let backLink: HTMLAnchorElement | undefined = $state();
  let moreMenu: HTMLDetailsElement | undefined = $state();
  // True while the list lies directly behind the conversation in the history.
  let openedFromList = false;

  /** Below this width a conversation takes the place of the list. */
  const isNarrow = () => window.matchMedia("(max-width: 720px)").matches;
  const urlConversationId = () => $page.url.searchParams.get("id");

  function accountIsCurrent(generation: number): boolean {
    return (
      generation === accountGeneration &&
      $authStore.authenticated &&
      !!boundAccount &&
      $authStore.account_id === boundAccount
    );
  }

  function describeError(cause: unknown): string {
    if (
      cause instanceof DirectMessagesApiError ||
      cause instanceof NodeConversationApiError
    ) {
      if (cause.status === 401)
        return "Bitte melde dich an, um Nachrichten zu lesen.";
      if (cause.status === 404)
        return "Diese Unterhaltung ist nicht mehr verfügbar.";
      if (cause.code === "direct_conversation_blocked") {
        return "In dieser Unterhaltung sind neue Nachrichten blockiert.";
      }
      if (cause.code === "direct_conversation_pair_retired") {
        return "Mit diesem früheren Konto kann keine neue Unterhaltung verknüpft werden.";
      }
      if (cause.code === "direct_conversation_counterpart_unavailable") {
        return "Das andere Konto besteht nicht mehr. Die bisherige Unterhaltung bleibt lesbar.";
      }
      if (cause.code === "direct_conversation_create_rate_limited") {
        return "Du hast in kurzer Zeit zu viele neue Unterhaltungen begonnen. Versuche es später erneut.";
      }
      if (
        cause.code === "direct_message_rate_limited" ||
        cause.code === "message_rate_limited"
      ) {
        return "Du sendest gerade zu viele Nachrichten. Versuche es in einer Minute erneut.";
      }
      if (cause.code === "invalid_message_content") {
        return "Eine Nachricht muss zwischen 1 und 4.000 Zeichen enthalten.";
      }
    }
    return "Die privaten Nachrichten konnten nicht verarbeitet werden.";
  }

  function sortMessages(items: ConversationMessage[]): ConversationMessage[] {
    // A send acknowledgement and an overlapping history load may include
    // the same message. Merge by canonical message ID.
    return [...new Map(items.map((item) => [item.id, item])).values()].sort(
      (left, right) =>
        compareApiTimestamps(left.created_at, right.created_at) ||
        left.id.localeCompare(right.id),
    );
  }

  let personalEvents: ReturnType<typeof PersonalEventsInbox> | undefined =
    $state();

  async function refreshAll(): Promise<void> {
    await Promise.all([refreshInbox(), personalEvents?.refresh()]);
  }

  async function refreshInbox(): Promise<void> {
    const account = accountGeneration;
    if (!accountIsCurrent(account)) return;
    loadingInbox = true;
    error = "";
    try {
      const items = await listDirectConversations();
      if (!accountIsCurrent(account)) return;
      conversations = items;
      if (selected) {
        selected =
          conversations.find((item) => item.id === selected?.id) ?? selected;
      }
    } catch (cause) {
      if (accountIsCurrent(account)) error = describeError(cause);
    } finally {
      if (accountIsCurrent(account)) loadingInbox = false;
    }
  }

  async function scrollToNewest(generation?: number): Promise<void> {
    await tick();
    if (generation !== undefined && generation !== selectionGeneration) return;
    messageList?.scrollTo({ top: messageList.scrollHeight });
  }

  async function selectConversation(
    conversation: DirectConversation,
    generation = ++selectionGeneration,
  ): Promise<void> {
    const account = accountGeneration;
    if (!accountIsCurrent(account) || generation !== selectionGeneration)
      return;
    olderRequest?.abort();
    olderRequest = null;
    olderCursor = null;
    loadingOlder = false;
    selected = conversation;
    messages = [];
    loadingConversation = true;
    error = "";
    try {
      const response = await listDirectMessages(conversation.id);
      if (!accountIsCurrent(account) || generation !== selectionGeneration)
        return;
      messages = sortMessages([...response.items, ...messages]);
      olderCursor = response.page.has_more ? response.page.next_cursor : null;
      const newestLoadedMessage = messages.at(-1);
      if (newestLoadedMessage) {
        await markDirectConversationRead(
          conversation.id,
          newestLoadedMessage.id,
        );
      }
      if (!accountIsCurrent(account)) return;
      conversations = conversations.map((item) =>
        item.id === conversation.id ? { ...item, unread_count: 0 } : item,
      );
      if (generation !== selectionGeneration) return;
      selected = {
        ...(conversations.find((item) => item.id === conversation.id) ??
          conversation),
        unread_count: 0,
      };
      loadingConversation = false;
      await scrollToNewest(generation);
    } catch (cause) {
      if (accountIsCurrent(account) && generation === selectionGeneration) {
        error = describeError(cause);
      }
    } finally {
      if (accountIsCurrent(account) && generation === selectionGeneration) {
        loadingConversation = false;
      }
    }
  }

  /** A conversation is an address: it survives a reload and leads back. */
  async function openConversation(
    conversation: DirectConversation,
  ): Promise<void> {
    const narrow = isNarrow();
    const selecting = selectConversation(conversation);
    if (urlConversationId() !== conversation.id) {
      openedFromList = false;
      await goto(`/nachrichten?id=${encodeURIComponent(conversation.id)}`, {
        replaceState: !narrow,
        keepFocus: true,
        noScroll: !narrow,
      });
      // Only now is there an entry to go back to.
      openedFromList = narrow && urlConversationId() === conversation.id;
    }
    if (narrow && selected?.id === conversation.id) {
      await tick();
      backLink?.focus();
    }
    await selecting;
  }

  function closeConversation(): void {
    const closed = selected?.id;
    selectionGeneration += 1;
    olderRequest?.abort();
    olderRequest = null;
    olderCursor = null;
    loadingOlder = false;
    selected = null;
    messages = [];
    loadingConversation = false;
    error = "";
    void tick().then(() =>
      document.getElementById(`unterhaltung-${closed}`)?.focus(),
    );
  }

  function backToList(event: MouseEvent): void {
    if (event.button || event.ctrlKey || event.metaKey || event.shiftKey)
      return;
    event.preventDefault();
    if (openedFromList) {
      history.back();
      return;
    }
    closeConversation();
    void goto("/nachrichten", { replaceState: true, keepFocus: true });
  }

  // Opening a conversation here selects it before the address changes. Any
  // other step, such as the browser's back or the site menu, is followed.
  afterNavigate(({ type }) => {
    if (!initialized) return;
    if (type === "popstate") openedFromList = false;
    const id = urlConversationId();
    // ?mit= opens its own conversation as soon as the server has named it.
    if (id === (selected?.id ?? null) || $page.url.searchParams.has("mit"))
      return;
    const target = conversations.find((item) => item.id === id);
    if (target) void selectConversation(target);
    else if (selected) closeConversation();
  });

  function closeMoreMenu(event: MouseEvent | KeyboardEvent): void {
    if (!moreMenu?.open) return;
    if (event instanceof KeyboardEvent) {
      if (event.key !== "Escape") return;
      moreMenu.querySelector("summary")?.focus();
    } else if (moreMenu.contains(event.target as Node)) return;
    moreMenu.open = false;
  }

  async function loadOlder(): Promise<void> {
    if (!selected || !olderCursor || loadingOlder || loadingConversation)
      return;

    const conversationId = selected.id;
    const cursor = olderCursor;
    const generation = selectionGeneration;
    const account = accountGeneration;
    if (!accountIsCurrent(account)) return;
    const controller = new AbortController();
    olderRequest = controller;
    loadingOlder = true;
    error = "";

    const isCurrent = () =>
      olderRequest === controller &&
      accountIsCurrent(account) &&
      generation === selectionGeneration &&
      selected?.id === conversationId &&
      !controller.signal.aborted;

    try {
      const response = await listDirectMessages(
        conversationId,
        cursor,
        controller.signal,
      );
      if (!isCurrent()) return;

      const nextCursor = response.page.has_more
        ? response.page.next_cursor
        : null;
      if (response.page.has_more && (!nextCursor || nextCursor === cursor)) {
        throw new Error("Invalid continuation cursor");
      }

      // Retain the position of existing content, even when the load button
      // disappears or an overlapping page contains an already loaded message.
      const list = messageList;
      const anchor = list?.querySelector<HTMLElement>("article.message");
      const previousTop = anchor?.getBoundingClientRect().top;
      messages = sortMessages([...response.items, ...messages]);
      olderCursor = nextCursor;
      await tick();
      if (
        isCurrent() &&
        list &&
        messageList === list &&
        anchor?.isConnected &&
        previousTop !== undefined
      ) {
        list.scrollTop += anchor.getBoundingClientRect().top - previousTop;
      }
    } catch (cause) {
      if (isCurrent()) error = describeError(cause);
    } finally {
      if (olderRequest === controller) {
        olderRequest = null;
        loadingOlder = false;
      }
    }
  }

  onDestroy(() => {
    accountGeneration += 1;
    selectionGeneration += 1;
    olderRequest?.abort();
    olderRequest = null;
  });

  async function startConversation(accountId: string): Promise<void> {
    const account = accountGeneration;
    if (!accountIsCurrent(account) || accountId === $authStore.account_id)
      return;
    const generation = ++selectionGeneration;
    error = "";
    try {
      const conversation = await openDirectConversation(accountId);
      if (!accountIsCurrent(account)) return;
      const existingIndex = conversations.findIndex(
        (item) => item.id === conversation.id,
      );
      const isCurrentSelection = generation === selectionGeneration;
      if (existingIndex < 0) {
        conversations = [conversation, ...conversations];
      } else if (isCurrentSelection) {
        conversations = conversations.map((item) =>
          item.id === conversation.id ? conversation : item,
        );
      }
      if (!isCurrentSelection) return;
      await selectConversation(conversation, generation);
      if (!accountIsCurrent(account) || generation !== selectionGeneration)
        return;
      await goto(`/nachrichten?id=${encodeURIComponent(conversation.id)}`, {
        replaceState: true,
        keepFocus: true,
        noScroll: true,
      });
    } catch (cause) {
      if (accountIsCurrent(account) && generation === selectionGeneration) {
        error = describeError(cause);
      }
    }
  }

  async function send(): Promise<void> {
    const account = accountGeneration;
    const submittedDraft = draft;
    const content = submittedDraft.trim();
    if (
      !accountIsCurrent(account) ||
      !selected ||
      !content ||
      sending ||
      !selected.can_send
    )
      return;
    const conversationId = selected.id;
    sendingByConversation[conversationId] = true;
    error = "";
    try {
      const created = await sendDirectMessage(
        conversationId,
        content,
        crypto.randomUUID(),
      );
      if (!accountIsCurrent(account)) return;
      if (created.conversation_id !== conversationId) {
        throw new Error("Message response belongs to a different conversation");
      }
      // Clear only the unchanged draft submitted to this conversation.
      if (drafts[conversationId] === submittedDraft) {
        delete drafts[conversationId];
      }
      const preview = content.slice(0, 160);
      conversations = conversations
        .map((item) =>
          item.id === conversationId &&
          (!item.last_message_at ||
            compareApiTimestamps(item.last_message_at, created.created_at) <= 0)
            ? {
                ...item,
                last_message_preview: preview,
                last_message_at: created.created_at,
                updated_at:
                  compareApiTimestamps(item.updated_at, created.created_at) > 0
                    ? item.updated_at
                    : created.created_at,
              }
            : item,
        )
        .sort((left, right) =>
          compareApiTimestamps(right.updated_at, left.updated_at),
        );
      if (selected?.id === conversationId) {
        messages = sortMessages([...messages, created]);
        await scrollToNewest(selectionGeneration);
      }
    } catch (cause) {
      if (accountIsCurrent(account) && selected?.id === conversationId)
        error = describeError(cause);
    } finally {
      if (accountIsCurrent(account))
        delete sendingByConversation[conversationId];
    }
  }

  async function toggleBlock(): Promise<void> {
    const account = accountGeneration;
    if (!accountIsCurrent(account) || !selected || changingBlock) return;
    const conversationId = selected.id;
    const blocked = !selected.blocked_by_me;
    blockingByConversation[conversationId] = true;
    error = "";
    try {
      const updated = await setDirectConversationBlocked(
        conversationId,
        blocked,
      );
      if (!accountIsCurrent(account)) return;
      if (updated.id !== conversationId) {
        throw new Error("Block response belongs to a different conversation");
      }
      // Only the block state belongs to this operation. A concurrent send can
      // already have refreshed the sidebar preview and timestamps.
      conversations = conversations.map((item) =>
        item.id === conversationId
          ? {
              ...item,
              blocked_by_me: updated.blocked_by_me,
              can_send: updated.can_send,
            }
          : item,
      );
      if (selected?.id === conversationId) {
        selected = {
          ...selected,
          blocked_by_me: updated.blocked_by_me,
          can_send: updated.can_send,
        };
      }
    } catch (cause) {
      if (accountIsCurrent(account) && selected?.id === conversationId)
        error = describeError(cause);
    } finally {
      if (accountIsCurrent(account))
        delete blockingByConversation[conversationId];
    }
  }

  function handleComposerKeydown(event: KeyboardEvent): void {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      void send();
    }
  }

  onMount(async () => {
    if (window.location.hash === "#benachrichtigungen") {
      await goto("/settings#benachrichtigungen", { replaceState: true });
      return;
    }

    await authStore.checkAuth();
    authChecked = true;
  });

  // The mounted inbox can survive a server-authorized account switch.
  // Clear account-private state synchronously before fetching another inbox.
  function bindAccount(owner: string | null): void {
    const switching = boundAccount !== undefined;
    boundAccount = owner;
    const account = ++accountGeneration;
    selectionGeneration += 1;
    olderRequest?.abort();
    olderRequest = null;
    conversations = [];
    selected = null;
    messages = [];
    drafts = {};
    sendingByConversation = {};
    blockingByConversation = {};
    olderCursor = null;
    loadingOlder = false;
    loadingConversation = false;
    error = "";
    initialized = false;
    // A recipient URL left over from another account is not a new intent.
    if (switching) handledRecipient = $page.url.searchParams.get("mit");
    if (!owner) {
      loadingInbox = false;
      initialized = true;
      return;
    }
    void (async () => {
      await refreshInbox();
      if (!accountIsCurrent(account)) return;
      const requestedId = $page.url.searchParams.get("id");
      if (requestedId) {
        const conversation = conversations.find(
          (item) => item.id === requestedId,
        );
        if (conversation) await selectConversation(conversation);
      }
      if (accountIsCurrent(account)) initialized = true;
    })();
  }

  $effect.pre(() => {
    const owner = $authStore.authenticated
      ? ($authStore.account_id ?? null)
      : null;
    if (!authChecked || boundAccount === owner) return;
    untrack(() => bindAccount(owner));
  });
  let requestedRecipient = $derived($page.url.searchParams.get("mit"));
  $effect.pre(() => {
    if (
      initialized &&
      requestedRecipient &&
      requestedRecipient !== handledRecipient
    ) {
      handledRecipient = requestedRecipient;
      void startConversation(requestedRecipient);
    }
  });
</script>

<svelte:head>
  <title>Nachrichten · commonThing</title>
  <meta
    name="description"
    content="Private Gespräche und persönliche Nachrichten über Hausgemeinschaften in commonThing."
  />
</svelte:head>

<svelte:window onclick={closeMoreMenu} onkeydown={closeMoreMenu} />

<main class="messages-page" class:reading={selected}>
  <header class="page-heading">
    <h1>Nachrichten</h1>
    {#if $authStore.authenticated}
      <button
        type="button"
        class="quiet"
        onclick={refreshAll}
        disabled={loadingInbox}
      >
        Aktualisieren
      </button>
    {/if}
  </header>

  {#if !$authStore.authenticated}
    <section class="state-card" aria-labelledby="login-required">
      <h2 id="login-required">Anmeldung erforderlich</h2>
      <p>Private Nachrichten sind nur für angemeldete Konten verfügbar.</p>
      <a class="primary-link" href="/login?returnTo=%2Fnachrichten">Anmelden</a>
    </section>
  {:else}
    {#if error && !selected}<div class="error" role="alert">{error}</div>{/if}

    <div
      class="messages-layout"
      class:single={!conversations.length && !selected}
    >
      <section class="inbox" aria-label="Postfach">
        <PersonalEventsInbox bind:this={personalEvents} />

        {#if conversations.length}
          <ul class="conversation-list" aria-label="Unterhaltungen">
            {#each conversations as conversation (conversation.id)}
              <li>
                <button
                  type="button"
                  id={`unterhaltung-${conversation.id}`}
                  class:active={selected?.id === conversation.id}
                  onclick={() => openConversation(conversation)}
                  aria-current={selected?.id === conversation.id
                    ? "true"
                    : undefined}
                >
                  <span class="line">
                    <strong>{conversation.counterpart_title}</strong>
                    {#if conversation.last_message_at}
                      <time datetime={conversation.last_message_at}>
                        {formatRecent(conversation.last_message_at)}
                      </time>
                    {/if}
                  </span>
                  <span class="line">
                    <span class="preview">
                      {conversation.last_message_preview ??
                        "Noch keine Nachricht"}
                    </span>
                    {#if conversation.unread_count > 0}
                      <span
                        class="unread"
                        aria-label={`${conversation.unread_count} ungelesene Nachrichten`}
                      >
                        {conversation.unread_count}
                      </span>
                    {/if}
                  </span>
                </button>
              </li>
            {/each}
          </ul>
        {:else if loadingInbox}
          <p class="empty">Lade Unterhaltungen…</p>
        {:else if !error}
          <p class="empty">
            Noch keine private Unterhaltung. Öffne eine Garnrolle auf der Karte
            und wähle „Private Nachricht“.
          </p>
        {/if}
      </section>

      {#if selected}
        <section class="conversation" aria-labelledby="conversation-title">
          <header class="conversation-heading">
            <a
              class="icon back"
              href="/nachrichten"
              bind:this={backLink}
              onclick={backToList}
              aria-label="Alle Nachrichten"
            >
              <svg viewBox="0 0 24 24" aria-hidden="true"
                ><path d="M15 5l-7 7 7 7" /></svg
              >
            </a>
            <h2 id="conversation-title">{selected.counterpart_title}</h2>
            {#if selected.counterpart_account_id || !selected.blocked_by_me}
              {#key selected.id}
                <details class="more" bind:this={moreMenu}>
                  <summary class="icon" aria-label="Weitere Aktionen">
                    <svg viewBox="0 0 24 24" aria-hidden="true"
                      ><path d="M5 12h.01M12 12h.01M19 12h.01" /></svg
                    >
                  </summary>
                  <div class="more-actions">
                    {#if selected.counterpart_account_id}
                      <a
                        href={`/map?focus=garnrolle:${encodeURIComponent(selected.counterpart_account_id)}`}
                        >Garnrolle ansehen</a
                      >
                    {/if}
                    {#if !selected.blocked_by_me}
                      <button
                        type="button"
                        class="danger"
                        onclick={toggleBlock}
                        disabled={changingBlock}>Blockieren</button
                      >
                    {/if}
                  </div>
                </details>
              {/key}
            {/if}
          </header>

          <div class="message-list" bind:this={messageList} aria-live="polite">
            {#if loadingConversation}
              <p class="empty">Lade Nachrichten…</p>
            {:else if messages.length === 0}
              {#if !error}<p class="empty">Noch keine Nachricht.</p>{/if}
            {:else}
              {#if olderCursor}
                <button
                  type="button"
                  class="quiet load-older"
                  onclick={loadOlder}
                  disabled={loadingOlder}
                >
                  {loadingOlder
                    ? "Lade ältere Nachrichten…"
                    : "Ältere Nachrichten laden"}
                </button>
              {/if}
              {#each messages as message, index (message.id)}
                {#if index === 0 || dayKey(message.created_at) !== dayKey(messages[index - 1].created_at)}
                  <h3 class="day">{formatDay(message.created_at)}</h3>
                {/if}
                <article
                  class="message"
                  class:own={message.author_account_id ===
                    $authStore.account_id}
                >
                  <span class="visually-hidden">{message.author_title}</span>
                  {#if message.deleted_at}
                    <p class="deleted">Nachricht entfernt</p>
                  {:else}
                    <p>{message.content}</p>
                  {/if}
                  <time datetime={message.created_at}
                    >{formatTime(message.created_at)}</time
                  >
                </article>
              {/each}
            {/if}
          </div>

          <footer>
            {#if error}<div class="error" role="alert">{error}</div>{/if}
            {#if selected.blocked_by_me}
              <div class="blocked">
                <p class="blocked-note">
                  Du hast diese Unterhaltung blockiert. Niemand von euch kann
                  hier schreiben.
                </p>
                <button
                  type="button"
                  class="quiet"
                  onclick={toggleBlock}
                  disabled={changingBlock}>Freigeben</button
                >
              </div>
            {:else if selected.counterpart_account_id === null}
              <p class="blocked-note">
                Dieses Konto besteht nicht mehr. Die Nachrichten bleiben lesbar.
              </p>
            {:else if !selected.can_send}
              <p class="blocked-note">
                Hier sind gerade keine neuen Nachrichten möglich. Die bisherigen
                bleiben lesbar.
              </p>
            {:else}
              <form
                class="composer"
                onsubmit={(event) => {
                  event.preventDefault();
                  void send();
                }}
              >
                <label class="visually-hidden" for="direct-message"
                  >Nachricht</label
                >
                <textarea
                  id="direct-message"
                  value={draft}
                  oninput={(event) => {
                    if (selected)
                      drafts[selected.id] = event.currentTarget.value;
                  }}
                  maxlength="4000"
                  rows="1"
                  onkeydown={handleComposerKeydown}
                  title="Mit Strg und Eingabetaste senden"
                  placeholder="Nachricht schreiben…"></textarea>
                {#if draft.length > 3600}
                  <span class="count">{draft.length}/4000</span>
                {/if}
                <button
                  type="submit"
                  class="icon send"
                  aria-label="Senden"
                  disabled={sending || draft.trim().length === 0}
                >
                  <svg viewBox="0 0 24 24" aria-hidden="true"
                    ><path d="M12 19V5M6 11l6-6 6 6" /></svg
                  >
                </button>
              </form>
            {/if}
          </footer>
        </section>
      {:else if conversations.length}
        <p class="choose empty">Wähle eine Unterhaltung.</p>
      {/if}
    </div>

    <p class="privacy-note">
      Private Unterhaltungen lesen nur die beiden Beteiligten. Sie sind nicht
      Ende-zu-Ende verschlüsselt.
      <a href="/settings#benachrichtigungen">Benachrichtigungen einstellen</a>
    </p>
  {/if}
</main>

<style>
  .messages-page {
    box-sizing: border-box;
    max-width: 72rem;
    margin: 0 auto;
    padding: clamp(1rem, 3vw, 2rem) 1rem 2rem;
  }
  .page-heading,
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }
  .page-heading {
    margin-bottom: 1rem;
  }
  .page-heading h1 {
    margin: 0;
  }
  .state-card,
  .error {
    margin: 1rem 0;
    padding: 0.85rem 1rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 12px;
    background: var(--panel-solid);
  }
  .error {
    border-color: var(--danger);
    color: var(--danger);
  }
  .primary-link,
  .quiet {
    display: inline-flex;
    flex: none;
    align-items: center;
    min-height: 44px;
    padding: 0 1rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 999px;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-weight: 650;
    text-decoration: none;
    cursor: pointer;
  }
  .quiet:disabled {
    cursor: wait;
    opacity: 0.6;
  }

  .messages-layout {
    display: grid;
    grid-template-columns: minmax(17rem, 0.42fr) minmax(0, 1fr);
    height: clamp(26rem, calc(100dvh - 14rem), 54rem);
    overflow: hidden;
    border: 1px solid var(--panel-border-strong);
    border-radius: 16px;
    background: var(--panel-solid);
  }
  .messages-layout.single {
    grid-template-columns: minmax(0, 1fr);
    height: auto;
  }
  .inbox {
    min-width: 0;
    padding: 0.5rem;
    overflow-y: auto;
    border-right: 1px solid var(--panel-border);
  }
  .single .inbox {
    border-right: 0;
  }
  .empty {
    margin: 0;
    padding: 0.7rem;
    color: var(--muted);
  }
  .choose {
    align-self: center;
    justify-self: center;
  }

  .conversation-list {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .conversation-list button {
    display: grid;
    gap: 0.15rem;
    width: 100%;
    min-height: 64px;
    padding: 0.7rem;
    border: 0;
    border-radius: 10px;
    background: transparent;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .conversation-list button:hover {
    background: var(--bg);
  }
  .conversation-list button.active {
    background: var(--accent-soft);
  }
  .line {
    min-width: 0;
  }
  .line strong,
  .preview {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .preview,
  time {
    color: var(--muted);
  }
  time {
    flex: none;
    font-size: 0.78rem;
  }
  /* Muted text is too faint on the tinted surface. */
  .active :is(.preview, time),
  .own time {
    color: var(--text);
  }
  .unread {
    box-sizing: border-box;
    flex: none;
    min-width: 1.4rem;
    padding: 0.1rem 0.35rem;
    border-radius: 999px;
    background: var(--accent);
    color: var(--bg);
    font-size: 0.75rem;
    font-weight: 700;
    text-align: center;
  }

  .conversation {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    min-width: 0;
    min-height: 0;
  }
  .conversation-heading {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-height: 56px;
    padding: 0 0.5rem 0 1rem;
    border-bottom: 1px solid var(--panel-border);
  }
  .conversation-heading h2 {
    flex: 1;
    min-width: 0;
    margin: 0;
    overflow: hidden;
    font-size: 1.05rem;
    text-overflow: ellipsis;
    white-space: nowrap;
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
  .icon:hover {
    background: var(--accent-soft);
  }
  .icon.back {
    display: none;
  }
  svg {
    width: 22px;
    height: 22px;
    fill: none;
    stroke: currentColor;
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-width: 2;
  }
  .more {
    position: relative;
  }
  .more summary {
    list-style: none;
  }
  .more summary::-webkit-details-marker {
    display: none;
  }
  .more summary svg {
    stroke-width: 3;
  }
  .more-actions {
    position: absolute;
    top: 100%;
    right: 0;
    z-index: 2;
    display: grid;
    min-width: 12rem;
    padding: 0.35rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 12px;
    background: var(--panel-solid);
    box-shadow: var(--shadow);
  }
  .more-actions > * {
    display: flex;
    align-items: center;
    min-height: 44px;
    padding: 0 0.75rem;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    font: inherit;
    text-decoration: none;
    cursor: pointer;
  }
  .more-actions > :hover {
    background: var(--accent-soft);
  }
  .more-actions .danger {
    color: var(--danger);
  }

  .message-list {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    padding: 1rem;
    overflow-y: auto;
  }
  /* A short conversation sits at the field it continues in. */
  .message-list::before {
    margin-top: auto;
    content: "";
  }
  .load-older,
  .day {
    align-self: center;
    flex-shrink: 0;
  }
  .day {
    margin: 0.6rem 0 0.2rem;
    color: var(--muted);
    font-size: 0.8rem;
    font-weight: 600;
  }
  .message {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: flex-end;
    gap: 0 0.75rem;
    flex-shrink: 0;
    align-self: flex-start;
    max-width: min(82%, 36rem);
    padding: 0.55rem 0.8rem;
    border-radius: 16px 16px 16px 4px;
    background: var(--bg);
  }
  .message.own {
    align-self: flex-end;
    border-radius: 16px 16px 4px 16px;
    background: var(--accent-soft);
  }
  .message p {
    flex: 1 1 auto;
    max-width: 100%;
    margin: 0;
    line-height: 1.45;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .message .deleted {
    color: var(--muted);
    font-style: italic;
  }

  footer {
    padding: 0.6rem 0.75rem max(0.6rem, env(safe-area-inset-bottom));
    border-top: 1px solid var(--panel-border);
  }
  footer .error {
    margin: 0 0 0.6rem;
  }
  .blocked {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }
  .blocked-note {
    margin: 0;
    padding: 0.5rem 0.25rem;
    color: var(--muted);
  }
  .composer {
    display: flex;
    align-items: flex-end;
    gap: 0.25rem;
    padding: 0.25rem 0.25rem 0.25rem 1rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 24px;
  }
  .composer:has(textarea:focus-visible) {
    outline: 3px solid var(--accent);
    outline-offset: 1px;
  }
  .composer textarea {
    box-sizing: border-box;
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
  .count {
    align-self: center;
    color: var(--muted);
    font-size: 0.78rem;
  }
  .send,
  .send:hover {
    background: var(--accent);
    color: var(--bg);
  }
  .send:disabled {
    background: var(--accent-soft);
    color: var(--muted);
    cursor: default;
  }

  .privacy-note {
    margin: 0.75rem 0 0;
    color: var(--muted);
    font-size: 0.85rem;
  }
  :is(a, button, summary):focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }
  .conversation-list button:focus-visible {
    outline-offset: -3px;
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

  /* On a phone the list and one conversation each get the whole screen. */
  @media (max-width: 720px) {
    .messages-layout,
    .messages-layout.single {
      display: block;
      height: auto;
      overflow: visible;
      border: 0;
      border-radius: 0;
      background: none;
    }
    .inbox {
      margin-inline: -0.7rem;
      padding: 0;
      border: 0;
      overflow: visible;
    }
    .choose {
      display: none;
    }
    .messages-page.reading {
      padding: 0;
    }
    /* The page keeps its heading for screen readers. */
    .reading .page-heading {
      position: absolute;
      width: 1px;
      height: 1px;
      margin: 0;
      overflow: hidden;
      clip-path: inset(50%);
    }
    .reading .page-heading button,
    .reading > .privacy-note,
    .reading .inbox,
    :global(body:has(.messages-page.reading) .site-navigation) {
      display: none;
    }
    .conversation {
      height: 100vh;
      height: 100dvh;
      background: var(--panel-solid);
    }
    .conversation-heading {
      padding-left: 0.5rem;
    }
    .icon.back {
      display: inline-grid;
    }
  }
</style>
