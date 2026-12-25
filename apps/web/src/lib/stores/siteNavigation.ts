import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { browser } from "$app/environment";
import { get } from "svelte/store";
import { page } from "$app/stores";

// Only a native history entry created by our own in-app menu may be used for
// Back. Direct links and reloads get a safe, explicit map destination.
const token = browser ? crypto.randomUUID() : "";

// Static destinations only: unlike dynamic API routes, these require no params.
const sitePaths = [
  "/map",
  "/commons",
  "/antraege",
  "/gespraeche",
  "/nachrichten",
  "/settings",
  "/impressum",
  "/datenschutz",
  "/build",
  "/archive",
  "/federation",
] as const;
type SitePath = (typeof sitePaths)[number];
type SiteHref = SitePath | `${SitePath}#${string}` | `${SitePath}?${string}`;

export async function navigateSiteLink(event: MouseEvent, href: string) {
  if (
    !browser ||
    event.button !== 0 ||
    event.ctrlKey ||
    event.metaKey ||
    event.shiftKey ||
    event.altKey ||
    event.defaultPrevented
  )
    return;
  const current = get(page).url;
  const target = new URL(href, current);
  if (
    !href.startsWith("/") ||
    href.startsWith("//") ||
    target.origin !== current.origin
  )
    return;
  if (!sitePaths.some((path) => path === target.pathname)) return;
  event.preventDefault();
  if (target.href === current.href) return;
  if (target.pathname === "/map" && !target.search) {
    const { stageMapReturn } = await import("./searchStore");
    stageMapReturn();
  }
  // Every admitted route has exactly one argument, with no dynamic params.
  const args = [href] as Parameters<typeof resolve<SiteHref>>;
  void goto(resolve<SiteHref>(...args), {
    state: { siteBackToken: token, siteBackFrom: current.pathname },
  });
}

/** True when Back leads to another page than the map link beside it. */
export function hasOwnBackTarget(state: App.PageState): boolean {
  return state.siteBackToken === token && state.siteBackFrom !== "/map";
}

export async function backToPrevious(fallback: SitePath = "/map") {
  if (get(page).state.siteBackToken === token) {
    history.back();
  } else if (fallback !== "/map") {
    void goto(resolve(fallback));
  } else {
    const { stageMapReturn } = await import("./searchStore");
    stageMapReturn();
    void goto(resolve("/map"));
  }
}
