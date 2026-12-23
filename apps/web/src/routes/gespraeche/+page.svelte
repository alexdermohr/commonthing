<script lang="ts">
  import { page } from "$app/state";
  import "$lib/styles/page-system.css";
  import SiteNavigation from "$lib/components/SiteNavigation.svelte";
  import ConversationList from "$lib/components/conversation/ConversationList.svelte";
  import ConversationRoom from "$lib/components/conversation/ConversationRoom.svelte";
  import NewConversation from "$lib/components/conversation/NewConversation.svelte";

  let conversationId = $derived(page.url.searchParams.get("id"));
  let composing = $derived(page.url.searchParams.has("neu"));
</script>

<svelte:head>
  <title>Gespräche · commonThing</title>
  <meta
    name="description"
    content="Öffentliche Gespräche in commonThing lesen, finden und beginnen."
  />
</svelte:head>

{#if conversationId}
  {#key conversationId}
    <ConversationRoom
      {conversationId}
      messageId={page.url.searchParams.get("beitrag")}
    />
  {/key}
{:else}
  <SiteNavigation />
  {#if composing}<NewConversation />{:else}<ConversationList />{/if}
{/if}
