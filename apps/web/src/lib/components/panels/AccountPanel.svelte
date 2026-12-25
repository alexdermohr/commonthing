<script lang="ts">
  import { createEventDispatcher, onDestroy, onMount } from "svelte";
  import { selection } from "$lib/stores/uiView";
  import {
    buildPanelEndpoint,
    createPanelDetailsLoader,
  } from "$lib/panels/panelDetails";
  import { formatDate } from "$lib/utils/formatDate";
  import { nodeKindLabel } from "$lib/ui/productLanguage";
  import { authStore } from "$lib/auth/store";
  import type { Snippet } from "svelte";
  import AudienceCircleControls from "./AudienceCircleControls.svelte";
  import PanelEmblem from "./PanelEmblem.svelte";

  let { threads }: { threads?: Snippet } = $props();

  const dispatch = createEventDispatcher<{
    selectRelated: { type: "node"; id: string };
  }>();
  let activeTab = $state("profil");
  let heading: HTMLHeadingElement | undefined = $state();

  interface AccountDetails {
    id: string;
    title: string;
    summary?: string;
    tags?: string[];
    created_at?: string;
    nodes?: {
      node_id: string;
      node_title: string;
      node_kind: string;
      edge_kind: string;
    }[];
    activity?: { date: string; event: string }[];
  }

  const detailsLoader = createPanelDetailsLoader<AccountDetails>(selection, {
    buildEndpoint: (id) => buildPanelEndpoint("account", id),
    onSelectionChange: () => {
      activeTab = "profil";
    },
    resourceLabel: "account details",
  });
  const accountDetailsStore = detailsLoader.details;
  const isLoadingDetailsStore = detailsLoader.isLoading;
  onDestroy(detailsLoader.destroy);
  onMount(() => heading?.focus());

  function categoryValues(
    tags: string[],
    prefix: string,
    includeLegacy = false,
  ): string[] {
    const values = tags
      .filter((tag) => tag.startsWith(prefix))
      .map((tag) => tag.slice(prefix.length))
      .filter(Boolean);
    if (includeLegacy)
      values.push(
        ...tags.filter(
          (tag) =>
            tag !== "account" && tag !== "garnrolle" && !tag.includes(":"),
        ),
      );
    return values.filter((value, index, all) => all.indexOf(value) === index);
  }

  const tabs = ["profil", "aktivitaet", "knoten"];
  function setTab(tab: string) {
    activeTab = tab;
  }
  function handleKeydown(e: KeyboardEvent) {
    const currentIndex = tabs.indexOf(activeTab);
    let nextIndex = currentIndex;
    if (e.key === "ArrowRight") nextIndex = (currentIndex + 1) % tabs.length;
    else if (e.key === "ArrowLeft")
      nextIndex = (currentIndex - 1 + tabs.length) % tabs.length;
    else if (e.key === "Home") nextIndex = 0;
    else if (e.key === "End") nextIndex = tabs.length - 1;
    else return;
    e.preventDefault();
    setTab(tabs[nextIndex]);
    const buttons = (e.currentTarget as HTMLElement)
      ?.closest(".tabs")
      ?.querySelectorAll<HTMLButtonElement>('button[role="tab"]');
    buttons?.item(nextIndex)?.focus();
  }
  let accountDetails = $derived($accountDetailsStore);
  let isLoadingDetails = $derived($isLoadingDetailsStore);
  let summary = $derived(accountDetails?.summary || $selection?.data?.summary);
  let profileTags = $derived(
    (accountDetails?.tags || $selection?.data?.tags || []) as string[],
  );
  let skills = $derived(categoryValues(profileTags, "skill:", true));
  let goods = $derived(categoryValues(profileTags, "good:"));
  let interests = $derived(categoryValues(profileTags, "interest:"));
  let groups = $derived(
    [
      { label: "Fähigkeiten", values: skills },
      { label: "Güter", values: goods },
      { label: "Interessen", values: interests },
    ].filter((group) => group.values.length > 0),
  );
  let createdAt = $derived(
    accountDetails?.created_at || $selection?.data?.created_at,
  );
  let isOwn = $derived(
    $authStore.authenticated && $selection?.id === $authStore.account_id,
  );
</script>

<div class="fp">
  <div class="fp-identity">
    <PanelEmblem kind="garnrolle" />
    <div>
      <h3
        class="fp-title"
        bind:this={heading}
        tabindex="-1"
        data-testid="account-heading"
      >
        {accountDetails?.title || $selection?.data?.title || "Garnrolle"}
      </h3>
      {#if createdAt}<p class="fp-meta">
          Dabei seit {formatDate(createdAt)}
        </p>{/if}
    </div>
  </div>
  {#if summary}<p class="fp-lead">{summary}</p>{/if}

  <div
    class="fp-compact fp-note"
    data-testid="account-compact-summary"
    role="region"
    aria-label="Garnrollenprofil"
  >
    {#if isLoadingDetails && !accountDetails}
      Lade Profil…
    {:else}
      <span class="offers"
        >{groups.length
          ? groups.flatMap((group) => group.values).join(" · ")
          : "Noch keine Fähigkeiten oder Güter eingetragen."}</span
      >
    {/if}
  </div>

  {#if isOwn}
    <a class="fp-button start" href="/settings#meine-garnrolle"
      >Profil bearbeiten</a
    >
  {:else if $authStore.authenticated && $selection?.id}
    <a
      class="fp-button start"
      href={`/nachrichten?mit=${encodeURIComponent($selection.id)}`}
      >Private Nachricht</a
    >
  {/if}

  <div class="tabs fp-full" role="tablist" aria-label="Garnrollen-Tabs">
    <button
      class:active={activeTab === "profil"}
      onclick={() => setTab("profil")}
      onkeydown={handleKeydown}
      role="tab"
      aria-selected={activeTab === "profil"}
      aria-controls="panel-profil"
      id="tab-profil"
      tabindex={activeTab === "profil" ? 0 : -1}>Profil</button
    >
    <button
      class:active={activeTab === "aktivitaet"}
      onclick={() => setTab("aktivitaet")}
      onkeydown={handleKeydown}
      role="tab"
      aria-selected={activeTab === "aktivitaet"}
      aria-controls="panel-aktivitaet"
      id="tab-aktivitaet"
      tabindex={activeTab === "aktivitaet" ? 0 : -1}>Aktivität</button
    >
    <button
      class:active={activeTab === "knoten"}
      onclick={() => setTab("knoten")}
      onkeydown={handleKeydown}
      role="tab"
      aria-selected={activeTab === "knoten"}
      aria-controls="panel-knoten"
      id="tab-knoten"
      tabindex={activeTab === "knoten" ? 0 : -1}>Knoten</button
    >
  </div>

  <div class="fp-full">
    {#if isLoadingDetails && !accountDetails}
      <p class="fp-note">Lade Details…</p>
    {:else if activeTab === "profil"}
      <div
        class="fp-stack"
        id="panel-profil"
        role="tabpanel"
        aria-labelledby="tab-profil"
      >
        {#each groups as group (group.label)}
          <div class="group">
            <h4 class="fp-heading">{group.label}</h4>
            <ul class="fp-chips" aria-label={group.label}>
              {#each group.values as value (value)}<li>{value}</li>{/each}
            </ul>
          </div>
        {:else}
          <p class="fp-note">Noch keine Fähigkeiten oder Güter eingetragen.</p>
        {/each}
        {@render threads?.()}
        {#if $authStore.authenticated}
          <details class="fp-section fp-disclosure">
            <summary>Hausgemeinschaft</summary>
            <AudienceCircleControls
              embedded
              selectedAccountId={$selection?.id ?? ""}
              selectedName={accountDetails?.title ||
                $selection?.data?.title ||
                "dieser Garnrolle"}
            />
          </details>
        {/if}
      </div>
    {:else if activeTab === "aktivitaet"}
      <div
        id="panel-aktivitaet"
        role="tabpanel"
        aria-labelledby="tab-aktivitaet"
      >
        {#if isLoadingDetails}<p class="fp-note">Lade Verlauf…</p>
        {:else if accountDetails?.activity?.length}<ul class="timeline">
            {#each accountDetails.activity as event}<li>
                <span class="date">{formatDate(event.date)}</span><span
                  class="event">{event.event}</span
                >
              </li>{/each}
          </ul>
        {:else}<p class="fp-note">Noch keine Aktivität.</p>{/if}
      </div>
    {:else}
      <div id="panel-knoten" role="tabpanel" aria-labelledby="tab-knoten">
        {#if isLoadingDetails}<p class="fp-note">Lade Knoten…</p>
        {:else if accountDetails?.nodes?.length}<ul class="fp-rows">
            {#each accountDetails.nodes as node}<li>
                <button
                  type="button"
                  class="fp-row"
                  onclick={() =>
                    dispatch("selectRelated", {
                      type: "node",
                      id: node.node_id,
                    })}
                  ><span
                    >{node.node_title || node.node_id}
                    {#if node.node_kind}<small
                        >{nodeKindLabel(node.node_kind)}</small
                      >{/if}</span
                  ></button
                >
              </li>{/each}
          </ul>
        {:else}<p class="fp-note">Noch keine geknüpften Knoten.</p>{/if}
      </div>
    {/if}
  </div>
</div>

<style>
  .group {
    display: grid;
    gap: 0.5rem;
  }
  .offers {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 1;
    line-clamp: 1;
  }
</style>
