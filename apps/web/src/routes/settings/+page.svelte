<script lang="ts">
  import { onMount } from "svelte";
  import { navigateSiteLink } from "$lib/stores/siteNavigation";
  import MyGarnrolleSection from "$lib/components/MyGarnrolleSection.svelte";
  import { authStore } from "$lib/auth/store";
  import type { PageData } from "./$types";

  interface Props {
    data: PageData;
  }

  let { data }: Props = $props();
  let NotificationSettings:
    | typeof import("$lib/components/NotificationSettings.svelte").default
    | null = $state(null);
  let AccountSection:
    | typeof import("$lib/components/AccountSection.svelte").default
    | null = $state(null);
  let AudienceCircleControls:
    | typeof import("$lib/components/panels/AudienceCircleControls.svelte").default
    | null = $state(null);
  let circleLoadFailed = $state(false);
  let notificationLoadFailed = $state(false);
  let accountLoadFailed = $state(false);

  async function loadAudienceCircles(): Promise<void> {
    circleLoadFailed = false;
    try {
      const module =
        await import("$lib/components/panels/AudienceCircleControls.svelte");
      AudienceCircleControls = module.default;
    } catch {
      circleLoadFailed = true;
    }
  }

  async function loadNotificationSettings(): Promise<void> {
    notificationLoadFailed = false;
    try {
      const module =
        await import("$lib/components/NotificationSettings.svelte");
      NotificationSettings = module.default;
    } catch {
      notificationLoadFailed = true;
    }
  }

  async function loadAccountSection(): Promise<void> {
    accountLoadFailed = false;
    try {
      const module = await import("$lib/components/AccountSection.svelte");
      AccountSection = module.default;
    } catch {
      accountLoadFailed = true;
    }
  }

  onMount(() => {
    void loadAudienceCircles();
    void loadNotificationSettings();
    void loadAccountSection();
  });
</script>

<svelte:head>
  <title>Einstellungen – commonThing</title>
</svelte:head>

<div class="settings-page">
  <main class="container">
    <div class="page-header">
      <h1>Einstellungen</h1>
      {#if $authStore.state === "unauthenticated"}
        <p class="intro">
          Melde dich an, um dein Profil, deine Benachrichtigungen und dein Konto
          zu verwalten.
        </p>
      {/if}
    </div>

    <div class="settings-layout">
      <aside
        class="panel settings-menu"
        aria-label="Einstellungsmenü"
        data-testid="settings-menu"
      >
        {#if $authStore.state !== "unauthenticated"}<div class="col">
            <nav class="menu-links" aria-label="Einstellungsbereiche">
              <a href="#meine-garnrolle">
                <strong>Meine Garnrolle</strong>
                <span>Profil, Kartenanker und Sichtbarkeit</span>
              </a>
              {#if $authStore.authenticated}
                <a href="#meine-gemeinschaften">
                  <strong>Meine Gemeinschaften</strong>
                  <span>Hausgemeinschaften und Einladungen</span>
                </a>
              {/if}
              <a href="#benachrichtigungen">
                <strong>Benachrichtigungen</strong>
                <span>Push-Hinweise und dieses Gerät</span>
              </a>
              <a href="#konto-und-sicherheit">
                <strong>Konto &amp; Sicherheit</strong>
                <span>Sitzungen, Geräte und Anmeldung</span>
              </a>
            </nav>
          </div>{/if}

        <div class="col appearance-section">
          <label class="menu-heading" for="theme-select"
            ><strong>Darstellung</strong></label
          >
          <p class="menu-hint">
            „System“ folgt deinem Gerät. Die Auswahl gilt nur in diesem Browser.
          </p>
          <select
            id="theme-select"
            class="theme-select touch-target"
            data-wg-theme-control
            data-testid="theme-select"
          >
            <option value="system">System</option>
            <option value="light">Hell</option>
            <option value="dark">Dunkel</option>
          </select>
        </div>

        <a
          class="diagnostics-link touch-target"
          href="/build"
          onclick={(event) => navigateSiteLink(event, "/build")}
          data-testid="build-diagnostics-link"
        >
          Technische Informationen
        </a>
      </aside>

      <div class="col settings-content">
        {#if $authStore.state !== "unauthenticated"}<section
            class="panel primary-card"
            aria-label="Meine Garnrolle"
          >
            <MyGarnrolleSection
              accounts={data.accounts}
              accountsLoadError={data.accountsLoadError}
            />
            <div id="meine-gemeinschaften">
              {#if AudienceCircleControls}
                <AudienceCircleControls
                  selectedAccountId={$authStore.account_id ?? ""}
                />
              {:else if circleLoadFailed}
                <p class="lazy-status" role="alert">
                  Hausgemeinschaften konnten nicht geladen werden.
                  <button
                    class="btn secondary touch-target"
                    type="button"
                    onclick={loadAudienceCircles}>Erneut versuchen</button
                  >
                </p>
              {:else}
                <p class="lazy-status" role="status">
                  Hausgemeinschaften werden geladen …
                </p>
              {/if}
            </div>
          </section>

          <div class="panel notification-card">
            {#if NotificationSettings}
              <NotificationSettings />
            {:else if notificationLoadFailed}
              <div id="benachrichtigungen" class="lazy-status" role="alert">
                <p>Benachrichtigungen konnten nicht geladen werden.</p>
                <button
                  class="btn secondary touch-target"
                  type="button"
                  onclick={loadNotificationSettings}>Erneut versuchen</button
                >
              </div>
            {:else}
              <p id="benachrichtigungen" class="lazy-status" role="status">
                Benachrichtigungen werden geladen …
              </p>
            {/if}
          </div>
        {/if}
        <div id="konto-und-sicherheit" class="panel">
          {#if AccountSection}
            <AccountSection />
          {:else if accountLoadFailed}
            <div class="lazy-status" role="alert">
              <p>Konto &amp; Sicherheit konnte nicht geladen werden.</p>
              <button
                class="btn secondary touch-target"
                type="button"
                onclick={loadAccountSection}>Erneut versuchen</button
              >
            </div>
          {:else}
            <p class="lazy-status" role="status">
              Konto &amp; Sicherheit wird geladen …
            </p>
          {/if}
        </div>
      </div>
    </div>
  </main>
</div>

<style>
  .settings-page {
    min-height: 100dvh;
    padding: clamp(1rem, 3vw, 2.5rem) 1rem 4rem;
  }

  .container {
    max-width: 75rem;
    margin: auto;
  }

  .page-header {
    display: grid;
    gap: 0.5rem;
    margin-bottom: clamp(1rem, 3vw, 1.75rem);
  }

  .page-header h1,
  .intro,
  .menu-heading,
  .menu-hint,
  .lazy-status p {
    margin: 0;
  }

  .settings-layout {
    display: grid;
    grid-template-columns: minmax(15rem, 18rem) minmax(0, 1fr);
    align-items: start;
    gap: clamp(1rem, 3vw, 2rem);
  }

  .settings-menu {
    position: sticky;
    top: calc(44px + 0.7rem + 1rem + 1px);
    display: grid;
    gap: 1rem;
  }

  .menu-links a {
    display: grid;
    padding: 0.6rem;
    color: var(--text);
    text-decoration: none;
  }

  .menu-links span,
  .menu-hint,
  .diagnostics-link {
    color: var(--muted);
    font-size: 0.82rem;
  }

  .diagnostics-link {
    display: inline-flex;
    align-items: center;
    width: fit-content;
  }

  .theme-select {
    padding: 0.5rem 0.75rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 12px;
    background: var(--panel-solid);
    color: var(--text);
  }

  .touch-target {
    min-height: 44px;
  }

  .primary-card,
  .notification-card {
    padding: 0;
  }

  .primary-card :global(.my-garnrolle) {
    padding: clamp(1rem, 3vw, 1.5rem);
  }

  .lazy-status {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    padding: clamp(1rem, 3vw, 1.5rem);
  }

  @media (max-width: 860px) {
    .settings-layout {
      grid-template-columns: 1fr;
    }

    .settings-menu {
      position: static;
    }
  }

  @media (max-width: 620px) {
    .lazy-status {
      align-items: stretch;
      flex-direction: column;
    }
  }
</style>
