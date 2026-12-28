import { get, writable } from "svelte/store";
import { browser } from "$app/environment";
import type { NavigationType } from "@sveltejs/kit";
import { mapContentFilters } from "./filterStore";
import type { MapContentFilters } from "$lib/map/contentFilters";
import type { MapEntityViewModel } from "$lib/map/types";
import { authStore } from "$lib/auth/store";

export const isSearchOpen = writable<boolean>(false);
export const searchQuery = writable<string>("");

// Explicit cross-view handoff and bounded per-entry history, in memory only.
// History state may carry an opaque ID, never a query or owner-only results.
type DiscoveryView = "commons" | "map";
let discoveryTransfer: [DiscoveryView, string, MapContentFilters?] | undefined;
export type MapReturnContext = {
  camera: {
    center: [number, number];
    zoom: number;
    bearing: number;
    pitch: number;
  };
  filters: MapContentFilters;
  filterOpen: boolean;
  selection: Pick<MapEntityViewModel, "type" | "id"> | null;
};
let lastMapHistoryId: string | undefined;
let mapReturnTransfer: DiscoveryEntry | undefined;

export function stageMapReturn() {
  discoveryTransfer = undefined;
  mapReturnTransfer = lastMapHistoryId
    ? discoveryHistory.get(lastMapHistoryId)
    : undefined;
}

export function stageDiscoverySearch(
  event: Pick<
    MouseEvent,
    | "button"
    | "altKey"
    | "ctrlKey"
    | "metaKey"
    | "shiftKey"
    | "defaultPrevented"
  >,
  target: DiscoveryView,
  query: string,
  filters?: MapContentFilters,
) {
  // Native new-tab/window and cancelled activations must not alter this tab.
  if (
    event.defaultPrevented ||
    event.button ||
    event.altKey ||
    event.ctrlKey ||
    event.metaKey ||
    event.shiftKey
  )
    return;

  mapReturnTransfer = undefined;
  // Filter actions replace their sets, so the snapshot stays with this entry.
  discoveryTransfer = [
    target,
    query.trim(),
    target === "commons" ? get(mapContentFilters) : filters,
  ];
}

export function takeDiscoverySearch(target: DiscoveryView): string | null {
  if (discoveryTransfer?.[0] !== target) return null;
  const query = discoveryTransfer[1];
  discoveryTransfer = undefined;
  return query || null;
}

const MAX_DISCOVERY_HISTORY = 64;
type DiscoveryEntry = {
  view: DiscoveryView;
  filters?: MapContentFilters;
  query: string | null;
  returnNode?: string;
  mapContext?: MapReturnContext;
};
const discoveryHistory = new Map<string, DiscoveryEntry>();
let historyAccount: string | null | undefined;
const accountChangeListeners = new Set<() => void>();

// Only mounted discovery views subscribe. Do not notify on initial binding or
// non-authoritative auth checks.
export function onDiscoveryAccountChange(listener: () => void) {
  accountChangeListeners.add(listener);
  return () => {
    accountChangeListeners.delete(listener);
  };
}

// Do not resurrect a prior account's searches, even after switching back.
// A first authoritative observation binds the newly loaded runtime.
export function bindDiscoveryHistoryAccount(account: string | null) {
  const changed = historyAccount !== undefined && historyAccount !== account;
  historyAccount = account;
  if (changed) {
    discoveryHistory.clear();
    mapReturnTransfer = undefined;
    lastMapHistoryId = undefined;
    discoveryTransfer = undefined;
    searchQuery.set("");
    for (const listener of accountChangeListeners) listener();
  }
}
if (browser) {
  authStore.subscribe((status) => {
    if (status.state === "authenticated" && status.account_id)
      bindDiscoveryHistoryAccount(status.account_id);
    else if (status.state === "unauthenticated")
      bindDiscoveryHistoryAccount(null);
  });
}

export function enterDiscoveryHistory(
  view: DiscoveryView,
  historyId: string | undefined,
  navigationType: NavigationType,
): {
  id: string;
  filters?: MapContentFilters;
  query: string | null;
  returnNode?: string;
  mapContext?: MapReturnContext;
} {
  const remembered =
    navigationType === "popstate" && historyId
      ? discoveryHistory.get(historyId)
      : undefined;
  const stagedFilters = discoveryTransfer?.[2];
  const transfer = takeDiscoverySearch(view);
  const mapTransfer =
    view === "map" &&
    navigationType !== "enter" &&
    navigationType !== "popstate"
      ? mapReturnTransfer
      : undefined;
  mapReturnTransfer = undefined;
  // A pending handoff never survives an unrelated or history navigation.
  discoveryTransfer = undefined;
  if (historyId && remembered?.view === view) {
    return {
      id: historyId,
      query: remembered.query,
      ...(remembered.filters ? { filters: remembered.filters } : {}),
      ...(remembered.mapContext ? { mapContext: remembered.mapContext } : {}),
      ...(remembered.returnNode ? { returnNode: remembered.returnNode } : {}),
    };
  }
  const query =
    navigationType === "popstate" || navigationType === "enter"
      ? null
      : mapTransfer
        ? mapTransfer.query
        : transfer;
  const id = crypto.randomUUID();
  const filters = query && transfer && !mapTransfer ? stagedFilters : undefined;
  discoveryHistory.set(id, {
    view,
    query,
    filters,
    ...(mapTransfer?.mapContext ? { mapContext: mapTransfer.mapContext } : {}),
  });
  if (discoveryHistory.size > MAX_DISCOVERY_HISTORY) {
    const oldest = discoveryHistory.keys().next().value;
    if (oldest !== undefined) discoveryHistory.delete(oldest);
  }
  return { id, query, filters, mapContext: mapTransfer?.mapContext };
}

export function rememberDiscoveryHistory(
  id: string | undefined,
  view: DiscoveryView,
  query: string | null,
  returnNode?: string,
  mapContext?: MapReturnContext,
  filters?: MapContentFilters,
) {
  if (!id || discoveryHistory.get(id)?.view !== view) return;
  // Updating only existing entries prevents an old page from repopulating
  // history after an account change or eviction.
  if (view === "map" && mapContext) lastMapHistoryId = id;
  discoveryHistory.delete(id);
  discoveryHistory.set(id, {
    view,
    query,
    ...(view === "map" && mapContext ? { mapContext } : {}),
    ...(view === "commons" && query && filters ? { filters } : {}),
    ...(view === "commons" && returnNode ? { returnNode } : {}),
  });
}

export function toggleSearch() {
  isSearchOpen.update((v) => {
    if (v) {
      searchQuery.set("");
      return false;
    }
    return true;
  });
}

/**
 * Opens the search overlay unconditionally. Used by URL deep-link addressing,
 * which must never toggle (a toggle could close an already-open overlay).
 */
export function openSearch() {
  isSearchOpen.set(true);
}

export function closeSearch() {
  isSearchOpen.set(false);
  searchQuery.set("");
}
