<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { authStore } from "$lib/auth/store";
  import {
    conversationHref,
    createConversation,
    type NodeReference,
  } from "$lib/api/conversations";
  import { forgetDraft, keepDraft, readDraft } from "$lib/api/conversationDrafts";
  import { NodeConversationApiError } from "$lib/api/nodeConversation";
  import NodePicker from "./NodePicker.svelte";

  function requestedNode(): NodeReference | null {
    const id = page.url.searchParams.get("knoten");
    if (!id) return null;
    return { id, title: page.url.searchParams.get("titel") || "Eintrag" };
  }

  interface Draft {
    title: string;
    content: string;
    node: NodeReference | null;
    operation: { key: string; request: string };
  }

  // A draft belongs to the place it was begun from.
  const slot = `neu:${requestedNode()?.id ?? ""}`;
  let accountId = $derived(
    $authStore.authenticated ? $authStore.account_id : undefined,
  );
  let title = $state("");
  let content = $state("");
  let node: NodeReference | null = $state(requestedNode());
  let saving = $state(false);
  let error = $state("");
  let authChecked = $state(false);
  let titleInput: HTMLInputElement | undefined = $state();
  let operation = { key: "", request: "" };
  let left = false;

  let owner: string | undefined;

  function current(): Draft {
    return { title, content, node, operation };
  }

  function save() {
    if (owner)
      keepDraft(
        owner,
        slot,
        title.trim() || content.trim() ? current() : null,
      );
  }

  function describe(cause: unknown): string {
    if (cause instanceof NodeConversationApiError) {
      if (cause.status === 401) return "Bitte melde dich erneut an.";
      if (cause.code === "related_node_not_found")
        return "Dieser Eintrag ist nicht öffentlich und kann nicht verbunden werden. Löse die Verbindung oder wähle einen anderen.";
      if (cause.code === "conversation_create_rate_limited")
        return "Du hast in der letzten Stunde schon zehn Gespräche begonnen. Bitte versuche es später erneut.";
    }
    return "Das Gespräch konnte nicht begonnen werden. Dein Text bleibt erhalten.";
  }

  async function submit() {
    if (saving || !title.trim()) return;
    saving = true;
    error = "";
    const input = {
      title: title.trim(),
      ...(content.trim() ? { content: content.trim() } : {}),
      ...(node ? { related_node_id: node.id } : {}),
    };
    // The same text keeps its key, so a retry never opens a second room.
    const request = JSON.stringify(input);
    if (operation.request !== request) {
      operation = { key: crypto.randomUUID(), request };
    }
    save();
    const author = owner;
    const sent = current();
    try {
      const created = await createConversation(input, operation.key);
      if (author) forgetDraft(author, slot, sent);
      if (!left) await goto(conversationHref(created.id), { replaceState: true });
    } catch (cause) {
      error = describe(cause);
    } finally {
      saving = false;
    }
  }

  onMount(async () => {
    await authStore.checkAuth();
    authChecked = true;
  });
  onDestroy(() => (left = true));
  $effect(() => titleInput?.focus());
  $effect(() => {
    if (!authChecked || !accountId) return;
    if (owner !== accountId) {
      // Text never passes from one account to another.
      owner = accountId;
      ({ title, content, node, operation } = readDraft<Draft>(
        accountId,
        slot,
      ) ?? {
        title: "",
        content: "",
        node: requestedNode(),
        operation: { key: "", request: "" },
      });
    }
    save();
  });
</script>

<main class="wg-page wg-page--paper" data-testid="new-conversation-page">
  <div class="wg-page__shell shell">
    <h1>Gespräch beginnen</h1>
    {#if !authChecked}
      <p class="wg-state wg-state--muted" role="status">Einen Moment…</p>
    {:else if !$authStore.authenticated}
      <div class="wg-state wg-stack">
        <p>Zum Schreiben brauchst du eine Garnrolle.</p>
        <a href="/login">Anmelden</a>
      </div>
    {:else}
      <form
        class="wg-stack"
        onsubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <div class="wg-field">
          <label class="wg-label" for="conversation-title">Worum geht es?</label
          >
          <input
            bind:this={titleInput}
            class="wg-control title"
            id="conversation-title"
            maxlength="160"
            autocomplete="off"
            required
            bind:value={title}
          />
        </div>
        <div class="wg-field">
          <label class="wg-label" for="conversation-opening"
            >Dein erster Beitrag (freiwillig)</label
          >
          <textarea
            class="wg-control"
            id="conversation-opening"
            maxlength="4000"
            rows="6"
            bind:value={content}
          ></textarea>
        </div>
        <NodePicker bind:value={node} />
        {#if error}<p class="wg-state wg-state--error" role="alert">
            {error}
          </p>{/if}
        <div class="wg-actions">
          <p>Das Gespräch ist öffentlich lesbar.</p>
          <button
            type="submit"
            class="wg-button wg-button--primary"
            disabled={saving || !title.trim()}
            >{saving ? "Wird begonnen…" : "Beginnen"}</button
          >
        </div>
      </form>
    {/if}
  </div>
</main>

<style>
  .shell {
    max-width: 44rem;
  }
  h1 {
    margin: 0.5rem 0 1.5rem;
    font-size: clamp(1.8rem, 6vw, 2.6rem);
    line-height: 1.1;
    letter-spacing: -0.02em;
  }
  form {
    gap: 1.5rem;
  }
  .title {
    font-size: 1.25rem;
  }
  .wg-actions p {
    margin: 0 auto 0 0;
    color: var(--muted);
    font-size: 0.92rem;
  }
  @media (max-width: 560px) {
    .wg-actions {
      flex-wrap: wrap;
    }
  }
</style>
