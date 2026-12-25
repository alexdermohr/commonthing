<script lang="ts">
  import { createSachProposal, type Proposal } from "$lib/api/governance";
  import { repeatableKeys } from "$lib/utils/operationKey";

  interface Props {
    id: string;
    centerId?: string | undefined;
    nodeId?: string | undefined;
    onCreated: (proposal: Proposal) => void;
  }

  let {
    id,
    centerId = undefined,
    nodeId = undefined,
    onCreated,
  }: Props = $props();

  let title = $state("");
  let summary = $state("");
  let submitting = $state(false);
  let error = $state("");
  let open = $state(false);
  const { keyFor, forget } = repeatableKeys();

  async function submit() {
    if (submitting || !title.trim()) return;
    submitting = true;
    error = "";
    try {
      const proposal = await createSachProposal(
        title,
        summary,
        centerId,
        nodeId,
        undefined,
        keyFor([title.trim(), summary.trim(), centerId, nodeId]),
      );
      forget();
      title = "";
      summary = "";
      open = false;
      onCreated(proposal);
    } catch (cause) {
      console.error(cause);
      error = "Der Sachantrag konnte nicht gespeichert werden.";
    } finally {
      submitting = false;
    }
  }
</script>

<details class="fp-section fp-disclosure" bind:open>
  <summary>Sachantrag stellen</summary>
  <form
    class="fp-form"
    onsubmit={(event) => {
      event.preventDefault();
      void submit();
    }}
  >
    <label class="fp-field" for={`${id}-title`}
      >Worüber soll entschieden werden?
      <input
        id={`${id}-title`}
        class="fp-control"
        bind:value={title}
        maxlength="200"
        required
      />
    </label>
    <label class="fp-field" for={`${id}-summary`}
      >Begründung
      <textarea
        id={`${id}-summary`}
        class="fp-control"
        bind:value={summary}
        maxlength="2000"
        rows="4"></textarea>
    </label>
    {#if error}<p class="fp-error" role="alert">{error}</p>{/if}
    <button
      type="submit"
      class="fp-button primary"
      disabled={submitting || !title.trim()}
      >{submitting ? "Antrag wird gestellt…" : "Antrag stellen"}</button
    >
  </form>
</details>
