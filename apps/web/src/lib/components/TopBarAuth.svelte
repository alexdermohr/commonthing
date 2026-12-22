<script lang="ts">
  import {
    countUnreadDirectMessages,
    unreadMessageBadgeLabel,
    unreadMessageAccessibleCount,
  } from "./topBarAttentionState";
  import SiteMenu from "./SiteMenu.svelte";
  import { navigateSiteLink } from "$lib/stores/siteNavigation";
  import { onMount } from "svelte";
  import {
    accountAttentionRuntime,
    retainAccountAttentionRuntime,
  } from "$lib/accountAttentionRuntime";
  import { authStore } from "$lib/auth/store";
  import { deriveTopBarAuthView } from "./topBarAuthState";

  let authView = $derived.by(() => deriveTopBarAuthView($authStore));
  const unread = $derived(
    $accountAttentionRuntime.accountId === $authStore.account_id
      ? countUnreadDirectMessages($accountAttentionRuntime.conversations)
      : 0,
  );
  const inboxLabel = $derived(
    unread
      ? `Private Nachrichten, ${unreadMessageAccessibleCount(unread)}`
      : "Private Nachrichten",
  );
  let weberApplicationState = $derived.by(
    () => $accountAttentionRuntime.weberApplicationState,
  );
  let pendingWeberApplication = $derived.by(
    () => weberApplicationState === "pending",
  );
  let guestBadgeHref = $derived.by(() =>
    weberApplicationState === "available"
      ? "/antraege#antrag-stellen"
      : "/antraege",
  );
  let guestBadgeAction = $derived.by(() =>
    weberApplicationState === "pending"
      ? "Weberstatus beantragt"
      : weberApplicationState === "available"
        ? "Weber werden"
        : "Weberstatus wird geprüft",
  );
  let guestBadgeTitle = $derived.by(() =>
    weberApplicationState === "pending"
      ? "Weberstatus beantragt – Antrag ansehen"
      : weberApplicationState === "available"
        ? "Weberstatus beantragen"
        : "Weberstatus wird geprüft",
  );
  let guestBadgeCompactSymbol = $derived.by(() =>
    weberApplicationState === "pending"
      ? "◌"
      : weberApplicationState === "available"
        ? "G"
        : "…",
  );

  function retryAuth() {
    void authStore.checkAuth({ force: true });
  }

  onMount(() => retainAccountAttentionRuntime());
</script>

<div class="auth-slot">
  {#if authView.isGuest}
    <a
      class:pending={pendingWeberApplication}
      class="guest-badge"
      href={guestBadgeHref}
      onclick={(event) => navigateSiteLink(event, guestBadgeHref)}
      data-state={weberApplicationState}
      data-testid="topbar-guest-badge"
      aria-label={`Rolle: Gast – ${guestBadgeAction}`}
      title={guestBadgeTitle}
    >
      <span class="guest-badge-role">Gast</span>
      <span class="guest-badge-cta">{guestBadgeAction}</span>
      <span class="guest-badge-compact" aria-hidden="true">
        {guestBadgeCompactSymbol}
      </span>
    </a>
  {/if}

  {#if authView.showAccountLink}
    {#if authView.showRetry}
      <button
        type="button"
        class="auth-retry"
        onclick={retryAuth}
        aria-label="Anmeldung erneut prüfen"
      >
        <span class="auth-symbol" aria-hidden="true">↻</span>
        <span class="auth-label">{authView.retryLabel}</span>
      </button>
    {/if}
  {:else if authView.showLoginLink}
    <a class="login-entry" href="/login" title="Anmelden" aria-label="Anmelden">
      <span class="auth-label">Anmelden</span>
    </a>
  {:else}
    <button
      type="button"
      class="login-entry"
      onclick={retryAuth}
      aria-label="Anmeldung erneut prüfen"
    >
      <span class="auth-symbol" aria-hidden="true">↻</span>
      <span class="auth-label">{authView.retryLabel}</span>
    </button>
  {/if}
  {#if authView.showAccountLink}
    <a
      class="message-entry"
      href="/nachrichten"
      onclick={(event) => navigateSiteLink(event, "/nachrichten")}
      aria-label={inboxLabel}
      title={inboxLabel}
    >
      <svg
        aria-hidden="true"
        width="22"
        height="22"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linejoin="round"
      >
        <rect x="2" y="4.5" width="20" height="15" rx="3" /><path
          d="m3 6 9 7 9-7"
        />
      </svg>
      {#if unread}<span class="unread" aria-hidden="true"
          >{unreadMessageBadgeLabel(unread)}</span
        >{/if}
    </a>
  {/if}
  <SiteMenu />
</div>

<style>
  .auth-slot {
    grid-column: 2;
    justify-self: end;
    position: relative;
    display: flex;
    align-items: center;
    gap: 0.35rem;
    pointer-events: auto;
  }

  :is(.message-entry, .login-entry, .auth-retry, .guest-badge):focus-visible {
    outline: 3px solid var(--accent, currentColor);
    outline-offset: 2px;
  }

  .guest-badge {
    box-sizing: border-box;
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    min-height: 44px;
    padding: 0 0.75rem;
    border: 1px solid var(--accent);
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--accent);
    text-decoration: none;
    font: inherit;
    font-weight: 700;
    white-space: nowrap;
  }

  .guest-badge-role {
    font-size: 0.75rem;
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }

  .guest-badge-cta {
    font-size: 0.75rem;
    opacity: 0.9;
  }

  .guest-badge-compact {
    display: none;
    font-size: 0.9rem;
    line-height: 1;
  }

  .message-entry,
  .login-entry,
  .auth-retry {
    display: grid;
    place-items: center;
    min-height: 44px;
    padding: 0 0.9rem;
    border: 1px solid var(--panel-border-strong);
    border-radius: 999px;
    background: var(--panel);
    color: var(--text);
    text-decoration: none;
    font: inherit;
    font-weight: 600;
  }

  .message-entry {
    box-sizing: border-box;
    width: 44px;
    padding: 0;
    position: relative;
    background: var(--panel-solid);
  }
  .unread {
    position: absolute;
    top: -2px;
    right: -3px;
    border-radius: 1rem;
    padding: 0 0.28rem;
    font-size: 0.72rem;
    color: var(--bg);
    background: var(--accent);
    line-height: 1.45;
  }
  .auth-symbol {
    display: none;
    font-size: 1.15rem;
    line-height: 1;
  }

  .auth-retry {
    min-width: 44px;
    min-height: 44px;
    max-width: 9rem;
    padding: 0 0.65rem;
    font-size: 0.75rem;
  }

  @container maptopbar (max-width: 760px) {
    .guest-badge {
      box-sizing: border-box;
      width: 44px;
      min-width: 44px;
      gap: 0;
      justify-content: center;
      padding: 0;
    }

    .guest-badge-role,
    .guest-badge-cta {
      display: none;
    }

    .guest-badge-compact {
      display: inline;
    }
  }

  @container maptopbar (max-width: 486px) {
    .auth-slot {
      gap: 0.125rem;
    }

    /* An anonymous visitor only has the login link and the menu up here,
     * so the link keeps its word even at 320 px: a lone arrow symbol does
     * not say "Anmelden" to someone who has never seen the app. Status
     * buttons with long texts still collapse to their symbol. */
    .login-entry:not(a),
    .auth-retry {
      box-sizing: border-box;
      width: 44px;
      min-width: 44px;
      min-height: 44px;
      padding: 0;
    }

    a.login-entry {
      padding: 0 0.75rem;
    }

    :is(.login-entry:not(a), .auth-retry) .auth-symbol,
    .guest-badge-compact {
      display: inline;
    }

    :is(.login-entry:not(a), .auth-retry) .auth-label,
    .guest-badge-role,
    .guest-badge-cta {
      display: none;
    }

    .guest-badge {
      box-sizing: border-box;
      width: 44px;
      min-width: 44px;
      gap: 0;
      justify-content: center;
      padding: 0;
    }
  }
</style>
