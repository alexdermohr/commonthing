<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { forgetDraft, keepDraft, readDraft } from "$lib/api/conversationDrafts";
  import type {
    ConversationMessage,
    MessagePurpose,
    MessageReferenceInput,
    ReferenceKind,
  } from "$lib/api/nodeConversation";

  export interface Contribution {
    content: string;
    purpose?: MessagePurpose;
    references?: MessageReferenceInput[];
  }

  interface Target {
    kind: ReferenceKind;
    message_id: string;
    /** The version on screen when the author chose to refer to it. */
    revision: number;
    author_title: string;
    /** Never stored with the draft; unknown until the target is loaded. */
    content?: string | null;
  }

  interface Draft {
    content: string;
    purpose: MessagePurpose | null;
    target: Target | null;
    operation: { key: string; request: string };
  }

  interface Props {
    accountId: string;
    conversationId: string;
    onpost: (contribution: Contribution, key: string) => Promise<boolean>;
    /** The room closed meanwhile; what was written can still be copied. */
    readOnly?: boolean;
    /** Tells the room that unsent text would be lost without this field. */
    drafted?: boolean;
  }

  let {
    accountId,
    conversationId,
    onpost,
    readOnly = false,
    drafted = $bindable(false),
  }: Props = $props();

  // The room makes a new field for another account; an answer that arrives
  // later still belongs to this one.
  const owner = untrack(() => accountId);
  const slot = untrack(() => conversationId);
  const kept = readDraft<Draft>(owner, slot);
  let draft = $state(kept?.content ?? "");
  let purpose = $state<MessagePurpose | null>(kept?.purpose ?? null);
  let choosing = $state(!!kept?.purpose);
  let target = $state<Target | null>(kept?.target ?? null);
  let posting = $state(false);
  let input: HTMLTextAreaElement | undefined = $state();
  // Kept with the text: a retry after a reload must not post twice either.
  let operation = kept?.operation ?? { key: "", request: "" };
  let left = false;
  onDestroy(() => (left = true));
  $effect(() => {
    // Stored first: a closed room asks the store whether to keep this field.
    save();
    drafted = !!draft.trim();
  });

  function current(): Draft {
    return {
      content: draft,
      purpose,
      target: target && { ...target, content: undefined },
      operation,
    };
  }

  function save() {
    keepDraft(owner, slot, draft.trim() ? current() : null);
  }

  export async function refer(
    kind: ReferenceKind,
    message: ConversationMessage,
  ) {
    target = {
      kind,
      message_id: message.id,
      revision: message.revision,
      author_title: message.author_title,
      content: message.content,
    };
    await tick();
    input?.focus();
  }

  /** A removed contribution must not stay readable in the open reference. */
  export function follow(changed: ConversationMessage[]) {
    const current = changed.find(({ id }) => id === target?.message_id);
    if (!target || !current) return;
    if (current.deleted_at) target.content = null;
    else if (
      target.content === undefined &&
      current.revision === target.revision
    )
      target.content = current.content;
  }

  function reset() {
    draft = "";
    purpose = null;
    choosing = false;
    target = null;
    operation = { key: "", request: "" };
  }

  async function submit() {
    const content = draft.trim();
    if (!content || posting || readOnly) return;
    const contribution: Contribution = {
      content,
      ...(purpose ? { purpose } : {}),
      ...(target
        ? {
            references: [
              {
                kind: target.kind,
                message_id: target.message_id,
                revision: target.revision,
              },
            ],
          }
        : {}),
    };
    // The same contribution keeps its key, so a retry never posts twice.
    const request = JSON.stringify(contribution);
    if (operation.request !== request)
      operation = { key: crypto.randomUUID(), request };
    save();
    const sent = current();
    posting = true;
    try {
      if (await onpost(contribution, operation.key)) {
        // Whoever came back meanwhile may already be writing something new.
        if (left) return forgetDraft(owner, slot, sent);
        if (draft.trim() === content) reset();
        else operation = { key: "", request: "" };
        save();
      }
    } finally {
      posting = false;
    }
  }

  function keydown(event: KeyboardEvent) {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      void submit();
    }
  }
</script>

{#snippet choice(value: MessagePurpose, label: string)}
  <button
    type="button"
    class="choice"
    aria-pressed={purpose === value}
    onclick={() => (purpose = purpose === value ? null : value)}
    >{label}</button
  >
{/snippet}

{#if target && !readOnly}
  <div class="target">
    <p>
      <strong
        >{target.kind === "wendet_ein_gegen" ? "Einwand gegen" : "Antwort an"}
        {target.author_title}</strong
      >
      {#if target.content !== undefined}<span
          >{target.content ?? "Der Beitrag wurde entfernt."}</span
        >{/if}
    </p>
    <button
      type="button"
      class="icon"
      aria-label="Bezug aufheben"
      onclick={() => {
        target = null;
        input?.focus();
      }}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true"
        ><path d="M6 6l12 12M18 6L6 18" /></svg
      >
    </button>
  </div>
{/if}
{#if choosing && !readOnly}
  <div class="choices" role="group" aria-label="Beitrag kennzeichnen">
    {@render choice("frage", "Als Frage")}
    {@render choice("quelle", "Als Quelle")}
  </div>
{/if}
<form
  class:closed={readOnly}
  onsubmit={(event) => {
    event.preventDefault();
    void submit();
  }}
>
  {#if !readOnly}
    <button
      type="button"
      class="icon"
      aria-label="Beitrag kennzeichnen"
      aria-expanded={choosing}
      onclick={() => {
        choosing = !choosing;
        if (!choosing) purpose = null;
      }}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true"
        ><path d="M12 5v14M5 12h14" /></svg
      >
    </button>
  {/if}
  <label class:visually-hidden={!readOnly} class="unsent" for="room-draft"
    >{readOnly ? "Ungesendeter Entwurf zum Kopieren" : "Neuer Beitrag"}</label
  >
  <textarea
    bind:this={input}
    id="room-draft"
    maxlength="4000"
    rows="1"
    placeholder={target?.kind === "wendet_ein_gegen"
      ? "Was spricht dagegen?"
      : "Schreibe einen Beitrag…"}
    title="Mit Strg und Eingabetaste veröffentlichen"
    required
    readonly={readOnly}
    bind:value={draft}
    onkeydown={keydown}
  ></textarea>
  {#if !readOnly}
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
  {:else}
    <button type="button" class="wg-button discard" onclick={reset}
      >Entwurf verwerfen</button
    >
  {/if}
</form>

<style>
  form {
    display: flex;
    align-items: flex-end;
    gap: 0.25rem;
    padding: 0.25rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 24px;
    background: var(--panel-solid);
  }
  form.closed {
    flex-direction: column;
    align-items: stretch;
    padding: 0.6rem 1rem;
    border-radius: 14px;
  }
  form.closed .unsent {
    color: var(--muted);
    font-size: 0.85rem;
  }
  .discard {
    align-self: flex-end;
    min-height: 44px;
  }
  form:has(textarea:focus-visible) {
    outline: 3px solid var(--accent);
    outline-offset: 1px;
  }
  textarea {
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
  textarea::placeholder {
    color: var(--muted);
  }
  button {
    font: inherit;
    cursor: pointer;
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
    color: var(--muted);
  }
  .icon:hover {
    background: var(--accent-soft);
  }
  .icon[aria-expanded="true"] svg {
    transform: rotate(45deg);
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
  .target {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-bottom: 0.5rem;
    padding-left: 0.8rem;
    border-left: 3px solid var(--accent);
    font-size: 0.9rem;
  }
  .target p {
    display: grid;
    flex: 1;
    min-width: 0;
    margin: 0;
  }
  .target span {
    overflow: hidden;
    color: var(--muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-bottom: 0.5rem;
  }
  .choice {
    min-height: 44px;
    padding: 0 1rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 999px;
    background: transparent;
    color: var(--text);
  }
  .choice[aria-pressed="true"] {
    border-color: var(--accent);
    background: var(--accent-soft);
    font-weight: 650;
  }
  button:focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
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
</style>
