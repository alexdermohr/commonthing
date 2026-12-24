<script lang="ts">
  import { tick, untrack } from "svelte";
  import {
    forgetDraft,
    keepDraft,
    readDraft,
  } from "$lib/api/conversationDrafts";
  import {
    listMessageRevisions,
    type ConversationMessage,
    type MessagePurpose,
    type MessageReference,
    type MessageRevision,
    type ReferenceKind,
  } from "$lib/api/nodeConversation";
  import { formatRecent, formatTime } from "$lib/utils/conversationTime";
  import { linkedText } from "$lib/utils/linkedText";

  interface Props {
    message: ConversationMessage;
    /** Whose unsaved changes are kept; the room renews this for another account. */
    accountId: string | null;
    /** The author line repeats what is right above and is only read aloud. */
    continues: boolean;
    own: boolean;
    mayWrite: boolean;
    mayRemove: boolean;
    signedIn: boolean;
    mayPropose: boolean;
    busy: boolean;
    onrefer: (kind: ReferenceKind) => void;
    onjump: (messageId: string) => void;
    onsave: (content: string) => Promise<boolean>;
    onmark: (purpose: MessagePurpose | null) => Promise<boolean>;
    onpropose: (source: HTMLElement) => void;
    onremove: (source: HTMLElement) => void;
    oncopylink: () => Promise<string>;
  }

  let {
    message,
    accountId,
    continues,
    own,
    mayWrite,
    mayRemove,
    signedIn,
    mayPropose,
    busy,
    onrefer,
    onjump,
    onsave,
    onmark,
    onpropose,
    onremove,
    oncopylink,
  }: Props = $props();

  const PURPOSES: Record<MessagePurpose, string> = {
    frage: "Frage",
    quelle: "Quelle",
  };

  let actionsOpen = $state(false);
  let editing = $state(false);
  let editDraft = $state("");
  let editedRevision = $state(0);
  let editor: HTMLTextAreaElement | undefined = $state();
  let menu: HTMLButtonElement | undefined = $state();
  let revisions = $state<MessageRevision[] | null>(null);
  let revisionsOpen = $state(false);
  let revisionsNotice = $state("");
  let notice = $state("");

  let earlier = $derived(
    (revisions ?? []).filter((item) => item.revision < message.revision),
  );

  function referenceLabel(reference: MessageReference): string {
    return reference.kind === "wendet_ein_gegen"
      ? `Einwand gegen ${reference.author_title}`
      : `Bezug auf ${reference.author_title}`;
  }

  interface Edit {
    content: string;
    revision: number;
  }

  const owner = untrack(() => accountId);
  const slot = untrack(() => `edit:${message.id}`);
  let restored = false;

  // Unsaved changes survive a reload, like an unsent contribution does.
  $effect(() => {
    if (!own || !owner) return;
    if (message.deleted_at) return keepDraft(owner, slot, null);
    if (restored || !mayWrite) return;
    restored = true;
    const kept = readDraft<Edit>(owner, slot);
    if (!kept) return;
    editDraft = kept.content;
    editedRevision = kept.revision;
    editing = true;
  });

  function currentEdit(): Edit {
    return { content: editDraft, revision: editedRevision };
  }

  function keepEdit() {
    if (owner)
      keepDraft(
        owner,
        slot,
        editDraft.trim() && editDraft !== message.content
          ? currentEdit()
          : null,
      );
  }

  async function beginEdit() {
    editDraft = message.content ?? "";
    editedRevision = message.revision;
    editing = true;
    actionsOpen = false;
    await tick();
    editor?.focus();
  }

  function cancelEdit() {
    if (owner) keepDraft(owner, slot, null);
    void endEdit();
  }

  async function endEdit() {
    editing = false;
    await tick();
    menu?.focus();
  }

  async function saveEdit() {
    const content = editDraft.trim();
    if (!content) return;
    const sent = currentEdit();
    if (await onsave(content)) {
      // Whoever left and came back may already be changing the text again.
      if (owner) forgetDraft(owner, slot, sent);
      revisions = null;
      revisionsOpen = false;
      if (editDraft === sent.content) return endEdit();
      editedRevision = message.revision;
      keepEdit();
    }
  }

  async function mark(purpose: MessagePurpose | null) {
    if (await onmark(purpose)) actionsOpen = false;
  }

  function refer(kind: ReferenceKind) {
    actionsOpen = false;
    onrefer(kind);
  }

  async function toggleRevisions() {
    revisionsOpen = !revisionsOpen;
    if (!revisionsOpen) return;
    revisionsNotice = "Fassungen werden geladen…";
    try {
      revisions = (
        await listMessageRevisions(message.conversation_id, message.id)
      ).items;
      revisionsNotice = "";
    } catch (cause) {
      console.error(cause);
      revisionsNotice = "Die Fassungen können gerade nicht geladen werden.";
    }
  }
</script>

<div class="meta" class:visually-hidden={continues}>
  <strong>{message.author_title}</strong>
  <time datetime={message.created_at}>{formatTime(message.created_at)}</time>
  {#if message.purpose}<span class="mark">{PURPOSES[message.purpose]}</span
    >{/if}
  {#if message.revised_at && !message.deleted_at}
    <button
      type="button"
      class="text"
      aria-expanded={revisionsOpen}
      onclick={() => void toggleRevisions()}>bearbeitet</button
    >
  {/if}
</div>

{#each message.references as reference (reference.kind + reference.message_id)}
  <div class="reference">
    <span
      >{referenceLabel(reference)}{#if reference.state === "changed"}<span
          class="state">, seitdem geändert</span
        >{/if}</span
    >
    {#if reference.state === "removed"}
      <span class="state">Der Beitrag wurde entfernt.</span>
    {:else}
      <button
        type="button"
        class="quote"
        onclick={() => onjump(reference.message_id)}
        ><span class="visually-hidden"
          >Zum Beitrag von {reference.author_title}:
        </span>{reference.excerpt ??
          "Der damalige Wortlaut ist nicht erhalten."}</button
      >
    {/if}
  </div>
{/each}

{#if message.deleted_at}
  <p class="tombstone">
    {message.removed_by === "administration"
      ? "Beitrag durch die Administration entfernt."
      : "Beitrag entfernt."}
  </p>
{:else if editing}
  <form
    class="edit"
    onsubmit={(event) => {
      event.preventDefault();
      void saveEdit();
    }}
  >
    <label class="visually-hidden" for={`edit-${message.id}`}
      >Beitrag bearbeiten</label
    >
    <textarea
      bind:this={editor}
      class="wg-control"
      id={`edit-${message.id}`}
      maxlength="4000"
      rows="4"
      required
      aria-describedby={`edit-hint-${message.id}`}
      bind:value={editDraft}
      oninput={keepEdit}></textarea>
    <div role="status">
      {#if message.revision !== editedRevision}
        <p class="hint">
          Der Beitrag wurde inzwischen geändert. Speichern ersetzt diese
          Fassung:
        </p>
        <p class="former">{message.content}</p>
      {/if}
    </div>
    <p class="hint" id={`edit-hint-${message.id}`}>
      Die bisherige Fassung bleibt für alle lesbar.
    </p>
    <div class="wg-actions">
      <button
        type="button"
        class="wg-button wg-button--secondary"
        onclick={cancelEdit}>Abbrechen</button
      >
      <button
        type="submit"
        class="wg-button wg-button--primary"
        disabled={busy || !editDraft.trim()}
        >{busy ? "Speichert…" : "Änderung speichern"}</button
      >
    </div>
  </form>
{:else}
  <div class="passage">
    <p class="content">
      {#each linkedText(message.content ?? "") as part, index (index)}{#if part.href}<a
            href={part.href}
            target="_blank"
            rel="noopener noreferrer nofollow">{part.text}</a
          >{:else}{part.text}{/if}{/each}
    </p>
    {#if signedIn}
      <button
        bind:this={menu}
        type="button"
        class="icon more"
        aria-label={`Aktionen für Beitrag von ${message.author_title}, ${formatTime(message.created_at)}`}
        aria-expanded={actionsOpen}
        onclick={() => {
          actionsOpen = !actionsOpen;
          notice = "";
        }}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"
          ><path d="M5 12h.01M12 12h.01M19 12h.01" /></svg
        >
      </button>
    {/if}
  </div>
  {#if actionsOpen}
    <div class="actions">
      {#if mayWrite}
        <button type="button" onclick={() => refer("verweist_auf")}
          >Antworten</button
        >
        <button type="button" onclick={() => refer("wendet_ein_gegen")}
          >Einwand erheben</button
        >
      {/if}
      {#if mayPropose}
        <button
          type="button"
          onclick={(event) => onpropose(event.currentTarget)}
          >Als Antrag stellen</button
        >
      {/if}
      {#if own && mayWrite}
        <button type="button" onclick={() => void beginEdit()}
          >Bearbeiten</button
        >
        {#if message.purpose}
          <button type="button" disabled={busy} onclick={() => void mark(null)}
            >Nicht mehr als {PURPOSES[message.purpose]} zeigen</button
          >
        {:else}
          <button
            type="button"
            disabled={busy}
            onclick={() => void mark("frage")}>Als Frage zeigen</button
          >
          <button
            type="button"
            disabled={busy}
            onclick={() => void mark("quelle")}>Als Quelle zeigen</button
          >
        {/if}
      {/if}
      <button
        type="button"
        onclick={() => void oncopylink().then((text) => (notice = text))}
        >Link kopieren</button
      >
      {#if mayRemove}
        <button
          type="button"
          class="danger"
          disabled={busy}
          onclick={(event) => onremove(event.currentTarget)}
          >{busy ? "Einen Moment…" : "Entfernen"}</button
        >
      {/if}
    </div>
    <p class="hint" role="status">{notice}</p>
  {/if}
{/if}

{#if revisionsOpen && !message.deleted_at}
  <div class="revisions" aria-live="polite">
    {#if revisionsNotice}
      <p class="hint">{revisionsNotice}</p>
    {:else if earlier.length}
      <ol aria-label="Frühere Fassungen">
        {#each earlier as item (item.revision)}
          <li>
            <span class="hint"
              >Fassung {item.revision}, {formatRecent(item.created_at)}</span
            >
            <span class="former">{item.content}</span>
          </li>
        {/each}
      </ol>
    {:else}
      <p class="hint">
        Dieser Beitrag wurde geändert, bevor Fassungen aufbewahrt wurden.
      </p>
    {/if}
  </div>
{/if}

<style>
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 0.6rem;
    margin-bottom: 0.2rem;
    font-size: 0.92rem;
  }
  time,
  .hint,
  .state,
  .tombstone,
  .text {
    color: var(--muted);
    font-size: 0.85rem;
  }
  .mark {
    padding: 0.05rem 0.55rem;
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--text);
    font-size: 0.8rem;
    font-weight: 650;
  }
  button {
    font: inherit;
    cursor: pointer;
  }
  .text {
    position: relative;
    padding: 0;
    border: 0;
    background: transparent;
    font-size: 0.85rem;
    text-decoration: underline;
    text-underline-offset: 0.2em;
  }
  /* A small word with a full-size touch area. */
  .text::after {
    position: absolute;
    inset: -0.85rem -0.5rem;
    content: "";
  }
  .reference {
    display: grid;
    gap: 0.1rem;
    margin-block: 0.3rem 0.5rem;
    padding-left: 0.8rem;
    border-left: 3px solid var(--panel-border-strong);
    font-size: 0.88rem;
  }
  .quote {
    display: -webkit-box;
    overflow: hidden;
    padding: 0.15rem 0;
    border: 0;
    background: transparent;
    color: var(--muted);
    line-height: 1.45;
    overflow-wrap: anywhere;
    text-align: left;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  .quote:hover {
    color: var(--text);
    text-decoration: underline;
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
  .content a {
    color: var(--accent);
  }
  .icon {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 44px;
    height: 44px;
    margin-block: -0.55rem;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--muted);
  }
  .icon:hover {
    background: var(--accent-soft);
  }
  svg {
    width: 22px;
    height: 22px;
    fill: none;
    stroke: currentColor;
    stroke-linecap: round;
    stroke-width: 3;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0 1.25rem;
    margin-top: 0.4rem;
  }
  .actions button {
    min-height: 44px;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--accent);
    font-weight: 650;
  }
  .actions button:hover {
    text-decoration: underline;
  }
  .actions .danger {
    color: var(--danger);
  }
  .hint {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .hint:empty {
    display: none;
  }
  .tombstone {
    margin: 0;
    font-size: 1rem;
    font-style: italic;
  }
  .edit {
    display: grid;
    gap: 0.6rem;
  }
  .revisions {
    margin-top: 0.7rem;
    padding-left: 0.8rem;
    border-left: 3px solid var(--panel-border);
  }
  .revisions ol {
    display: grid;
    gap: 0.8rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .revisions li {
    display: grid;
    gap: 0.1rem;
  }
  .former {
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  :is(button, a):focus-visible {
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
  /* A quiet page: actions appear where the pointer or focus is. */
  @media (min-width: 720px) and (hover: hover) {
    .more {
      opacity: 0;
    }
    :global(li:is(:hover, :focus-within)) > .passage .more,
    .more[aria-expanded="true"] {
      opacity: 1;
    }
  }
</style>
