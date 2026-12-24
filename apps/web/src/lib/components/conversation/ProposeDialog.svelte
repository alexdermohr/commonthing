<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import {
    createSachProposal,
    GovernanceApiError,
    type Proposal,
  } from "$lib/api/governance";
  import {
    listConversationMessages,
    type ConversationMessage,
  } from "$lib/api/nodeConversation";
  import { repeatableKeys } from "$lib/utils/operationKey";

  interface Props {
    conversationId: string;
    /** The contribution the proposal takes up, if it starts from one. */
    message: ConversationMessage | null;
    /** Contributions removed while the room is open, whatever it shows. */
    removedIds: string[];
    /** The center that decides, where the conversation belongs to one. */
    centerId: string | null;
    /** The entry on the map that the conversation belongs to. */
    nodeId: string | null;
    onclose: () => void;
  }

  let {
    conversationId,
    message,
    removedIds,
    centerId,
    nodeId,
    onclose,
  }: Props = $props();

  // The API accepts 20 contributions; one of them is the contribution itself.
  const MAX_OBJECTIONS = 19;

  let dialog: HTMLDialogElement | undefined = $state();
  let title = $state("");
  let summary = $state("");
  let objections = $state<ConversationMessage[]>([]);
  let chosen = $state<string[]>([]);
  let loading = $state(false);
  let objectionsMissing = $state(false);
  let submitting = $state(false);
  let error = $state("");
  let removed = $derived(new Set(removedIds));
  let messageRemoved = $derived(!!message && removed.has(message.id));
  let offered = $derived(objections.filter((item) => !removed.has(item.id)));
  const { keyFor } = repeatableKeys();
  const controller = new AbortController();

  /** Newest objections first, straight from the conversation. */
  async function loadObjections(target: string) {
    loading = true;
    try {
      const found: ConversationMessage[] = [];
      let cursor: string | null = null;
      do {
        const page = await listConversationMessages(
          conversationId,
          cursor,
          controller.signal,
          "einwand",
        );
        found.unshift(
          ...page.items.filter(
            (item) =>
              !item.deleted_at &&
              item.references.some(
                (reference) =>
                  reference.kind === "wendet_ein_gegen" &&
                  reference.message_id === target,
              ),
          ),
        );
        cursor = page.page.next_cursor;
      } while (cursor && found.length < MAX_OBJECTIONS);
      objections = found.slice(-MAX_OBJECTIONS);
      chosen = objections.map((item) => item.id);
    } catch (cause) {
      if (controller.signal.aborted) return;
      console.error(cause);
      objectionsMissing = true;
    } finally {
      loading = false;
    }
  }

  function describe(cause: unknown): string {
    if (cause instanceof GovernanceApiError) {
      if (cause.code === "center_unavailable")
        return "Für dieses Gespräch steht nicht fest, welches Zentrum entscheidet. Stelle den Antrag im Webrat des Zentrums. Dein Text bleibt hier erhalten.";
      if (cause.code === "node_not_found")
        return "Der Eintrag auf der Karte ist nicht mehr öffentlich.";
      if (cause.status === 401) return "Bitte melde dich erneut an.";
      if (cause.status === 403)
        return "Sachanträge können nur Weber stellen.";
      if (cause.status === 404)
        return "Dieses Gespräch oder sein Eintrag ist nicht mehr öffentlich.";
      if (cause.status === 409)
        return "Ein genannter Beitrag wurde inzwischen entfernt. Sobald das Gespräch den neuen Stand zeigt, kannst du es erneut versuchen.";
    }
    return "Der Antrag konnte nicht gestellt werden. Dein Text bleibt erhalten.";
  }

  async function submit() {
    if (submitting || loading || !title.trim()) return;
    submitting = true;
    error = "";
    const named = offered.filter((item) => chosen.includes(item.id));
    const from = message && !messageRemoved ? [message] : [];
    const source = {
      conversation_id: conversationId,
      references: [...from, ...named].map((item) => ({
        message_id: item.id,
        // The version that was on screen when the proposal was written.
        revision: item.revision,
      })),
    };
    let created: Proposal;
    try {
      created = await createSachProposal(
        title,
        summary,
        centerId ?? undefined,
        nodeId ?? undefined,
        source,
        keyFor([title.trim(), summary.trim(), centerId, nodeId, source]),
      );
    } catch (cause) {
      error = describe(cause);
      return;
    } finally {
      submitting = false;
    }
    if (controller.signal.aborted) return;
    dialog?.close();
    await goto(`/antraege?id=${encodeURIComponent(created.id)}`);
  }

  onMount(() => {
    dialog?.showModal();
    if (message) void loadObjections(message.id);
    return () => controller.abort();
  });
</script>

<dialog
  bind:this={dialog}
  aria-labelledby="propose-title"
  data-testid="propose-dialog"
  {onclose}
>
  <form
    class="wg-stack"
    onsubmit={(event) => {
      event.preventDefault();
      void submit();
    }}
  >
    <h2 id="propose-title">Sachantrag stellen</h2>
    <p class="hint">
      Der Antrag liegt sieben Tage offen und bekommt ein eigenes Gespräch. Er
      verweist auf dieses hier.
    </p>
    {#if messageRemoved}
      <p class="hint" role="status">
        Der aufgegriffene Beitrag wurde entfernt. Der Antrag verweist nur noch
        auf das Gespräch.
      </p>
    {:else if message}
      <blockquote>
        <span class="hint">Aufgegriffen von {message.author_title}</span>
        <span class="quote">{message.content}</span>
      </blockquote>
    {/if}
    <div class="wg-field">
      <label class="wg-label" for="propose-subject">Was soll gelten?</label>
      <!-- svelte-ignore a11y_autofocus -->
      <input
        class="wg-control"
        id="propose-subject"
        maxlength="200"
        autocomplete="off"
        required
        autofocus
        bind:value={title}
      />
    </div>
    <div class="wg-field">
      <label class="wg-label" for="propose-summary"
        >Begründung (freiwillig)</label
      >
      <textarea
        class="wg-control"
        id="propose-summary"
        maxlength="2000"
        rows="3"
        bind:value={summary}
      ></textarea>
    </div>
    {#if offered.length}
      <fieldset>
        <legend class="wg-label">Einwände, die der Antrag nennt</legend>
        {#each offered as item (item.id)}
          <label class="objection">
            <input type="checkbox" value={item.id} bind:group={chosen} />
            <span
              ><strong>{item.author_title}</strong>
              <span class="quote">{item.content}</span></span
            >
          </label>
        {/each}
      </fieldset>
    {:else if loading}
      <p class="hint" role="status">Einwände werden gesucht…</p>
    {:else if objectionsMissing}
      <p class="hint" role="status">
        Einwände konnten nicht geladen werden und werden im Antrag nicht
        genannt.
      </p>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="wg-actions">
      <button
        type="button"
        class="wg-button wg-button--secondary"
        onclick={() => dialog?.close()}>Abbrechen</button
      >
      <button
        type="submit"
        class="wg-button wg-button--primary"
        disabled={submitting || loading || !title.trim()}
        >{submitting ? "Wird gestellt…" : "Antrag stellen"}</button
      >
    </div>
  </form>
</dialog>

<style>
  dialog {
    width: min(34rem, calc(100vw - 2rem));
    max-height: calc(100dvh - 2rem);
    overflow-y: auto;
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
  h2,
  p,
  blockquote {
    margin: 0;
    line-height: 1.55;
  }
  h2 {
    font-size: 1.2rem;
  }
  blockquote {
    display: grid;
    gap: 0.15rem;
    padding-left: 0.9rem;
    border-left: 3px solid var(--accent);
  }
  .hint {
    color: var(--muted);
    font-size: 0.9rem;
  }
  .quote {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow-wrap: anywhere;
  }
  fieldset {
    display: grid;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  .objection {
    display: grid;
    grid-template-columns: auto 1fr;
    align-items: start;
    gap: 0.7rem;
    min-height: 44px;
    padding-block: 0.6rem;
    line-height: 1.5;
    cursor: pointer;
  }
  .objection input {
    width: 1.25rem;
    height: 1.25rem;
    margin: 0.1rem 0 0;
    accent-color: var(--accent);
  }
  .objection input:focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }
  .error {
    color: var(--danger);
  }
</style>
