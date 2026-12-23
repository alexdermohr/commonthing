<script lang="ts">
  import {
    requestAccess,
    revokeAccess,
    type Access,
    type AccessRequest,
  } from "$lib/api/access";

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

  function formatDate(value: string): string {
    return new Intl.DateTimeFormat("de-DE", { dateStyle: "medium" }).format(
      new Date(value),
    );
  }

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

<div class="access" data-testid="access-section">
  <h3>Zugänge ohne Browser</h3>
  <p class="muted">
    Damit arbeiten Programme mit deiner Garnrolle. Ein Zugang darf alles, was du
    darfst, gilt 90 Tage und lässt sich jederzeit widerrufen. Er endet auch,
    wenn du dich auf allen Geräten abmeldest.
  </p>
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
            >{busy === access.device_id ? "Einen Moment…" : "Widerrufen"}</button
          >
        </li>
      {/each}
    </ul>
  {/if}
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
  <p class:error={failed} role={failed ? "alert" : "status"}>{notice}</p>
</div>

<style>
  .access,
  form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  h3 {
    font-size: 1rem;
    margin: 0;
  }
  p {
    margin: 0;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 12px;
    border-radius: 6px;
    border: 1px solid var(--panel-border, rgba(255, 255, 255, 0.08));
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
    border-radius: 6px;
    border: 1px solid var(--panel-border, rgba(255, 255, 255, 0.12));
    background: transparent;
    color: inherit;
    font: inherit;
  }
  input {
    flex: 1 1 14rem;
    min-width: 0;
  }
  button {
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
    color: var(--color-danger, #ff6b6b);
  }
</style>
