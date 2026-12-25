<script lang="ts">
  let {
    from = $bindable(""),
    until = $bindable(""),
    error,
    disabled = false,
  }: {
    from: string;
    until: string;
    error: string;
    disabled?: boolean;
  } = $props();
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
</script>

<fieldset {disabled}>
  <legend>Termin (optional)</legend>
  <small>Ortszeit dieses Geräts · {zone}</small>
  <label>Beginn<input type="datetime-local" bind:value={from} /></label>
  <label
    >Ende (optional)<input type="datetime-local" bind:value={until} /></label
  >
  {#if error}<span role="alert">{error}</span>{/if}
</fieldset>

<style>
  fieldset {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
    display: grid;
    gap: 0.45rem;
  }
  legend {
    font-size: 0.95rem;
    font-weight: 600;
    padding: 0;
  }
  small {
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  label {
    display: grid;
    gap: 0.25rem;
    min-width: 0;
  }
  input {
    font: inherit;
    font-size: 1rem;
    box-sizing: border-box;
    min-width: 0;
    width: 100%;
    min-height: 44px;
    padding: 0.4rem 0.75rem;
    border: 1px solid var(--panel-border-strong);
    color: var(--text);
    background: var(--panel-solid);
    border-radius: 10px;
  }
  span {
    color: var(--danger);
  }
</style>
