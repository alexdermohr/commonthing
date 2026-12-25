<script lang="ts">
  import type { ProposalDetail } from "$lib/api/governance";
  import { formatDateTime } from "$lib/utils/formatDate";
  import { deriveProposalProcess } from "./proposalProcess";

  interface Props {
    proposal: ProposalDetail;
    messageCount?: number;
  }

  let { proposal, messageCount = 0 }: Props = $props();

  let process = $derived(deriveProposalProcess(proposal, messageCount));
</script>

<section
  class="process-card"
  aria-labelledby="proposal-process-heading"
  data-testid="proposal-process"
>
  <h2 id="proposal-process-heading">Ablauf dieses Antrags</h2>

  <p class="summary">{process.summary}</p>

  {#if process.deadlineAt && process.deadlineLabel}
    <p class="deadline">
      <span>{process.deadlineLabel}</span>
      <time datetime={process.deadlineAt}>
        {formatDateTime(process.deadlineAt)}
      </time>
    </p>
  {/if}

  <ol class="steps" aria-label="Schritte dieses Antrags">
    {#each process.steps as step, index}
      <li
        class:complete={step.state === "complete"}
        class:current={step.state === "current"}
        aria-current={step.state === "current" ? "step" : undefined}
        aria-label={`${step.label}: ${step.state === "complete" ? "abgeschlossen" : step.state === "current" ? "aktuell" : "steht noch aus"}`}
        data-testid={`proposal-process-step-${step.id}`}
      >
        <span class="marker" aria-hidden="true">
          {step.state === "complete" ? "✓" : index + 1}
        </span>
        <span>{step.label}</span>
      </li>
    {/each}
  </ol>

  <!-- Zero is left out: what has not happened needs no counter. -->
  <p class="facts">
    {#if process.vetoCount}<span data-testid="proposal-process-vetoes"
        >{process.vetoCount}
        {process.vetoCount === 1 ? "Veto" : "Vetos"}</span
      >{/if}
    {#if process.messageCount}<span data-testid="proposal-process-messages"
        >{process.messageCount}
        {process.messageCount === 1 ? "Beitrag" : "Beiträge"}</span
      >{/if}
    {#if process.showVotes}<span data-testid="proposal-process-votes"
        >{process.voteCount
          ? `${process.voteCount} ${process.voteCount === 1 ? "Stimme" : "Stimmen"}`
          : "Noch keine Stimme"}</span
      >{/if}
  </p>
</section>

<style>
  .process-card {
    border-top: 1px solid var(--panel-border);
    padding: 24px 0;
  }
  h2 {
    margin: 0;
    font-size: 1.2rem;
  }
  .summary {
    max-width: 68ch;
    margin: 0.6rem 0 0;
    line-height: 1.55;
  }
  .deadline {
    display: flex;
    flex-wrap: wrap;
    gap: 0.2rem 0.6rem;
    margin: 0.8rem 0 0;
  }
  .deadline span,
  .facts {
    color: var(--muted);
  }
  .deadline time {
    font-weight: 650;
  }
  .steps {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(130px, 1fr));
    gap: 0.5rem 1rem;
    padding: 0;
    margin: 1.25rem 0 0;
    list-style: none;
  }
  .steps li {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    min-width: 0;
    color: var(--muted);
    font-size: 0.92rem;
  }
  .steps li.complete {
    color: var(--accent);
  }
  .steps li.current {
    color: var(--text);
    font-weight: 700;
  }
  .marker {
    display: grid;
    flex: 0 0 28px;
    width: 28px;
    height: 28px;
    box-sizing: border-box;
    place-items: center;
    border: 1px solid currentColor;
    border-radius: 50%;
    font-size: 0.78rem;
  }
  .current .marker {
    border-color: transparent;
    background: var(--accent);
    color: var(--bg);
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem 1.1rem;
    margin: 1.1rem 0 0;
    font-size: 0.92rem;
  }
  .facts:empty {
    display: none;
  }
  @media (max-width: 620px) {
    .steps {
      grid-template-columns: 1fr;
    }
  }
</style>
