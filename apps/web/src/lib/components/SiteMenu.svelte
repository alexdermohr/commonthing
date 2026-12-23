<script lang="ts">
  import { tick } from "svelte";
  import { page } from "$app/stores";
  import { authStore } from "$lib/auth/store";
  import { deriveTopBarAuthView } from "./topBarAuthState";
  import { navigateSiteLink } from "$lib/stores/siteNavigation";

  let menu: HTMLDetailsElement | undefined = $state();
  let trigger: HTMLElement | undefined = $state();
  let helpOpen = $state(false);
  const auth = $derived(deriveTopBarAuthView($authStore));
  const links = $derived([
    {
      title: "Gewebe",
      items: [
        { href: "/map", label: "Karte" },
        { href: "/commons", label: "Einträge" },
        { href: "/gespraeche", label: "Gespräche" },
        { href: "/antraege", label: "Anträge und Entscheidungen" },
      ],
    },
    ...(auth.showAccountLink
      ? [
          {
            title: "Mein Gewebe",
            items: [
              { href: "/nachrichten", label: "Nachrichten" },
              { href: "/settings#meine-garnrolle", label: "Meine Garnrolle" },
              {
                href: "/settings#meine-gemeinschaften",
                label: "Meine Gemeinschaften",
              },
            ],
          },
        ]
      : []),
    {
      title: "Weiteres",
      items: [
        { href: "/settings", label: "Einstellungen" },
        { href: "/impressum", label: "Impressum" },
        { href: "/datenschutz", label: "Datenschutz" },
      ],
    },
  ]);
  function close(restore = false) {
    if (!menu?.open) return;
    menu.open = false;
    helpOpen = false;
    if (restore) void tick().then(() => trigger?.focus());
  }
  function outside(event: PointerEvent) {
    if (menu?.open && !menu.contains(event.target as Node)) close();
  }
  function keydown(event: KeyboardEvent) {
    if (menu?.open && !event.defaultPrevented && event.key === "Escape") {
      event.preventDefault();
      event.stopImmediatePropagation();
      close(true);
    }
  }
  function follow(event: MouseEvent, href: string) {
    if (
      event.button !== 0 ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey ||
      event.altKey ||
      event.defaultPrevented
    )
      return;
    const { pathname, search, hash } = $page.url;
    if (
      href === pathname + search + hash ||
      (href === "/map" && pathname === "/map")
    ) {
      event.preventDefault();
      close(true);
      return;
    }
    close();
    navigateSiteLink(event, href);
  }
  function current(href: string) {
    if (href.includes("#")) return $page.url.pathname + $page.url.hash === href;
    if (href !== $page.url.pathname) return false;
    return !["#meine-garnrolle", "#meine-gemeinschaften"].includes(
      $page.url.hash,
    );
  }
</script>

<svelte:window onpointerdown={outside} onkeydowncapture={keydown} />
<details
  class="site-menu"
  bind:this={menu}
  data-testid="site-menu"
  ontoggle={() => {
    if (!menu?.open) helpOpen = false;
  }}
>
  <summary
    bind:this={trigger}
    data-testid="site-menu-trigger"
    title="Menü"
    aria-label="Menü"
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
      <path
        d="M10 2h4l.6 2.5 1.3.6 2.3-1.3 2 2-1.3 2.3.6 1.3L22 10v4l-2.5.6-.6 1.3 1.3 2.3-2 2-2.3-1.3-1.3.6L14 22h-4l-.6-2.5-1.3-.6-2.3 1.3-2-2 1.3-2.3-.6-1.3L2 14v-4l2.5-.6.6-1.3-1.3-2.3 2-2 2.3 1.3 1.3-.6Z"
      />
      <circle cx="12" cy="12" r="3.3" />
    </svg>
  </summary>
  <div class="site-menu-panel">
    <div class="menu-heading">
      <strong>Menü</strong><button
        type="button"
        class="menu-close"
        aria-label="Menü schließen"
        onclick={() => close(true)}>×</button
      >
    </div>
    <nav
      class="site-menu-links"
      aria-label="Hauptmenü"
      data-testid="site-menu-links"
    >
      {#each links as group}
        <div class="menu-group">
          <h2>{group.title}</h2>
          {#each group.items as item}
            <a
              href={item.href}
              aria-current={current(item.href) ? "page" : undefined}
              onclick={(event) => follow(event, item.href)}>{item.label}</a
            >
          {/each}
        </div>
      {/each}
      <details class="map-help" bind:open={helpOpen} data-testid="map-help">
        <summary>Karte verstehen</summary>
        <div class="help-content">
          <p>
            Suche zum Beispiel nach einem Tauschort oder öffne ein Zeichen auf
            der Karte. Unter „Beitragen“ kannst du selbst etwas anbieten.
            Einträge heißen hier Knoten, Profile heißen Garnrollen.
          </p>
          <dl class="sign-descriptions">
            <dt>Garnrolle</dt>
            <dd>
              Dein persönlicher Ausgangspunkt im Gewebe. Eine Garnrolle ist nur
              mit freigegebener Kartenposition sichtbar. Die Zahl am Stapel
              zählt Garnrollen. Die Auswahl enthält auch Knoten und Zentren,
              deren Zeichen sich überlagern.
            </dd>
            <dt>Knüpfkern</dt>
            <dd>
              Das diagonale X aus zwei gekreuzten Garnsträngen steht für das
              Anlegen und Bearbeiten eines Knotens.
            </dd>
            <dt>Gesprächsring</dt>
            <dd>
              Der Ring um das X zeigt aktive Gesprächsfäden. Mehr belegte
              Gesprächsfäden vergrößern den Durchmesser bis zu einer Obergrenze;
              ohne aktive Gesprächsfäden fehlt der Ring.
            </dd>
            <dt>Äußere Antragsbögen</dt>
            <dd>
              Die äußeren Bögen zeigen belegte aktive Anträge. Viele Anträge
              werden teilweise gebündelt. Der Bogen zeigt keinen
              Verfahrensstatus.
            </dd>
            <dt>Stimmstiche</dt>
            <dd>
              Stiche am jeweiligen Antragsbogen stehen für die zugehörigen
              Stimmen, nicht für einen allgemeinen Stimmring.
            </dd>
            <dt>Fäden</dt>
            <dd>
              Fäden verbinden sichtbare Ausgangs- und Zielpunkte. Sie zeigen
              belegte aktive Webungsbeziehungen: Knüpfen, Gespräch, Antrag und
              Stimme, nicht jede einzelne vergangene Handlung.
            </dd>
            <dt>Farben</dt>
            <dd>
              Farben zeigen den verfügbaren Themenbezug. Lage, Form, Breite und
              Muster unterscheiden die Fadenarten auch ohne Farbe.
            </dd>
          </dl>
          <p class="sign-note">
            Je nach Zoomstufe und Filter sind nicht alle Zeichen und Fäden
            sichtbar. Die Karte zeigt nur belegte Beziehungen.
          </p>
        </div>
      </details>
    </nav>
  </div>
</details>

<style>
  .site-menu {
    position: static;
    flex-shrink: 0;
    color: var(--text);
  }
  .site-menu > summary,
  .menu-close {
    box-sizing: border-box;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.35rem;
    min-height: 44px;
    min-width: 44px;
    padding: 0 0.75rem;
    border: 1px solid var(--panel-border);
    border-radius: 999px;
    background: var(--panel-solid);
    color: var(--text);
    cursor: pointer;
    font: inherit;
    font-weight: 600;
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  .site-menu > summary {
    width: 44px;
    height: 44px;
    padding: 0;
  }
  .site-menu[open] > summary {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .site-menu-panel {
    position: absolute;
    z-index: 20;
    top: calc(100% + 0.35rem);
    right: 0;
    box-sizing: border-box;
    width: min(21rem, calc(100vw - 24px));
    max-height: calc(100dvh - var(--toolbar-offset, 56px) - 1rem);
    display: flex;
    flex-direction: column;
    border: 1px solid var(--panel-border);
    border-radius: 14px;
    background: var(--panel-solid);
    color: var(--text);
    box-shadow: 0 8px 28px #0003;
    overflow: hidden;
  }
  .menu-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0.25rem 0.55rem 0.25rem 0.85rem;
    border-bottom: 1px solid var(--panel-border);
    flex-shrink: 0;
  }
  .menu-close {
    font-size: 1.5rem;
    padding: 0;
    border: 0;
    background: transparent;
  }
  .site-menu-links {
    overflow: auto;
    overscroll-behavior: contain;
    min-height: 0;
    padding: 0.25rem 0.5rem 0.5rem;
  }
  .menu-group + .menu-group,
  .map-help {
    border-top: 1px solid var(--panel-border);
    margin-top: 0.25rem;
    padding-top: 0.25rem;
  }
  h2 {
    font-size: 0.75rem;
    line-height: 1.3;
    font-weight: 700;
    margin: 0.4rem 0.65rem 0.15rem;
  }
  a,
  .map-help > summary {
    display: flex;
    align-items: center;
    min-height: 44px;
    box-sizing: border-box;
    padding: 0.4rem 0.65rem;
    border-radius: 8px;
    color: var(--text);
    text-decoration: none;
    overflow-wrap: anywhere;
  }
  a:hover,
  a[aria-current="page"],
  .map-help > summary:hover {
    background: var(--panel-hover, #8882);
  }
  a[aria-current="page"] {
    font-weight: 700;
    box-shadow: inset 3px 0 var(--accent, currentColor);
  }
  .map-help > summary {
    cursor: pointer;
    font-weight: 600;
  }
  .map-help > summary::after {
    content: "+";
    margin-left: auto;
  }
  .map-help[open] > summary::after {
    content: "−";
  }
  .help-content {
    padding: 0.1rem 0.65rem 0.65rem;
    font-size: 0.875rem;
    line-height: 1.5;
  }
  .help-content p {
    margin: 0.5rem 0;
  }
  .sign-descriptions {
    margin: 0.5rem 0;
  }
  .sign-descriptions dt {
    font-weight: 700;
    margin-top: 0.6rem;
  }
  .sign-descriptions dd {
    margin: 0.15rem 0 0.5rem;
  }
  .sign-note {
    font-size: 0.8rem;
  }
  :is(a, summary, button):focus-visible {
    outline: 3px solid var(--accent, currentColor);
    outline-offset: -3px;
  }
  @container maptopbar (min-width: 0px) {
    .site-menu-panel {
      width: min(21rem, 100cqw);
    }
  }
</style>
