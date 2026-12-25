<script lang="ts">
  import {
    proposalStatusLabel,
    proposalTitle,
    type Proposal,
  } from "$lib/api/governance";

  let { proposals, label }: { proposals: Proposal[]; label: string } = $props();

  const isOpen = (proposal: Proposal) =>
    proposal.status === "consent" || proposal.status === "voting";

  /** One unit is enough to decide whether to act today. */
  function timeLeft(proposal: Proposal): string {
    const seconds = proposal.remaining_seconds;
    if (!isOpen(proposal) || seconds === undefined) return "";
    const days = Math.floor(seconds / 86_400);
    if (days > 0) return `noch ${days} ${days === 1 ? "Tag" : "Tage"}`;
    const hours = Math.floor(seconds / 3_600);
    if (hours > 0) return `noch ${hours} Std.`;
    return seconds > 0 ? "endet in Kürze" : "Frist abgelaufen";
  }
</script>

<ul class="fp-rows" aria-label={label}>
  {#each proposals as proposal (proposal.id)}
    {@const left = timeLeft(proposal)}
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
