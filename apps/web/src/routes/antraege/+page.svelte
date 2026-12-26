<script lang="ts">
  import { onMount, tick } from "svelte";
  import { afterNavigate, goto } from "$app/navigation";
  import { page } from "$app/state";
  import { authStore } from "$lib/auth/store";
  import "$lib/styles/page-system.css";
  import {
    GovernanceApiError,
    createWeberProposal,
    listProposals,
    proposalTitle,
    remainingLabel,
    proposalStatusLabel,
    type Proposal,
  } from "$lib/api/governance";
  import { formatDate } from "$lib/utils/formatDate";

  let proposals: Proposal[] = $state([]);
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

  function proposalMessageCount(proposal: Proposal): number {
    const count = proposal.message_count;
    return typeof count === "number" && Number.isSafeInteger(count) && count > 0
      ? count
      : 0;
  }

  /** Only what has happened: nothing yet is not worth a zero. */
  function activity(proposal: Proposal): string[] {
    const messages = proposalMessageCount(proposal);
    return [
      proposal.veto_count > 0
        ? `${proposal.veto_count} ${proposal.veto_count === 1 ? "Veto" : "Vetos"}`
        : "",
      proposal.yes_votes + proposal.no_votes > 0
        ? `${proposal.yes_votes} Ja, ${proposal.no_votes} Nein`
        : "",
      messages > 0
        ? `${messages} ${messages === 1 ? "Beitrag" : "Beiträge"}`
        : "",
    ].filter(Boolean);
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
      proposals = await listProposals();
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
    leaving = true;
    try {
      const { confirmGuestExit } = await import("$lib/ui/guestExitFlow");
      const result = await confirmGuestExit(accountId, () => {
        error = "";
        leaveNotice = "";
      });
      if (result.status === "exited") {
        await authStore.checkAuth();
        await goto("/login");
      } else if (result.status === "blocked") {
        error = result.error;
      } else if (result.status === "step-up") {
        leaveNotice = result.notice;
      }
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
          : [...proposals].sort(
              (a, b) =>
                Number(b.status === "consent" || b.status === "voting") -
                Number(a.status === "consent" || a.status === "voting"),
            ),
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
    content="Offene Anträge, Einspruchsfristen, Vetos, Gespräche und Abstimmungen in commonThing."
  />
</svelte:head>

{#if selectedProposalId}
  {#if ProposalDetail && detailProposalId}
    <ProposalDetail proposalId={detailProposalId} />
  {:else}
    <main class="wg-page">
      <p class="wg-state wg-state--muted" role="status">Antrag wird geladen…</p>
    </main>
  {/if}
{:else}
  <main class="wg-page" data-testid="applications-page">
    <div class="wg-page__shell">
      <header class="wg-page__header">
        <h1 class="wg-title">Anträge</h1>
        <details class="rules">
          <summary>So wird entschieden</summary>
          <p class="wg-lede">
            Jeder Antrag liegt sieben Tage offen. Ohne Veto wird er angenommen.
            Nach einem Veto folgen weitere sieben Tage Gespräch und Abstimmung;
            angenommen ist er genau dann, wenn mehr Ja- als Nein-Stimmen
            vorliegen.
          </p>
        </details>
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
        </section>
      {/if}

      {#if error}
        <div class="wg-state wg-state--error page-error" role="alert">
          {error}
        </div>
      {/if}

      <section aria-labelledby="proposal-list-heading">
        <div class="proposal-list-heading">
          <div class="wg-inline-spread">
            <h2 id="proposal-list-heading">{proposalListTitle}</h2>
            <button
              class="wg-button wg-button--secondary"
              onclick={refresh}
              disabled={loading}>Aktualisieren</button
            >
          </div>
          <nav
            class="proposal-filters"
            aria-label="Governance-Ereignisse filtern"
          >
            <a
              class:active={!statusFilter && !eventFilter}
              aria-current={!statusFilter && !eventFilter ? "true" : undefined}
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
              <a href="/antraege">Alle Anträge</a>
            </p>
          {:else}
            <div class="proposal-list">
              {#each visibleProposals as proposal}
                <article class="proposal-card">
                  <div class="wg-inline-spread proposal-topline">
                    <span
                      class:open={proposal.status === "consent" ||
                        proposal.status === "voting"}
                      >{proposalStatusLabel(proposal)}</span
                    >
                    {#if proposal.remaining_seconds !== undefined}
                      <strong
                        >{remainingLabel(proposal.remaining_seconds)}</strong
                      >
                    {/if}
                  </div>
                  <h3>
                    <a href={`/antraege?id=${encodeURIComponent(proposal.id)}`}>
                      {proposalTitle(proposal)}
                    </a>
                  </h3>
                  {#if proposal.summary}<p>{proposal.summary}</p>{/if}
                  <p class="facts">
                    <span
                      >{proposal.kind === "sachantrag"
                        ? "Sachantrag"
                        : "Weberantrag"} vom
                      <time datetime={proposal.created_at}
                        >{formatDate(proposal.created_at)}</time
                      ></span
                    >
                    {#if proposal.kind === "sachantrag" && proposal.target_node_title}
                      <span
                        >Zu
                        {#if proposal.target_node_id}
                          <a
                            href={`/map?focus=${encodeURIComponent(
                              `node:${proposal.target_node_id}`,
                            )}`}>{proposal.target_node_title}</a
                          >
                        {:else}
                          {proposal.target_node_title} (entfernt)
                        {/if}</span
                      >
                    {/if}
                    {#each activity(proposal) as fact (fact)}<span>{fact}</span
                      >{/each}
                  </p>
                </article>
              {/each}
            </div>
          {/if}
        {/if}
      </section>

      {#if isGuest}
        <details class="leave">
          <summary>Gastkonto auflösen</summary>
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
        </details>
      {/if}
    </div>
  </main>
{/if}

<style>
  .leave {
    margin-top: 2.5rem;
  }
  .leave summary {
    color: var(--muted);
  }
  .rules summary {
    color: var(--accent);
  }
  :is(.rules, .leave) summary {
    cursor: pointer;
    font-weight: 600;
    padding-block: 0.7rem;
    min-height: 44px;
    box-sizing: border-box;
  }
  h2,
  h3,
  p {
    margin-block: 0;
  }

  .guest-card {
    margin-bottom: 36px;
  }

  .page-error {
    margin-bottom: 24px;
  }

  /* Title and refresh share one row on every width, so the refresh button
   * never wraps into the filter row and passes for one more filter. */
  .proposal-list-heading {
    margin-bottom: 1rem;
  }

  .proposal-list-heading h2 {
    margin: 0;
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
    color: var(--text);
  }

  /* Hairlines separate the proposals; boxes inside a list only add noise. */
  .proposal-list {
    border-bottom: 1px solid var(--wg-border);
  }

  .proposal-card {
    display: grid;
    gap: 0.6rem;
    padding: 1.35rem 0;
    border-top: 1px solid var(--wg-border);
  }

  .proposal-card h3 {
    font-size: 1.2rem;
    line-height: 1.35;
    overflow-wrap: anywhere;
  }

  .proposal-card h3 a {
    color: inherit;
    text-decoration: none;
  }

  .proposal-card h3 a:hover {
    color: var(--wg-action);
  }

  .proposal-card p {
    line-height: 1.5;
    overflow-wrap: anywhere;
  }

  .proposal-topline {
    font-size: 0.88rem;
  }

  .proposal-topline span {
    padding: 0.2rem 0.65rem;
    border-radius: 999px;
    background: color-mix(in srgb, var(--wg-muted) 12%, transparent);
  }

  .proposal-topline span.open {
    background: var(--wg-action-soft);
  }

  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem 1.1rem;
    color: var(--wg-muted);
    font-size: 0.9rem;
  }

  .facts a {
    color: var(--wg-action);
  }
</style>
