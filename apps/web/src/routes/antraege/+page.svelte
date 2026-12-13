<script lang="ts">
  import { onMount, tick } from "svelte";
  import { afterNavigate, goto } from "$app/navigation";
  import { page } from "$app/state";
  import { authStore } from "$lib/auth/store";
  import "$lib/styles/page-system.css";
  import {
    GovernanceApiError,
    createWeberProposal,
    formatRemaining,
    listProposals,
    proposalTitle,
    proposalStatusLabel,
    type Proposal,
  } from "$lib/api/governance";

  let proposals: Proposal[] = $state([]);
  const localMessageCountFloors = new Map<string, number>();
  let loading = $state(true);
  let error = $state("");
  let summary = $state("");
  let submitting = $state(false);
  let leaving = $state(false);
  let leaveNotice = $state("");
  type ApplicationFocusRequest = "initial" | "navigation";

  let applicationSection: HTMLElement | null = $state(null);
  let pendingApplicationFocus: ApplicationFocusRequest | null = null;

  let ProposalDetail:
    | typeof import("$lib/components/governance/ProposalDetail.svelte").default
    | null = $state(null);
  let detailProposalId: string | null = $state(null);
  let requestedDetailProposalId: string | null = $state(null);
  let detailRebindVersion = 0;

  function normalizeMessageCount(count: unknown): number {
    return typeof count === "number" &&
      Number.isFinite(count) &&
      Number.isSafeInteger(count) &&
      count >= 0
      ? count
      : 0;
  }

  function proposalMessageCount(proposal: Proposal): number {
    return normalizeMessageCount(proposal.message_count);
  }

  function updateProposalMessageCount(
    event: CustomEvent<{ proposalId: string; messageCount: number }>,
  ) {
    const { proposalId, messageCount } = event.detail;
    const currentProposal = proposals.find(
      (proposal) => proposal.id === proposalId,
    );
    const nextCount = Math.max(
      localMessageCountFloors.get(proposalId) ?? 0,
      currentProposal ? proposalMessageCount(currentProposal) : 0,
      normalizeMessageCount(messageCount),
    );
    localMessageCountFloors.set(proposalId, nextCount);
    proposals = proposals.map((proposal) =>
      proposal.id === proposalId
        ? { ...proposal, message_count: nextCount }
        : proposal,
    );
  }

  function mergeLocalMessageCountFloors(listed: Proposal[]): Proposal[] {
    return listed.map((proposal) => {
      const floor = localMessageCountFloors.get(proposal.id);
      if (floor === undefined) return proposal;
      if (proposalMessageCount(proposal) >= floor) {
        localMessageCountFloors.delete(proposal.id);
        return proposal;
      }
      return { ...proposal, message_count: floor };
    });
  }

  function describeError(cause: unknown): string {
    if (cause instanceof GovernanceApiError) {
      if (cause.status === 409)
        return "Diese Aktion ist im aktuellen Zustand nicht möglich.";
      if (cause.status === 503)
        return "Das Antragssystem ist vorübergehend nicht verfügbar.";
    }
    return "Das Antragssystem konnte nicht geladen werden.";
  }

  async function refresh() {
    loading = true;
    error = "";
    try {
      proposals = mergeLocalMessageCountFloors(await listProposals());
    } catch (cause) {
      error = describeError(cause);
    } finally {
      loading = false;
    }
  }

  async function applyForWeber() {
    if (!isGuest || hasOpenOwnProposal || submitting) return;
    submitting = true;
    error = "";
    try {
      const created = await createWeberProposal(summary);
      proposals = [created, ...proposals];
      summary = "";
    } catch (cause) {
      error = describeError(cause);
    } finally {
      submitting = false;
    }
  }

  async function leaveWeltgewebe() {
    const accountId = $authStore.account_id;
    if (!isGuest || leaving || !accountId) return;
    const confirmed = window.confirm(
      "Gastkonto wirklich vollständig auflösen? Nach diesem Schritt senden wir einen Bestätigungslink an deine hinterlegte E-Mail-Adresse. Erst dessen Bestätigung löscht Account, eigene Weberanträge, Passkeys und Sitzungen dauerhaft.",
    );
    if (!confirmed) return;
    leaving = true;
    error = "";
    leaveNotice = "";
    try {
      const { exitGuestAccount, requestGuestExitStepUp } =
        await import("$lib/api/guestExit");
      // Loading an optional chunk must not retarget a confirmed destructive action.
      if (
        $authStore.state !== "authenticated" ||
        !$authStore.authenticated ||
        $authStore.role !== "gast" ||
        $authStore.account_id !== accountId
      ) {
        error =
          "Das angemeldete Konto hat sich geändert. Bitte prüfe deine Anmeldung.";
        return;
      }
      const result = await exitGuestAccount();
      if (result.status === "exited") {
        await authStore.checkAuth();
        await goto("/login");
        return;
      }

      if (
        $authStore.state !== "authenticated" ||
        !$authStore.authenticated ||
        $authStore.role !== "gast" ||
        $authStore.account_id !== accountId
      ) {
        error =
          "Das angemeldete Konto hat sich geändert. Bitte prüfe deine Anmeldung.";
        return;
      }
      await requestGuestExitStepUp(result.challengeId);
      leaveNotice =
        "Bestätigungslink gesendet. Dein Gastkonto bleibt bestehen, bis du den Link in deiner E-Mail bestätigst.";
    } catch (cause) {
      error = describeError(cause);
    } finally {
      leaving = false;
    }
  }

  async function rebindProposalDetail(
    proposalId: string | null,
  ): Promise<void> {
    const version = ++detailRebindVersion;
    detailProposalId = null;
    if (proposalId && !ProposalDetail) {
      const module =
        await import("$lib/components/governance/ProposalDetail.svelte");
      if (version !== detailRebindVersion) return;
      ProposalDetail = module.default;
    }
    await tick();
    if (version === detailRebindVersion) detailProposalId = proposalId;
  }

  async function focusPendingApplicationSection(): Promise<boolean> {
    const request = pendingApplicationFocus;
    if (!request) return false;
    await tick();
    if (!applicationSection) return false;

    if (request === "initial") {
      const active = document.activeElement;
      if (
        active &&
        active !== document.body &&
        active !== document.documentElement
      ) {
        pendingApplicationFocus = null;
        return false;
      }
    }

    applicationSection.focus();
    pendingApplicationFocus = null;
    return document.activeElement === applicationSection;
  }

  afterNavigate(({ to, type }) => {
    if (to?.url.hash !== "#antrag-stellen") {
      pendingApplicationFocus = null;
      return;
    }
    pendingApplicationFocus = type === "enter" ? "initial" : "navigation";
    void focusPendingApplicationSection();
  });

  onMount(async () => {
    await authStore.checkAuth();
    await focusPendingApplicationSection();
    await refresh();
  });
  let selectedProposalId = $derived(page.url.searchParams.get("id"));
  $effect.pre(() => {
    if (
      typeof window !== "undefined" &&
      selectedProposalId !== requestedDetailProposalId
    ) {
      requestedDetailProposalId = selectedProposalId;
      void rebindProposalDetail(selectedProposalId);
    }
  });
  let statusFilter = $derived(page.url.searchParams.get("status"));
  let eventFilter = $derived(page.url.searchParams.get("ereignis"));
  let visibleProposals = $derived(
    statusFilter === "consent" || statusFilter === "voting"
      ? proposals.filter((proposal) => proposal.status === statusFilter)
      : eventFilter === "veto"
        ? proposals.filter((proposal) => proposal.veto_count > 0)
        : eventFilter === "gespraech"
          ? proposals.filter((proposal) => proposalMessageCount(proposal) > 0)
          : proposals,
  );
  let proposalListTitle = $derived(
    statusFilter === "consent"
      ? "Offene Anträge"
      : statusFilter === "voting"
        ? "Abstimmungen"
        : eventFilter === "veto"
          ? "Anträge mit Veto"
          : eventFilter === "gespraech"
            ? "Gespräche"
            : "Alle Anträge",
  );
  let isGuest = $derived(
    $authStore.authenticated && $authStore.role === "gast",
  );
  let hasOpenOwnProposal = $derived(
    isGuest &&
      proposals.some(
        (proposal) =>
          proposal.applicant_account_id === $authStore.account_id &&
          (proposal.status === "consent" || proposal.status === "voting"),
      ),
  );
</script>

<svelte:head>
  <title>Anträge · commonThing</title>
  <meta
    name="description"
    content="Offene Anträge, Konsentphasen, Vetos, Gespräche und Abstimmungen in commonThing."
  />
</svelte:head>

{#if selectedProposalId}
  {#if ProposalDetail && detailProposalId}
    <ProposalDetail
      proposalId={detailProposalId}
      on:messagecountchange={updateProposalMessageCount}
    />
  {:else}
    <main class="wg-page wg-page--paper">
      <p class="wg-state wg-state--muted" role="status">Antrag wird geladen…</p>
    </main>
  {/if}
{:else}
  <main class="wg-page wg-page--paper" data-testid="applications-page">
    <div class="wg-page__shell">
      <header class="wg-page__header">
        <p class="wg-eyebrow">Gemeinsame Entscheidungen</p>
        <h1 class="wg-title">Anträge</h1>
        <p class="wg-lede">
          Jeder Antrag liegt sieben Tage offen. Ohne Veto wird er angenommen.
          Nach einem Veto folgen weitere sieben Tage Gespräch und Abstimmung;
          angenommen ist er genau dann, wenn mehr Ja- als Nein-Stimmen
          vorliegen.
        </p>
      </header>

      {#if isGuest}
        <section
          id="antrag-stellen"
          class="wg-card wg-card--padded wg-stack guest-card"
          aria-labelledby="weberstatus-heading"
          tabindex="-1"
          bind:this={applicationSection}
        >
          <div class="wg-stack">
            <p class="wg-eyebrow">Dein Status: Gast</p>
            <h2 id="weberstatus-heading">Weberstatus beantragen</h2>
            <p>
              Als Gast besitzt du bereits deine Garnrolle und kannst sie
              beschreiben. Ein angenommener Antrag verleiht dir zusätzliche
              Weberrechte; er erzeugt keine zweite Garnrolle.
            </p>
          </div>
          {#if hasOpenOwnProposal}
            <p class="wg-state wg-state--success">
              Dein Weberantrag ist bereits offen.
            </p>
          {:else}
            <div class="wg-field">
              <label class="wg-label" for="application-summary"
                >Kurze Vorstellung oder Begründung</label
              >
              <textarea
                class="wg-control"
                id="application-summary"
                bind:value={summary}
                maxlength="2000"
                rows="5"
                placeholder="Was möchtest du in commonThing beitragen?"
              ></textarea>
            </div>
            <button
              class="wg-button wg-button--primary"
              onclick={applyForWeber}
              disabled={submitting}
            >
              {submitting ? "Antrag wird gestellt…" : "Weberstatus beantragen"}
            </button>
          {/if}
          <button
            class="wg-button wg-button--danger"
            onclick={leaveWeltgewebe}
            disabled={leaving}
          >
            {leaving
              ? "Gastkonto wird aufgelöst…"
              : "commonThing vollständig verlassen"}
          </button>
          {#if leaveNotice}
            <div class="wg-state" role="status">{leaveNotice}</div>
          {/if}
        </section>
      {/if}

      {#if error}
        <div class="wg-state wg-state--error page-error" role="alert">
          {error}
        </div>
      {/if}

      <section aria-labelledby="proposal-list-heading">
        <div class="wg-section-heading">
          <div>
            <h2 id="proposal-list-heading">{proposalListTitle}</h2>
            <nav
              class="proposal-filters"
              aria-label="Governance-Ereignisse filtern"
            >
              <a
                class:active={!statusFilter && !eventFilter}
                aria-current={!statusFilter && !eventFilter
                  ? "true"
                  : undefined}
                href="/antraege">Alle</a
              >
              <a
                class:active={statusFilter === "consent"}
                aria-current={statusFilter === "consent" ? "true" : undefined}
                href="/antraege?status=consent">Offen</a
              >
              <a
                class:active={eventFilter === "veto"}
                aria-current={eventFilter === "veto" ? "true" : undefined}
                href="/antraege?ereignis=veto">Vetos</a
              >
              <a
                class:active={eventFilter === "gespraech"}
                aria-current={eventFilter === "gespraech" ? "true" : undefined}
                href="/antraege?ereignis=gespraech">Gespräche</a
              >
              <a
                class:active={statusFilter === "voting"}
                aria-current={statusFilter === "voting" ? "true" : undefined}
                href="/antraege?status=voting">Abstimmungen</a
              >
            </nav>
          </div>
          <button
            class="wg-button wg-button--secondary"
            onclick={refresh}
            disabled={loading}>Aktualisieren</button
          >
        </div>

        {#if loading}
          <p class="wg-state wg-state--muted" role="status">
            Anträge werden geladen…
          </p>
        {:else if !error || proposals.length > 0}
          {#if proposals.length === 0}
            <p class="wg-state">Noch liegen keine Anträge vor.</p>
          {:else if visibleProposals.length === 0}
            <p class="wg-state">
              {eventFilter === "gespraech"
                ? "Noch gibt es keine Gespräche mit Beiträgen."
                : "Für diese Ansicht liegen keine Anträge vor."}
            </p>
          {:else}
            <div class="proposal-list">
              {#each visibleProposals as proposal}
                <article class="wg-card proposal-card">
                  <div class="wg-inline-spread proposal-topline">
                    <span
                      class:open={proposal.status === "consent" ||
                        proposal.status === "voting"}
                      >{proposalStatusLabel(proposal)}</span
                    >
                    <time datetime={proposal.created_at}
                      >{new Date(proposal.created_at).toLocaleDateString(
                        "de-DE",
                      )}</time
                    >
                  </div>
                  <p class="proposal-kind">
                    {proposal.kind === "sachantrag"
                      ? "Sachantrag"
                      : "Weberantrag"}
                  </p>
                  <h3>
                    <a href={`/antraege?id=${encodeURIComponent(proposal.id)}`}>
                      {proposalTitle(proposal)}
                    </a>
                  </h3>
                  {#if proposal.summary}<p>{proposal.summary}</p>{/if}
                  {#if proposal.kind === "sachantrag" && proposal.target_node_title}
                    <p class="node-reference">
                      <strong>Knoten:</strong>
                      {#if proposal.target_node_id}
                        <a
                          href={`/map?focus=${encodeURIComponent(
                            `node:${proposal.target_node_id}`,
                          )}`}>{proposal.target_node_title}</a
                        >
                      {:else}
                        {proposal.target_node_title} (entfernt)
                      {/if}
                    </p>
                  {/if}
                  <div class="facts">
                    <span
                      >{proposal.veto_count} Veto{proposal.veto_count === 1
                        ? ""
                        : "s"}</span
                    >
                    <span
                      >{proposalMessageCount(proposal)}
                      {proposalMessageCount(proposal) === 1
                        ? "Beitrag"
                        : "Beiträge"}</span
                    >
                    <span
                      >{proposal.yes_votes} Ja · {proposal.no_votes} Nein</span
                    >
                    {#if proposal.remaining_seconds !== undefined}<span
                        >Noch {formatRemaining(
                          proposal.remaining_seconds,
                        )}</span
                      >{/if}
                  </div>
                </article>
              {/each}
            </div>
          {/if}
        {/if}
      </section>
    </div>
  </main>
{/if}

<style>
  h2,
  h3,
  p {
    margin-block: 0;
  }

  .guest-card {
    margin-bottom: 36px;
  }

  .guest-card .wg-eyebrow {
    margin-top: 0;
  }

  .page-error {
    margin-bottom: 24px;
  }

  .proposal-filters {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 12px;
  }

  .proposal-filters a {
    min-height: 44px;
    padding: 0 14px;
    border: 1px solid var(--wg-border);
    border-radius: 999px;
    display: inline-flex;
    align-items: center;
    color: inherit;
    text-decoration: none;
    font-weight: 680;
  }

  .proposal-filters a.active {
    border-color: var(--wg-action);
    background: var(--wg-action-soft);
    color: var(--wg-action);
  }

  .proposal-list {
    display: grid;
    gap: 12px;
  }

  .proposal-card {
    display: grid;
    gap: 12px;
    padding: 20px;
    transition:
      transform 120ms ease,
      border-color 120ms ease;
  }

  .proposal-card:hover {
    transform: translateY(-2px);
    border-color: var(--wg-border-strong);
  }

  .proposal-card a {
    color: inherit;
  }

  .proposal-card h3 a {
    text-decoration: none;
  }

  .proposal-kind {
    color: var(--wg-muted);
    font-size: 0.78rem;
    font-weight: 720;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }

  .proposal-topline {
    font-size: 0.82rem;
    color: var(--wg-muted);
  }

  .proposal-topline span {
    padding: 4px 9px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--wg-muted) 12%, transparent);
  }

  .proposal-topline span.open {
    background: var(--wg-action-soft);
    color: var(--wg-action);
  }

  .proposal-card p {
    line-height: 1.5;
  }

  .facts {
    display: flex;
    justify-content: flex-start;
    flex-wrap: wrap;
    gap: 12px;
    font-size: 0.86rem;
    color: var(--wg-muted);
  }

  @media (max-width: 560px) {
    .proposal-topline {
      align-items: flex-start;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .proposal-card {
      transition: none;
    }

    .proposal-card:hover {
      transform: none;
    }
  }
</style>
