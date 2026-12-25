<script lang="ts">
  import {
    KNOTTING_TOPICS,
    MAX_KNOTTING_TOPICS,
    toggleKnottingTopic,
    type KnottingTopic,
  } from "$lib/knottingTopics";

  interface Props {
    value?: KnottingTopic[];
    disabled?: boolean;
    id?: string;
  }

  let {
    value = $bindable([]),
    disabled = false,
    id = "knotting-topics",
  }: Props = $props();

  function toggle(topic: KnottingTopic) {
    value = toggleKnottingTopic(value, topic);
  }
</script>

<fieldset class="topic-fieldset" aria-describedby={`${id}-help`}>
  <legend
    >Themen <span class="optional"
      >{value.length
        ? `${value.length} von ${MAX_KNOTTING_TOPICS}`
        : `bis zu ${MAX_KNOTTING_TOPICS}`}</span
    ></legend
  >
  <p id={`${id}-help`} class="topic-help">Bestimmen die Farben im Gewebe.</p>
  <div class="topic-options">
    {#each KNOTTING_TOPICS as topic}
      {@const isSelected = value.includes(topic)}
      <button
        type="button"
        class="topic-option"
        class:topic-selected={isSelected}
        aria-pressed={isSelected}
        disabled={disabled ||
          (!isSelected && value.length >= MAX_KNOTTING_TOPICS)}
        onclick={() => toggle(topic)}
      >
        {topic}
      </button>
    {/each}
  </div>
</fieldset>

<style>
  .topic-fieldset {
    min-inline-size: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  .topic-fieldset legend {
    padding: 0;
    font-size: 0.95rem;
    font-weight: 600;
  }

  .optional,
  .topic-help {
    color: var(--muted);
    font-size: 0.85rem;
  }

  .optional {
    font-weight: 400;
  }

  .topic-help {
    margin: 0.1rem 0 0.6rem;
  }

  .topic-options {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .topic-option {
    min-height: 44px;
    padding: 0.45rem 0.7rem;
    border: 1px solid var(--panel-border);
    border-radius: 999px;
    background: transparent;
    color: var(--text);
    font: inherit;
    cursor: pointer;
  }

  .topic-option:hover:not(:disabled),
  .topic-option.topic-selected {
    border-color: var(--accent);
  }

  .topic-option.topic-selected {
    background: var(--accent-soft);
  }

  .topic-option:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .topic-option:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .topic-option.topic-selected:disabled {
    opacity: 0.75;
  }
</style>
