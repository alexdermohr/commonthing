<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    conversationHref,
    listConversations,
    newConversationHref,
    type ConversationListItem,
  } from "$lib/api/conversations";
  import {
    getNodeConversation,
    listConversationMessages,
    type ConversationMessage,
  } from "$lib/api/nodeConversation";
  import { navigateSiteLink } from "$lib/stores/siteNavigation";
  import { formatRecent } from "$lib/utils/conversationTime";

  interface Props {
    /** The node whose own and connected conversations are shown. */
    nodeId?: string;
    /** Only explicitly public nodes can be referenced by a new public room. */
    publicNodeTitle?: string;
    conversationId?: string | null;
    /** A closed conversation is read, not begun. */
    readOnly?: boolean;
    heading?: string;
    /** The surrounding tab already names the conversation visibly. */
    headingHidden?: boolean;
    headingLevel?: 2 | 4;
    testId?: string;
  }

  let {
    nodeId = "",
    publicNodeTitle,
    conversationId = null,
    readOnly = false,
    heading = "Gespräch",
    headingHidden = false,
    headingLevel = 4,
    testId = "conversation-preview",
  }: Props = $props();

  const PREVIEW_COUNT = 3;

  let id = $state("");
  let latest: ConversationMessage[] = $state([]);
  let connected: ConversationListItem[] = $state([]);
  let loading = $state(true);
  let error = $state("");
  const controller = new AbortController();
  const { signal } = controller;

  async function load() {
    try {
      id =
        conversationId || (await getNodeConversation(nodeId, signal)).id || "";
      const [messages, related] = await Promise.all([
        listConversationMessages(id, null, signal),
        // The connected rooms are an addition; the conversation opens without.
        nodeId
          ? listConversations({ nodeId, limit: 5, signal }).catch(() => null)
          : null,
      ]);
      latest = messages.items
        .filter((message) => !message.deleted_at)
        .slice(-PREVIEW_COUNT);
      connected = (related?.items ?? []).filter((item) => item.id !== id);
    } catch (cause) {
      if (signal.aborted) return;
      console.error(cause);
      error = "Das Gespräch kann gerade nicht geladen werden.";
    } finally {
      loading = false;
    }
  }

  onMount(() => void load());
  onDestroy(() => controller.abort());
</script>

{#snippet link(href: string, label: string, primary = false)}
  <a
    class:primary
    {href}
    onclick={(event) => void navigateSiteLink(event, href)}>{label}</a
  >
{/snippet}

<section class="preview" aria-label={heading} data-testid={testId}>
  <h4 class="heading" class:sr-only={headingHidden} aria-level={headingLevel}>
    {heading}
  </h4>
  {#if error}<p class="error" role="alert">{error}</p>
  {:else if loading}<p class="muted" role="status">Lade Gespräch…</p>
  {:else if latest.length === 0}<p class="muted">Noch keine Beiträge.</p>
  {:else}
    <ol aria-label="Neueste Beiträge">
      {#each latest as message (message.id)}
        <li>
          <span class="meta"
            ><strong>{message.author_title}</strong>
            <time datetime={message.created_at}
              >{formatRecent(message.created_at)}</time
            ></span
          >
          <span class="excerpt">{message.content}</span>
        </li>
      {/each}
    </ol>
  {/if}
  {#if id}
    {@render link(
      conversationHref(id),
      latest.length || readOnly || (nodeId && !publicNodeTitle)
        ? "Gespräch öffnen"
        : "Gespräch beginnen",
      true,
    )}
  {/if}

  {#if nodeId && !loading}
    {#if connected.length}
      <h5>Verbundene Gespräche</h5>
      <ul>
        {#each connected as item (item.id)}
          <li>
            {@render link(conversationHref(item.id), item.title ?? "Gespräch")}
          </li>
        {/each}
      </ul>
    {/if}
    {#if publicNodeTitle}
      {@render link(
        newConversationHref({ id: nodeId, title: publicNodeTitle }),
        "Weiteres Gespräch beginnen",
      )}
    {/if}
  {/if}
</section>

<style>
  .preview {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.9rem;
  }
  .heading,
  h5,
  p {
    margin: 0;
  }
  .heading {
    font-size: 1rem;
    line-height: 1.35;
  }
  h5 {
    margin-top: 0.5rem;
    font-size: 0.95rem;
  }
  ol,
  ul {
    display: grid;
    gap: 0.9rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  ul {
    gap: 0;
  }
  .meta {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 0.75rem;
    font-size: 0.9rem;
  }
  .excerpt {
    display: -webkit-box;
    overflow: hidden;
    overflow-wrap: anywhere;
    line-height: 1.5;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
  }
  time,
  .muted {
    color: var(--muted);
  }
  .error {
    color: var(--danger);
  }
  a {
    display: inline-flex;
    align-items: center;
    width: fit-content;
    min-height: 44px;
    color: var(--accent);
    font-weight: 650;
    overflow-wrap: anywhere;
    text-decoration: none;
  }
  a:hover {
    text-decoration: underline;
  }
  a:focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }
  .primary {
    box-sizing: border-box;
    justify-content: center;
    width: 100%;
    padding: 0.55rem 1rem;
    border-radius: 999px;
    background: var(--accent);
    color: var(--panel-solid);
  }
</style>
