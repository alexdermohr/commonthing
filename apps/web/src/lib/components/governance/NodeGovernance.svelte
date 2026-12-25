<script lang="ts">
  import { onMount } from "svelte";
  import { authStore } from "$lib/auth/store";
  import { listProposals, type Proposal } from "$lib/api/governance";
  import ProposalList from "./ProposalList.svelte";
  import SachProposalForm from "./SachProposalForm.svelte";

  interface Props {
    nodeId: string;
    centerId?: string | undefined;
  }

  let { nodeId, centerId = undefined }: Props = $props();

  let proposals: Proposal[] = $state([]);
  let loading = $state(true);
  let error = $state("");
  let mounted = $state(false);
  let loadedNodeId = $state("");
  let loadGeneration = 0;

  let nodeProposals = $derived(
    proposals.filter(
      (proposal) =>
        proposal.kind === "sachantrag" && proposal.target_node_id === nodeId,
    ),
  );
  let canCreate = $derived(
    $authStore.authenticated &&
      ($authStore.role === "weber" || $authStore.role === "admin"),
  );

  async function load() {
    const generation = ++loadGeneration;
    loading = true;
    try {
      const listed = await listProposals();
      if (generation !== loadGeneration) return;
      proposals = listed;
      error = "";
    } catch (cause) {
      if (generation !== loadGeneration) return;
      console.error(cause);
      error = "Anträge für diesen Knoten können gerade nicht geladen werden.";
    } finally {
      if (generation === loadGeneration) loading = false;
    }
  }

  function addProposal(proposal: Proposal) {
    proposals = [
      proposal,
      ...proposals.filter((item) => item.id !== proposal.id),
    ];
  }

  $effect.pre(() => {
    if (mounted && nodeId !== loadedNodeId) {
      loadedNodeId = nodeId;
      void load();
    }
  });

  onMount(() => {
    mounted = true;
    loadedNodeId = nodeId;
    void load();
    return () => {
      mounted = false;
      loadGeneration += 1;
    };
  });
</script>

<section class="fp-stack" aria-labelledby="node-governance-heading">
  <h4 id="node-governance-heading" class="sr-only">Anträge zu diesem Knoten</h4>

  {#if loading}
    <p class="fp-note" role="status">Anträge werden geladen…</p>
  {:else if error && nodeProposals.length === 0}
    <p class="fp-error" role="alert">{error}</p>
  {:else if nodeProposals.length > 0}
    <ProposalList proposals={nodeProposals} label="Anträge zu diesem Knoten" />
  {:else}
    <p class="fp-note">Noch kein Antrag zu diesem Knoten.</p>
  {/if}

  {#if canCreate}
    {#key nodeId}
      <SachProposalForm
        id="node-sach"
        {nodeId}
        {centerId}
        onCreated={addProposal}
      />
    {/key}
  {/if}
</section>

<style>
  section {
    position: relative;
  }
</style>
