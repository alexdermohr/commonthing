<script lang="ts">
  import { onMount, tick } from "svelte";
  import { page } from "$app/stores";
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
  // The address names the open section. Without one, wide screens show the
  // first section beside the menu and phones show the menu alone.
  const SECTIONS = [
    {
      id: "meine-garnrolle",
      title: "Meine Garnrolle",
      hint: "Profil, Ort und Sichtbarkeit",
    },
    {
      id: "meine-gemeinschaften",
      title: "Meine Gemeinschaften",
      hint: "Hausgemeinschaften und Einladungen",
    },
    {
      id: "benachrichtigungen",
      title: "Benachrichtigungen",
      hint: "Hinweise auf diesem Gerät",
    },
    {
      id: "konto-und-sicherheit",
      title: "Konto & Sicherheit",
      hint: "Anmeldung, Geräte und Zugänge",
    },
  ];
  let guest = $derived($authStore.state === "unauthenticated");
  let opened = $derived.by(() => {
    const id = $page.url.hash.slice(1);
    return SECTIONS.some((section) => section.id === id) ? id : "";
  });
  let shown = $derived(
    guest ? "konto-und-sicherheit" : opened || "meine-garnrolle",
  );
  let previous: string | null = null;
  $effect(() => {
    const id = opened;
    const changed = previous !== null && previous !== id;
    previous = id;
    if (!changed) return;
    void tick().then(() => {
      window.scrollTo(0, 0);
      if (id) document.getElementById(id)?.focus({ preventScroll: true });
    });
  });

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
  <main class="container" class:opened={opened && !guest}>
    <div class="page-header">
      <h1>Einstellungen</h1>
      {#if guest}
        <p class="intro">
          Melde dich an, um dein Profil, deine Benachrichtigungen und dein Konto
          zu verwalten.
        </p>
      {/if}
    </div>
    <a class="back touch-target" href="/settings">Alle Einstellungen</a>

    <div class="settings-layout">
      <aside
        class="panel settings-menu"
        aria-label="Einstellungsmenü"
        data-testid="settings-menu"
      >
        {#if !guest}
          <nav class="menu-links" aria-label="Einstellungsbereiche">
            {#each SECTIONS as { id, title, hint } (id)}
              {#if id !== "meine-gemeinschaften" || $authStore.authenticated}
                <a
                  href={`#${id}`}
                  class:shown={shown === id}
                  aria-current={opened === id ? "true" : undefined}
                >
                  <strong>{title}</strong>
                  <span>{hint}</span>
                </a>
              {/if}
            {/each}
          </nav>
        {/if}

        <div class="col">
          <label class="menu-heading" for="theme-select"
            ><strong>Darstellung</strong></label
          >
          <select
            id="theme-select"
            class="theme-select touch-target"
            data-wg-theme-control
            data-testid="theme-select"
          >
            <option value="system">Wie das Gerät</option>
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

      <div class="settings-content">
        {#if !guest}
          <div class="panel" class:closed={shown !== "meine-garnrolle"}>
            <MyGarnrolleSection
              accounts={data.accounts}
              accountsLoadError={data.accountsLoadError}
            />
          </div>

          {#if $authStore.authenticated}
            <section
              id="meine-gemeinschaften"
              class="panel"
              class:closed={shown !== "meine-gemeinschaften"}
              aria-labelledby="circles-heading"
              tabindex="-1"
            >
              <h2 id="circles-heading">Meine Gemeinschaften</h2>
              {#if AudienceCircleControls}
                <AudienceCircleControls
                  selectedAccountId={$authStore.account_id ?? ""}
                  embedded
                />
              {:else if circleLoadFailed}
                <div class="lazy-status" role="alert">
                  <p>Hausgemeinschaften konnten nicht geladen werden.</p>
                  <button
                    class="btn secondary touch-target"
                    type="button"
                    onclick={loadAudienceCircles}>Erneut versuchen</button
                  >
                </div>
              {:else}
                <p class="lazy-status" role="status">
                  Hausgemeinschaften werden geladen …
                </p>
              {/if}
            </section>
          {/if}

          <div class="panel" class:closed={shown !== "benachrichtigungen"}>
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
        <div
          id="konto-und-sicherheit"
          class="panel"
          class:closed={shown !== "konto-und-sicherheit"}
          tabindex="-1"
        >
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
    padding: clamp(1rem, 3vw, 2.5rem) 1rem 4rem;
  }

  .container {
    max-width: 65rem;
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
  .lazy-status p,
  h2 {
    margin: 0;
  }

  h2 {
    margin-bottom: 0.75rem;
    font-size: 1.3rem;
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

  .settings-content > .panel {
    padding: clamp(1rem, 3vw, 1.5rem);
  }

  /* Focus targets of the menu, not controls. A deep link keeps the title. */
  .settings-content > .panel,
  .settings-content :global(:is(#meine-garnrolle, #benachrichtigungen)) {
    outline: none;
    scroll-margin-top: 14rem;
  }

  .settings-content > .closed,
  .back {
    display: none;
  }

  .menu-links a {
    display: grid;
    padding: 0.6rem;
    border-radius: 10px;
    color: var(--text);
    text-decoration: none;
  }

  .menu-links a:hover,
  .menu-links .shown {
    background: var(--accent-soft);
  }

  .menu-links span,
  .diagnostics-link {
    color: var(--muted);
    font-size: 0.82rem;
  }

  .menu-links :is(.shown, a:hover) span {
    color: var(--text);
  }

  .diagnostics-link,
  .back {
    align-items: center;
    width: fit-content;
  }

  .diagnostics-link {
    display: inline-flex;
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

  .lazy-status {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
  }

  /* Phones: either the menu or one section. */
  @media (max-width: 860px) {
    .settings-layout {
      grid-template-columns: minmax(0, 1fr);
    }

    .settings-menu {
      position: static;
    }

    .menu-links a {
      padding: 0.8rem 0.25rem;
      border-radius: 0;
      border-bottom: 1px solid var(--panel-border);
    }

    .menu-links .shown:not(:hover) {
      background: none;
    }

    .menu-links .shown:not(:hover) span {
      color: var(--muted);
    }

    .container:not(.opened):has(.menu-links) .settings-content,
    .opened .settings-menu {
      display: none;
    }

    .opened .back {
      display: inline-flex;
      margin-bottom: 0.75rem;
      color: var(--accent);
      font-weight: 650;
      text-decoration: none;
    }

    .back::before {
      margin-right: 0.4rem;
      content: "‹";
      font-size: 1.4rem;
    }

    .opened .page-header {
      position: absolute;
      width: 1px;
      height: 1px;
      margin: 0;
      overflow: hidden;
      clip-path: inset(50%);
    }
  }
</style>
