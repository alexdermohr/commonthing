<script lang="ts">
  import {
    requestAccess,
    revokeAccess,
    type Access,
    type AccessRequest,
  } from "$lib/api/access";
  import { formatDate } from "$lib/utils/formatDate";

  interface Props {
    accesses: Access[];
    onrevoked: () => void;
  }

  let { accesses, onrevoked }: Props = $props();

  const ANSWERS: Record<AccessRequest, string> = {
    mailed:
      "Wir haben dir einen Bestätigungslink geschickt. Öffne ihn in diesem Browser, dann wird der Schlüssel angezeigt.",
    limit: "Du hast schon 20 Zugänge. Widerrufe zuerst einen davon.",
    failed: "Der Zugang konnte nicht angefordert werden.",
  };

  let name = $state("");
  let busy = $state("");
  let notice = $state("");
  let failed = $state(false);

  async function run(task: string, action: () => Promise<void>) {
    if (busy) return;
    busy = task;
    notice = "";
    failed = false;
    try {
      await action();
    } catch (cause) {
      console.error(cause);
      failed = true;
      notice = "Netzwerkfehler. Bitte versuche es noch einmal.";
    } finally {
      busy = "";
    }
  }

  const request = () =>
    run("request", async () => {
      const answer = await requestAccess(name.trim());
      failed = answer !== "mailed";
      notice = ANSWERS[answer];
      if (!failed) name = "";
    });

  const revoke = (access: Access) =>
    run(access.device_id, async () => {
      failed = !(await revokeAccess(access.device_id));
      notice = failed
        ? `„${access.name}“ konnte nicht widerrufen werden.`
        : `„${access.name}“ ist widerrufen.`;
      if (!failed) onrevoked();
    });
</script>

<div data-testid="access-section">
  <h3>Zugänge für Programme</h3>
  {#if accesses.length}
    <ul>
      {#each accesses as access (access.device_id)}
        <li>
          <div>
            <strong>{access.name}</strong>
            <div class="muted">
              Zuletzt aktiv: {formatDate(access.last_active)} · Gültig bis:
              {formatDate(access.expires_at)}
            </div>
          </div>
          <button
            type="button"
            aria-label={`${access.name} widerrufen`}
            disabled={!!busy}
            onclick={() => void revoke(access)}
            >{busy === access.device_id
              ? "Einen Moment…"
              : "Widerrufen"}</button
          >
        </li>
      {/each}
    </ul>
  {/if}
  <details>
    <summary>Neuen Zugang einrichten</summary>
    <p class="muted">
      Ein Zugang darf alles, was du darfst. Er gilt 90 Tage, lässt sich
      jederzeit widerrufen und endet, wenn du dich auf allen Geräten abmeldest.
    </p>
    <form
      onsubmit={(event) => {
        event.preventDefault();
        if (name.trim()) void request();
      }}
    >
      <label for="access-name">Name des neuen Zugangs</label>
      <div class="row">
        <input
          id="access-name"
          maxlength="80"
          required
          autocomplete="off"
          placeholder="Zum Beispiel: Werkstattrechner"
          bind:value={name}
        />
        <button type="submit" disabled={!!busy || !name.trim()}
          >{busy === "request" ? "Einen Moment…" : "Zugang einrichten"}</button
        >
      </div>
    </form>
  </details>
  <p class:error={failed} role={failed ? "alert" : "status"}>{notice}</p>
</div>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 0.75rem;
  }
  summary {
    padding: 0.6rem 0;
    cursor: pointer;
  }
  h3 {
    margin: 0;
    font-size: 1rem;
  }
  p {
    margin: 0;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 0.6rem 0;
    border-bottom: 1px solid var(--panel-border);
    overflow-wrap: anywhere;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  input,
  button {
    min-height: 44px;
    padding: 0.45rem 0.9rem;
    border-radius: 12px;
    border: 1px solid var(--panel-border);
    background: transparent;
    color: inherit;
    font: inherit;
  }
  input {
    flex: 1 1 14rem;
    min-width: 0;
  }
  button {
    padding-inline: 1.1rem;
    border-color: var(--panel-border-strong);
    border-radius: 999px;
    font-weight: 650;
    cursor: pointer;
  }
  button[disabled] {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .muted {
    opacity: 0.75;
    font-size: 0.9rem;
  }
  .error {
    color: var(--danger);
  }
</style>
