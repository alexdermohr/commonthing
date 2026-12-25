<script lang="ts">
  import { onMount } from "svelte";
  import { authStore } from "$lib/auth/store";
  import {
    createWeberProposal,
    GovernanceApiError,
    listProposals,
    type Proposal,
  } from "$lib/api/governance";
  import ProposalList from "./ProposalList.svelte";
  import SachProposalForm from "./SachProposalForm.svelte";

  interface Props {
    centerId: string;
    headingLevel?: 2 | 4;
  }

  let { centerId, headingLevel = 4 }: Props = $props();

  let proposals: Proposal[] = $state([]);
  let loading = $state(true);
  let error = $state("");
  let summary = $state("");
  let submitting = $state(false);
  let submitError = $state("");
  let mounted = $state(false);
  let loadedCenterId = $state("");
  let loadGeneration = 0;

  let centerProposals = $derived(
    proposals.filter((proposal) => proposal.webgemeindezentrum_id === centerId),
  );
  let activeProposals = $derived(
    centerProposals.filter(
      (proposal) =>
        proposal.status === "consent" || proposal.status === "voting",
    ),
  );
  const pastProposals = $derived(
    centerProposals.filter(
      (p) => p.status !== "consent" && p.status !== "voting",
    ),
  );
  let ownOpenProposal = $derived(
    activeProposals.some(
      (proposal) =>
        proposal.kind === "weberantrag" &&
        proposal.applicant_account_id === $authStore.account_id,
    ),
  );
  let canApplyForWeber = $derived(
    $authStore.authenticated && $authStore.role === "gast" && !ownOpenProposal,
  );
  let canCreateSach = $derived(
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
    } catch (loadError) {
      if (generation !== loadGeneration) return;
      console.error(loadError);
      error = "Anträge können gerade nicht geladen werden.";
    } finally {
      if (generation === loadGeneration) loading = false;
    }
  }

  async function submitApplication() {
    if (submitting || !canApplyForWeber) return;
    submitting = true;
    submitError = "";
    try {
      const proposal = await createWeberProposal(summary, centerId);
      addProposal(proposal);
      summary = "";
    } catch (submitFailure) {
      submitError =
        submitFailure instanceof GovernanceApiError &&
        submitFailure.status === 409
          ? submitFailure.code === "already_weber"
            ? "Diese Garnrolle ist bereits Weber."
            : "Für diese Garnrolle besteht bereits ein offener Weberantrag."
          : "Der Weberantrag konnte nicht gespeichert werden.";
    } finally {
      submitting = false;
    }
  }

  function addProposal(proposal: Proposal) {
    proposals = [
      proposal,
      ...proposals.filter((item) => item.id !== proposal.id),
    ];
  }

  $effect.pre(() => {
    if (mounted && centerId !== loadedCenterId) {
      loadedCenterId = centerId;
      summary = "";
      submitError = "";
      void load();
    }
  });

  onMount(() => {
    mounted = true;
    loadedCenterId = centerId;
    void load();
    return () => {
      mounted = false;
      loadGeneration += 1;
    };
  });
</script>

<section
  class="fp-section"
  aria-labelledby="center-governance-heading"
  data-testid="center-governance"
>
  <header class="fp-section-head">
    <h4
      id="center-governance-heading"
      class="fp-heading"
      aria-level={headingLevel}
    >
      Entscheidungen
    </h4>
    <a class="fp-link" href="/antraege">Alle Anträge</a>
  </header>

  {#if loading}
    <p class="fp-note" role="status">Lade Anträge…</p>
  {:else if error}
    <p class="fp-error" role="alert">{error}</p>
  {:else}
    {#if activeProposals.length}
      <ProposalList proposals={activeProposals} label="Offene Anträge" />
    {:else}
      <p class="fp-note">Zurzeit keine offenen Anträge.</p>
    {/if}
    {#if pastProposals.length}
      <details class="fp-section fp-disclosure">
        <summary>Abgeschlossen ({pastProposals.length})</summary>
        <ProposalList
          proposals={pastProposals}
          label="Abgeschlossene Anträge"
        />
      </details>
    {/if}
  {/if}

  {#if canApplyForWeber}
    <details class="fp-section fp-disclosure">
      <summary>Weberstatus beantragen</summary>
      <form
        class="fp-form"
        onsubmit={(event) => {
          event.preventDefault();
          void submitApplication();
        }}
      >
        <label class="fp-field" for="center-weber-application"
          >Warum möchtest du als Weber mitwirken?
          <textarea
            id="center-weber-application"
            class="fp-control"
            bind:value={summary}
            maxlength="1000"
            rows="3"></textarea>
        </label>
        {#if submitError}<p class="fp-error" role="alert">{submitError}</p>{/if}
        <button type="submit" class="fp-button primary" disabled={submitting}>
          {submitting ? "Antrag wird gestellt…" : "Weberantrag stellen"}
        </button>
      </form>
    </details>
  {/if}

  {#if canCreateSach}
    {#key centerId}
      <SachProposalForm id="center-sach" {centerId} onCreated={addProposal} />
    {/key}
  {/if}
</section>
