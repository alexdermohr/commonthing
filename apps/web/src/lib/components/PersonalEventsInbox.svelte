<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { invalidate } from "$app/navigation";
  import { authStore } from "$lib/auth/store";
  import { refreshAccountAttention } from "$lib/accountAttentionRuntime";
  import {
    listPersonalEvents,
    markPersonalEventRead,
    type PersonalEvent,
    type PersonalEventPage,
  } from "$lib/api/personalEvents";
  import {
    acceptCircle,
    declineCircle,
    withdrawCircleInvitation,
  } from "$lib/api/audienceCircles";
  import { formatRecent } from "$lib/utils/conversationTime";

  const emptyPage = (): PersonalEventPage => ({
    items: [],
    unread_count: 0,
    has_more: false,
  });
  let notices = $state<PersonalEventPage>(emptyPage());
  let loading = $state(true);
  let olderLoading = $state(false);
  let busyId = $state<string | null>(null);
  let error = $state("");
  let outcome = $state("");
  // What still waits for this account stays in view; the rest is history.
  const waiting = (event: PersonalEvent) =>
    event.read_at === null ||
    (event.actionable && event.event_kind === "circle_invited");
  let open = $derived(notices.items.filter(waiting));
  let earlier = $derived(notices.items.filter((event) => !waiting(event)));
  const OUTCOME = {
    accept: "Du gehörst jetzt zur Gemeinschaft.",
    decline: "Einladung abgelehnt.",
    withdraw: "Einladung zurückgezogen.",
  };
  let revision = 0;
  let boundOwner: string | null | undefined;
  // Bound refresh work even if a user has browsed thousands of old messages.
  // Pages beyond this cap remain reachable through normal manual pagination.
  const MAX_REFRESH_PAGES = 12;

  /** The page offers one refresh for the whole inbox and calls this. */
  export async function refresh(): Promise<void> {
    const actor = $authStore.account_id;
    if (!$authStore.authenticated || !actor) {
      notices = emptyPage();
      loading = false;
      return;
    }
    const current = ++revision;
    const oldestLoadedId = notices.items.at(-1)?.id;
    // An older page request from before this refresh must never append
    // outdated account-private metadata to the refreshed collection.
    olderLoading = false;
    loading = true;
    try {
      const page = await listPersonalEvents();
      if (current !== revision || $authStore.account_id !== actor) return;
      const items = [...page.items];
      const seen = new Set(items.map((item) => item.id));
      let hasMore = page.has_more;
      let pages = 1;
      // Re-fetch through the oldest loaded message instead of preserving
      // stale circle names and actions. This also closes pagination gaps
      // after a burst of more than one new page.
      while (
        oldestLoadedId &&
        !seen.has(oldestLoadedId) &&
        hasMore &&
        pages < MAX_REFRESH_PAGES
      ) {
        const cursor = items.at(-1)?.id;
        if (!cursor) break;
        const older = await listPersonalEvents(undefined, cursor);
        if (current !== revision || $authStore.account_id !== actor) return;
        for (const item of older.items) {
          if (seen.has(item.id)) continue;
          seen.add(item.id);
          items.push(item);
        }
        hasMore = older.has_more;
        pages += 1;
        if (older.items.length === 0) break;
      }
      notices = { ...page, items, has_more: hasMore };
      error = "";
    } catch {
      if (current === revision && $authStore.account_id === actor) {
        error = "Persönliche Nachrichten konnten nicht geladen werden.";
      }
    } finally {
      if (current === revision && $authStore.account_id === actor) {
        loading = false;
      }
    }
  }

  async function loadOlder(): Promise<void> {
    if (!notices.has_more || olderLoading || notices.items.length === 0) return;
    const actor = $authStore.account_id;
    const current = revision;
    const last = notices.items.at(-1);
    if (!last) return;
    olderLoading = true;
    try {
      const older = await listPersonalEvents(undefined, last.id);
      if ($authStore.account_id !== actor || current !== revision) return;
      const known = new Set(notices.items.map((item) => item.id));
      notices = {
        items: [
          ...notices.items,
          ...older.items.filter((item) => !known.has(item.id)),
        ],
        unread_count: older.unread_count,
        has_more: older.has_more,
      };
    } catch {
      if ($authStore.account_id === actor && current === revision)
        error = "Ältere Nachrichten konnten nicht geladen werden.";
    } finally {
      if ($authStore.account_id === actor && current === revision)
        olderLoading = false;
    }
  }

  async function markRead(event: PersonalEvent): Promise<void> {
    if (event.read_at !== null || busyId) return;
    const actor = $authStore.account_id;
    busyId = event.id;
    try {
      await markPersonalEventRead(event.id);
      if ($authStore.account_id !== actor) return;
      notices = {
        ...notices,
        unread_count: Math.max(0, notices.unread_count - 1),
        items: notices.items.map((item) =>
          item.id === event.id
            ? { ...item, read_at: new Date().toISOString() }
            : item,
        ),
      };
      void refreshAccountAttention();
    } catch {
      if ($authStore.account_id === actor)
        error = "Die Lesebestätigung konnte nicht gespeichert werden.";
    } finally {
      if ($authStore.account_id === actor && busyId === event.id) busyId = null;
    }
  }

  async function respond(
    event: PersonalEvent,
    action: "accept" | "decline" | "withdraw",
  ): Promise<void> {
    if (
      busyId ||
      !event.actionable ||
      !event.circle_id ||
      !event.invitation_created_at
    )
      return;
    const actor = $authStore.account_id;
    busyId = event.id;
    error = "";
    outcome = "";
    try {
      if (action === "accept") {
        await acceptCircle(event.circle_id, event.invitation_created_at);
      } else if (action === "decline") {
        await declineCircle(event.circle_id, event.invitation_created_at);
      } else {
        if (!event.target_account_id) return;
        await withdrawCircleInvitation(
          event.circle_id,
          event.target_account_id,
          event.invitation_created_at,
        );
      }
      if ($authStore.account_id !== actor) return;

      // The server is the membership truth. Never keep an invitation
      // actionable because of a stale client-side notification snapshot.
      // The membership transition has already committed. A failed read
      // receipt must not claim the membership operation itself failed.
      let ackFailed = false;
      try {
        await markPersonalEventRead(event.id);
      } catch {
        ackFailed = true;
      }
      // The older, already paginated portion is retained by refresh().
      // A successfully applied membership transition must not remain
      // clickable there merely because the next first-page GET omits it.
      notices = {
        ...notices,
        items: notices.items.map((item) =>
          item.id === event.id
            ? {
                ...item,
                actionable: false,
                read_at: ackFailed ? item.read_at : new Date().toISOString(),
              }
            : item,
        ),
      };
      outcome = OUTCOME[action];
      await refresh();
      if (ackFailed) {
        error =
          "Der Vorgang wurde übernommen; nur die Lesebestätigung ist fehlgeschlagen.";
      }
      void refreshAccountAttention();
      // Declining a pending invitation revokes no private read rights: an
      // invited account was never an active member. Keep the page visible so
      // a failed read receipt remains actionable instead of disappearing in
      // an immediate reload. Active membership departure still reloads.
      void invalidate("weltgewebe:domain-data");
    } catch {
      if ($authStore.account_id === actor) {
        // Refresh may clear its own loading error; set the action outcome
        // afterwards so a stale 409 remains visible to the user.
        await refresh();
        if ($authStore.account_id === actor) {
          error =
            "Der Vorgang konnte nicht abgeschlossen werden. Prüfe den aktuellen Status.";
        }
      }
    } finally {
      if ($authStore.account_id === actor && busyId === event.id) busyId = null;
    }
  }

  // When an account changes, never render the previous account's private
  // messages until the new server response is authorized.
  $effect(() => {
    const accountId = $authStore.account_id;
    const authenticated = $authStore.authenticated;
    const owner = authenticated ? (accountId ?? null) : null;
    // checkAuth emits "checking" and then an authoritative result even for
    // the same account. Neither emission may discard loaded older mail.
    if (boundOwner === owner) return;
    boundOwner = owner;
    revision += 1;
    notices = emptyPage();
    busyId = null;
    olderLoading = false;
    error = "";
    outcome = "";
    // Refresh reads the current inbox synchronously before its first await.
    // Do not subscribe the auth identity effect to inbox changes.
    if (owner) untrack(() => void refresh());
  });

  onMount(() => {
    const refreshOnFocus = () => {
      if (document.visibilityState === "visible") void refresh();
    };
    const poll = window.setInterval(refreshOnFocus, 30_000);
    window.addEventListener("focus", refreshOnFocus);
    return () => {
      window.clearInterval(poll);
      window.removeEventListener("focus", refreshOnFocus);
      revision += 1;
    };
  });
</script>

{#snippet entry(event: PersonalEvent)}
  <li class:unread={event.read_at === null}>
    <strong>{event.circle_name ?? "Gemeinschaft"}</strong>
    <p>{event.content}</p>
    <div class="meta">
      <time datetime={event.created_at}>{formatRecent(event.created_at)}</time>
      {#if event.event_kind === "circle_invited" && !event.actionable}
        <span class="closed">Einladung nicht mehr offen</span>
      {/if}
      {#if event.read_at === null}
        <button
          type="button"
          class="quiet"
          disabled={busyId !== null}
          onclick={() => markRead(event)}>Als gelesen markieren</button
        >
      {/if}
    </div>
    {#if event.actionable && event.circle_id && event.invitation_created_at}
      <div class="actions">
        {#if event.event_kind === "circle_invited"}
          <button
            type="button"
            class="primary"
            disabled={busyId !== null}
            onclick={() => respond(event, "accept")}>Annehmen</button
          >
          <button
            type="button"
            disabled={busyId !== null}
            onclick={() => respond(event, "decline")}>Ablehnen</button
          >
        {:else if event.event_kind === "circle_invitation_sent" && event.target_account_id}
          <button
            type="button"
            disabled={busyId !== null}
            onclick={() => respond(event, "withdraw")}
            >Einladung zurückziehen</button
          >
        {/if}
      </div>
    {/if}
  </li>
{/snippet}

<section
  id="ereignisse"
  aria-label="Mitteilungen"
  aria-busy={loading}
  data-testid="personal-events-inbox"
>
  {#if error}<p role="alert" class="personal-error">{error}</p>{/if}
  <p role="status" class="outcome">{outcome}</p>
  {#if open.length}
    <h2>
      Mitteilungen
      {#if notices.unread_count > 0}
        <span
          class="personal-event-count"
          aria-label={`${notices.unread_count} ungelesene persönliche Mitteilungen`}
          >{notices.unread_count}</span
        >
      {/if}
    </h2>
    <ul>
      {#each open as event (event.id)}{@render entry(event)}{/each}
    </ul>
  {/if}
  {#if earlier.length || notices.has_more}
    <details data-testid="earlier-personal-events">
      <summary>Frühere Mitteilungen</summary>
      <ul>
        {#each earlier as event (event.id)}{@render entry(event)}{/each}
      </ul>
      {#if notices.has_more}
        <button
          type="button"
          class="personal-more"
          disabled={olderLoading}
          onclick={loadOlder}
          >{olderLoading ? "Lade…" : "Ältere Mitteilungen laden"}</button
        >
      {/if}
    </details>
  {/if}
</section>

<style>
  section:has(li) {
    border-bottom: 1px solid var(--panel-border);
    margin-bottom: 0.35rem;
  }
  h2 {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 0;
    padding: 0.5rem 0.7rem 0;
    color: var(--muted);
    font-size: 0.85rem;
    font-weight: 650;
  }
  .personal-event-count {
    box-sizing: border-box;
    min-width: 1.4rem;
    padding: 0.1rem 0.35rem;
    border-radius: 999px;
    background: var(--accent);
    color: var(--bg);
    font-size: 0.75rem;
    text-align: center;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    padding: 0.7rem;
  }
  li + li {
    border-top: 1px solid var(--panel-border);
  }
  li p {
    margin: 0.15rem 0 0;
    overflow-wrap: anywhere;
  }
  .meta {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    min-height: 2rem;
    color: var(--muted);
    font-size: 0.8rem;
  }
  .closed {
    margin-right: auto;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-top: 0.35rem;
  }
  button {
    min-height: 44px;
    padding: 0 1rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 999px;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-weight: 650;
    cursor: pointer;
  }
  .primary {
    border-color: transparent;
    background: var(--accent);
    color: var(--bg);
  }
  .quiet {
    padding: 0;
    border: 0;
    color: var(--accent);
  }
  button:disabled {
    cursor: wait;
    opacity: 0.6;
  }
  summary {
    display: list-item;
    padding: 0.75rem 0.7rem;
    color: var(--muted);
    font-size: 0.85rem;
    font-weight: 650;
    cursor: pointer;
  }
  .personal-more {
    margin: 0.35rem 0.7rem 0.7rem;
  }
  :is(button, summary):focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }
  .personal-error,
  .outcome:not(:empty) {
    margin: 0;
    padding: 0.7rem;
  }
  .outcome:empty {
    margin: 0;
  }
  .personal-error {
    color: var(--danger);
  }
</style>
