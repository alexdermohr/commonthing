<script lang="ts">
  import { onMount, tick } from "svelte";
  import { authStore } from "$lib/auth/store";
  import ConversationPreview from "$lib/components/conversation/ConversationPreview.svelte";
  import ProposalProcess from "./ProposalProcess.svelte";
  import { conversationHref } from "$lib/api/conversations";
  import {
    GovernanceApiError,
    getProposal,
    requestProposalRepeal,
    proposalStatusLabel,
    proposalTitle,
    remainingLabel,
    submitVeto,
    submitVote,
    withdrawProposal,
    type ProposalDetail,
    type VoteChoice,
  } from "$lib/api/governance";
  import { formatDate, formatDateTime } from "$lib/utils/formatDate";

  interface Props {
    proposalId: string;
  }

  let { proposalId }: Props = $props();

  let proposal: ProposalDetail | null = $state(null);
  let loading = $state(true);
  let error = $state("");
  let vetoReason = $state("");
  let repealSummary = $state("");
  let submitting = $state(false);
  let withdrawalDialog = $state<HTMLDialogElement>();
  let withdrawalTrigger = $state<HTMLButtonElement>();
  let statusLabel = $state<HTMLSpanElement>();
  let withdrawalId: string | null = null;

  // One veto per Garnrolle; a second one would only be refused.
  let ownVeto = $derived.by(
    () =>
      !!proposal?.vetoes.some(
        (item) => item.weber_account_id === $authStore.account_id,
      ),
  );
  let canDecide = $derived.by(
    () =>
      $authStore.authenticated &&
      ($authStore.role === "weber" || $authStore.role === "admin") &&
      !!proposal &&
      proposal.applicant_account_id !== $authStore.account_id,
  );
  let isOpen = $derived.by(
    () => proposal?.status === "consent" || proposal?.status === "voting",
  );
  let canWithdraw = $derived.by(
    () =>
      $authStore.authenticated &&
      !!proposal &&
      isOpen &&
      proposal.applicant_account_id === $authStore.account_id,
  );
  let canRequestRepeal = $derived.by(
    () =>
      $authStore.authenticated &&
      ($authStore.role === "weber" || $authStore.role === "admin") &&
      !!proposal &&
      proposal.kind === "sachantrag" &&
      proposal.status === "accepted" &&
      !proposal.repeals_proposal_id &&
      !proposal.pending_repeal_proposal_id &&
      !proposal.repealed_by_proposal_id,
  );

  function describeError(cause: unknown): string {
    if (cause instanceof GovernanceApiError) {
      if (cause.code === "own_proposal")
        return "Über den eigenen Antrag entscheiden andere.";
      if (cause.code === "already_vetoed")
        return "Du hast gegen diesen Antrag bereits ein Veto eingelegt.";
      if (cause.status === 403)
        return "Diese Aktion ist für deinen Account nicht zulässig.";
      if (cause.status === 409)
        return "Die Aktion passt nicht mehr zur aktuellen Antragsphase.";
      if (cause.status === 503)
        return "Das Antragssystem ist vorübergehend nicht verfügbar.";
    }
    return "Der Antrag konnte nicht geladen oder geändert werden.";
  }

  async function refresh() {
    loading = true;
    error = "";
    try {
      proposal = await getProposal(proposalId);
    } catch (cause) {
      error = describeError(cause);
    } finally {
      loading = false;
    }
  }

  function requestWithdrawal() {
    if (!proposal || proposal.id !== proposalId || !canWithdraw || submitting)
      return;
    withdrawalId = proposal.id;
    withdrawalDialog?.showModal();
  }

  function withdrawalClosed() {
    if (withdrawalDialog?.open) return;
    withdrawalId = null;
    if (!submitting && withdrawalTrigger?.isConnected)
      withdrawalTrigger.focus();
  }

  async function withdraw() {
    if (!withdrawalDialog?.open) return;
    const id = withdrawalId;
    withdrawalDialog.close();
    if (
      !id ||
      id !== proposalId ||
      !proposal ||
      id !== proposal.id ||
      !canWithdraw ||
      submitting
    )
      return;

    submitting = true;
    error = "";
    try {
      const updated = await withdrawProposal(id);
      proposal = {
        ...proposal,
        ...updated,
        remaining_seconds: updated.remaining_seconds,
      };
    } catch (cause) {
      error = describeError(cause);
    } finally {
      submitting = false;
      await tick();
      if (withdrawalTrigger?.isConnected) withdrawalTrigger.focus();
      else statusLabel?.focus();
    }
  }

  async function requestRepeal() {
    if (!proposal || !canRequestRepeal || submitting) return;
    submitting = true;
    error = "";
    try {
      const created = await requestProposalRepeal(proposal.id, repealSummary);
      window.location.assign(`/antraege?id=${encodeURIComponent(created.id)}`);
    } catch (cause) {
      error = describeError(cause);
    } finally {
      submitting = false;
    }
  }

  async function veto() {
    if (!proposal || !vetoReason.trim() || submitting) return;
    submitting = true;
    error = "";
    try {
      await submitVeto(proposal.id, vetoReason);
      vetoReason = "";
      await refresh();
    } catch (cause) {
      error = describeError(cause);
    } finally {
      submitting = false;
    }
  }

  async function vote(choice: VoteChoice) {
    if (!proposal || submitting) return;
    submitting = true;
    error = "";
    try {
      await submitVote(proposal.id, choice);
      await refresh();
    } catch (cause) {
      error = describeError(cause);
    } finally {
      submitting = false;
    }
  }

  onMount(async () => {
    await authStore.checkAuth();
    await refresh();
  });
</script>

<svelte:head><title>Antrag · commonThing</title></svelte:head>

<main class="page-shell">
  <a class="back-link" href="/antraege">← Alle Anträge</a>

  {#if loading}
    <p>Antrag wird geladen…</p>
  {:else if error && !proposal}
    <div class="error" role="alert">{error}</div>
  {:else if proposal}
    <header class="proposal-header">
      <div class="topline">
        <span bind:this={statusLabel} tabindex="-1" class:open={isOpen}
          >{proposalStatusLabel(proposal)}</span
        >
        {#if proposal.remaining_seconds !== undefined}<strong
            >{remainingLabel(proposal.remaining_seconds)}</strong
          >{/if}
      </div>
      <h1>{proposalTitle(proposal)}</h1>
      {#if proposal.summary}<p class="summary">{proposal.summary}</p>{/if}
      <dl>
        <div>
          <dt>Art</dt>
          <dd>
            {proposal.kind === "sachantrag"
              ? proposal.repeals_proposal_id
                ? "Aufhebung eines Beschlusses"
                : "Sachantrag"
              : "Weberantrag"}
          </dd>
        </div>
        <div>
          <dt>Gestellt von</dt>
          <dd>{proposal.applicant_title}</dd>
        </div>
        <div>
          <dt>Gestellt am</dt>
          <dd>{formatDate(proposal.created_at)}</dd>
        </div>
        <div>
          <dt>Zentrum</dt>
          <dd>
            <a
              href={`/map?focus=${encodeURIComponent(
                `webgemeindezentrum:${proposal.webgemeindezentrum_id}`,
              )}`}>Auf der Karte öffnen</a
            >
          </dd>
        </div>
        {#if proposal.kind === "sachantrag" && proposal.target_node_title}
          <div>
            <dt>Knoten</dt>
            <dd>
              {#if proposal.target_node_id}
                <a
                  href={`/map?focus=${encodeURIComponent(
                    `node:${proposal.target_node_id}`,
                  )}`}>{proposal.target_node_title}</a
                >
              {:else}
                {proposal.target_node_title} (aus dem aktiven Gewebe entfernt)
              {/if}
            </dd>
          </div>
        {/if}
      </dl>
    </header>

    {#if error}<div class="error" role="alert">{error}</div>{/if}

    {#if proposal.repeals_proposal_id || proposal.pending_repeal_proposal_id || proposal.repealed_by_proposal_id}
      <section
        class="card"
        aria-labelledby="proposal-lifecycle-heading"
        data-testid="proposal-lifecycle"
      >
        <h2 id="proposal-lifecycle-heading">Beschlussgeschichte</h2>
        {#if proposal.repeals_proposal_id}
          <p>
            Dieser Sachantrag beantragt die Aufhebung eines früheren
            Beschlusses.
            <a
              href={`/antraege?id=${encodeURIComponent(proposal.repeals_proposal_id)}`}
              >Früheren Beschluss öffnen</a
            >.
          </p>
        {/if}
        {#if proposal.repealed_by_proposal_id}
          <p>
            Dieser Beschluss wurde
            {#if proposal.repealed_at}
              am {formatDate(proposal.repealed_at)}
            {/if}
            durch einen späteren gemeinschaftlichen Beschluss aufgehoben.
            <a
              href={`/antraege?id=${encodeURIComponent(proposal.repealed_by_proposal_id)}`}
              >Aufhebungsantrag öffnen</a
            >.
          </p>
        {:else if proposal.pending_repeal_proposal_id}
          <p>
            Für diesen Beschluss läuft bereits ein Aufhebungsverfahren.
            <a
              href={`/antraege?id=${encodeURIComponent(proposal.pending_repeal_proposal_id)}`}
              >Aufhebungsverfahren öffnen</a
            >.
          </p>
        {/if}
      </section>
    {/if}

    {#if proposal.source}
      {@const source = proposal.source}
      <section
        class="card source"
        aria-labelledby="source-heading"
        data-testid="proposal-source"
      >
        <h2 id="source-heading">Entstanden aus</h2>
        <p>
          <a href={conversationHref(source.conversation_id)}
            >{source.conversation_title ?? "Gespräch"}</a
          >
        </p>
        {#if source.references.length}
          <div class="entries">
            {#each source.references as item (item.message_id)}
              <article>
                <div class="entry-meta">
                  <strong
                    >{item.objection ? "Einwand von" : "Beitrag von"}
                    {item.author_title}</strong
                  >{#if item.state === "changed"}<span>seitdem geändert</span
                    >{/if}
                </div>
                <p>
                  {item.state === "removed"
                    ? "Der Beitrag wurde entfernt."
                    : (item.excerpt ??
                      "Der damalige Wortlaut ist nicht erhalten.")}
                </p>
                {#if item.state !== "removed"}
                  <a
                    href={conversationHref(
                      source.conversation_id,
                      item.message_id,
                    )}
                    aria-label={`Beitrag von ${item.author_title} im Gespräch lesen`}
                    >Im Gespräch lesen</a
                  >
                {/if}
              </article>
            {/each}
          </div>
        {/if}
      </section>
    {/if}

    <ProposalProcess {proposal} messageCount={proposal.message_count} />

    {#if proposal.vetoes.length > 0}
      <section class="card" aria-labelledby="vetos-heading">
        <h2 id="vetos-heading">Vetos</h2>
        <div class="entries">
          {#each proposal.vetoes as item}
            <article>
              <div class="entry-meta">
                <strong>{item.weber_title}</strong><time
                  datetime={item.created_at}
                  >{formatDateTime(item.created_at)}</time
                >
              </div>
              <p>{item.reason}</p>
            </article>
          {/each}
        </div>
      </section>
    {/if}

    {#if canWithdraw}
      <section
        class="card action-card"
        aria-labelledby="withdraw-heading"
        data-testid="proposal-withdraw-action"
      >
        <h2 id="withdraw-heading">Eigenen Antrag zurückziehen</h2>
        <p>
          Die Rücknahme beendet das laufende Verfahren. Der Antrag, seine
          bisherigen Beiträge und Verfahrensschritte bleiben als
          nachvollziehbare Geschichte sichtbar.
        </p>
        <button
          bind:this={withdrawalTrigger}
          type="button"
          class="primary"
          aria-haspopup="dialog"
          onclick={requestWithdrawal}
          disabled={submitting}>Antrag zurückziehen</button
        >
        <dialog
          bind:this={withdrawalDialog}
          role="alertdialog"
          aria-labelledby="withdraw-title withdraw-subject"
          aria-describedby="withdraw-consequences"
          onkeydown={(event) => {
            if (event.key === "Escape") event.stopPropagation();
          }}
          onclose={withdrawalClosed}
        >
          <h2 id="withdraw-title">Antrag wirklich zurückziehen?</h2>
          <p id="withdraw-subject">
            <strong>{proposalTitle(proposal)}</strong>
          </p>
          <p id="withdraw-consequences">
            Damit beendest du das Verfahren endgültig. Der Antrag, die Beiträge
            und die bisherigen Verfahrensschritte bleiben sichtbar.
          </p>
          <div class="withdraw-actions">
            <button type="button" onclick={() => withdrawalDialog?.close()}
              >Abbrechen</button
            >
            <button
              type="button"
              class="withdraw-confirm"
              onclick={withdraw}
              disabled={submitting}>Endgültig zurückziehen</button
            >
          </div>
        </dialog>
      </section>
    {/if}

    {#if canRequestRepeal}
      <section
        class="card action-card"
        aria-labelledby="repeal-heading"
        data-testid="proposal-repeal-action"
      >
        <h2 id="repeal-heading">Aufhebung beantragen</h2>
        <p>
          Der bestehende Beschluss wird nicht überschrieben. Stattdessen
          entsteht ein neuer Sachantrag, der das normale Konsent-, Veto- und
          Abstimmungsverfahren durchläuft.
        </p>
        <label for="repeal-summary">Begründung (optional)</label>
        <textarea
          id="repeal-summary"
          bind:value={repealSummary}
          maxlength="2000"
          rows="4"
          placeholder="Warum soll dieser Beschluss aufgehoben werden?"
        ></textarea>
        <button class="primary" onclick={requestRepeal} disabled={submitting}
          >Aufhebung beantragen</button
        >
      </section>
    {/if}

    {#if canDecide && proposal.status === "consent" && !ownVeto}
      <details class="card action-card" data-testid="veto-form">
        <summary>Begründetes Veto einlegen</summary>
        <div class="veto-fields">
          <p>
            Ein Veto lehnt nicht ab. Es führt nach der Einspruchsfrist zu sieben
            Tagen Gespräch und Abstimmung.
          </p>
          <label for="veto-reason">Begründung</label>
          <textarea
            id="veto-reason"
            bind:value={vetoReason}
            maxlength="2000"
            rows="4"
            placeholder="Konkreter Einwand und mögliche Lösung"></textarea>
          <button
            class="primary"
            onclick={veto}
            disabled={!vetoReason.trim() || submitting}>Veto einlegen</button
          >
        </div>
      </details>
    {/if}

    {#if canDecide && proposal.status === "voting"}
      <section class="card action-card" aria-labelledby="vote-heading">
        <h2 id="vote-heading">Abstimmen</h2>
        <p>
          Es gibt keine Mindestbeteiligung. Der Antrag wird angenommen, wenn am
          Ende mehr Ja- als Nein-Stimmen vorliegen.
        </p>
        <div class="vote-buttons">
          {#each ["ja", "nein", "enthaltung"] as choice}
            <button
              class:active={proposal.own_vote === choice}
              aria-pressed={proposal.own_vote === choice}
              onclick={() => vote(choice as VoteChoice)}
              disabled={submitting}
            >
              {choice === "ja"
                ? "Ja"
                : choice === "nein"
                  ? "Nein"
                  : "Enthaltung"}
            </button>
          {/each}
        </div>
      </section>
    {/if}

    <div class="card">
      <ConversationPreview
        headingLevel={2}
        conversationId={proposal.conversation_id}
        readOnly={!isOpen}
        heading="Gespräch zum Antrag"
        testId="proposal-conversation"
      />
    </div>
  {/if}
</main>

<style>
  .page-shell {
    width: min(820px, calc(100% - 32px));
    margin: 0 auto;
    padding: 32px 0 72px;
  }
  .back-link {
    color: inherit;
    text-decoration: none;
    font-weight: 700;
  }
  .proposal-header {
    padding: 28px 0 28px;
  }
  .topline,
  .entry-meta,
  .vote-buttons {
    display: flex;
    gap: 12px;
    align-items: center;
  }
  .topline {
    justify-content: space-between;
    color: var(--muted);
  }
  .topline span {
    padding: 5px 10px;
    border-radius: 999px;
    background: var(--panel-border);
    color: var(--text);
  }
  .topline span.open {
    background: var(--accent-soft);
    color: var(--text);
  }
  h1 {
    margin: 18px 0 0;
  }
  h2 {
    margin: 0 0 12px;
    font-size: 1.2rem;
  }
  .summary {
    max-width: 65ch;
    line-height: 1.6;
  }
  dl {
    display: grid;
    gap: 0.5rem;
    margin: 24px 0 0;
  }
  dl div {
    display: grid;
    grid-template-columns: 9.5rem minmax(0, 1fr);
    gap: 0.75rem;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  dd a {
    color: var(--accent);
  }
  .card {
    border-top: 1px solid var(--panel-border);
    padding: 24px 0;
  }
  /* Only what asks for a decision stands on its own surface. */
  .action-card {
    border: 1px solid var(--panel-border);
    border-radius: var(--radius);
    background: var(--panel-solid);
    padding: 20px;
    margin-bottom: 24px;
  }
  .error {
    border-radius: var(--radius);
    padding: 1rem;
    margin-bottom: 1rem;
  }
  .entries {
    display: grid;
    gap: 14px;
  }
  article {
    border-top: 1px solid var(--panel-border);
    padding-top: 14px;
  }
  article:first-child {
    border-top: 0;
    padding-top: 0;
  }
  .source a {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    color: var(--accent);
    font-weight: 650;
    overflow-wrap: anywhere;
  }
  .source p {
    margin-block: 0;
  }
  .source article p {
    margin-top: 0.35rem;
    overflow-wrap: anywhere;
  }
  .entry-meta {
    justify-content: space-between;
    color: var(--muted);
    font-size: 0.84rem;
  }
  article p {
    margin-bottom: 0;
    white-space: pre-wrap;
    line-height: 1.5;
  }
  textarea {
    box-sizing: border-box;
    width: 100%;
    resize: vertical;
    border: 1px solid var(--panel-border-strong);
    border-radius: 12px;
    padding: 12px;
    font: inherit;
    background: var(--panel-solid);
  }
  button {
    min-height: 44px;
    color: inherit;
    border: 1px solid var(--panel-border-strong);
    border-radius: 999px;
    padding: 10px 16px;
    font: inherit;
    font-weight: 720;
    cursor: pointer;
    background: var(--panel-solid);
  }
  button.active {
    outline: 3px solid var(--accent-soft);
    background: var(--accent-soft);
  }
  button:disabled {
    opacity: 0.55;
    cursor: wait;
  }
  .primary {
    border: 0;
    background: var(--accent);
    color: var(--bg);
  }
  .action-card,
  .veto-fields {
    display: grid;
    gap: 12px;
  }
  details.action-card {
    display: block;
    padding-block: 8px;
  }
  .action-card summary {
    display: list-item;
    align-content: center;
    min-height: 44px;
    font-weight: 600;
    cursor: pointer;
  }
  .veto-fields {
    padding-block: 4px 12px;
  }
  dialog {
    box-sizing: border-box;
    width: min(30rem, calc(100vw - 2rem));
    max-height: calc(100dvh - 2rem);
    overflow-y: auto;
    overflow-wrap: anywhere;
    border: 1px solid var(--panel-border-strong);
    border-radius: 12px;
    padding: 1.25rem;
    background: var(--panel-solid);
    color: var(--text);
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 60%);
  }
  .withdraw-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 12px;
  }
  .withdraw-actions button {
    min-height: 44px;
    color: inherit;
    overflow-wrap: anywhere;
  }
  .withdraw-actions .withdraw-confirm {
    border-color: var(--danger);
    color: var(--danger);
  }
  .action-card :is(button, summary):focus-visible,
  .topline span:focus-visible {
    outline: 3px solid var(--accent);
    outline-offset: 2px;
  }
  .vote-buttons {
    flex-wrap: wrap;
  }
  .error {
    color: var(--danger);
    background: color-mix(in srgb, var(--danger) 10%, var(--panel-solid));
  }
  @media (max-width: 560px) {
    .entry-meta {
      align-items: flex-start;
      flex-direction: column;
    }
  }
</style>
