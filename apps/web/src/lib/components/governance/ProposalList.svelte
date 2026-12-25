<script lang="ts">
  import {
    proposalStatusLabel,
    proposalTitle,
    remainingLabel,
    type Proposal,
  } from "$lib/api/governance";

  let { proposals, label }: { proposals: Proposal[]; label: string } = $props();
</script>

<ul class="fp-rows" aria-label={label}>
  {#each proposals as proposal (proposal.id)}
    {@const left =
      proposal.status === "consent" || proposal.status === "voting"
        ? remainingLabel(proposal.remaining_seconds)
        : ""}
    <li>
      <a
        class="fp-row"
        href={`/antraege?id=${encodeURIComponent(proposal.id)}`}
      >
        <span>
          {proposalTitle(proposal)}
          <small
            >{proposalStatusLabel(proposal)}{#if left}<span class="left"
                >&nbsp;· {left}</span
              >{/if}</small
          >
        </span>
      </a>
    </li>
  {/each}
</ul>

<style>
  .left {
    white-space: nowrap;
  }
</style>
