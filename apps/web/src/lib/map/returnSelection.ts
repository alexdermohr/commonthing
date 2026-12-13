import { get } from "svelte/store";
import { enterFokus, kompositionDraft, selection } from "$lib/stores/uiView";
import { selectMapEntity } from "$lib/stores/mapView";
import type { MapReturnContext } from "$lib/stores/searchStore";
import type { MapEntityViewModel } from "./types";
import { fetchFocusedNode } from "./cursorPagination";

/** Only loaded when restoring an actual selection after a map return. */
export async function restoreMapReturnSelection(
  target: NonNullable<MapReturnContext["selection"]>,
  markers: () => MapEntityViewModel[],
  controller: AbortController,
  isCurrent: () => boolean,
): Promise<void> {
  const valid = () =>
    isCurrent() &&
    !controller.signal.aborted &&
    !get(selection) &&
    !get(kompositionDraft);
  if (!valid()) return;
  const selected = markers().find(
    (item) => item.id === target.id && item.type === target.type,
  );
  if (selected) {
    selectMapEntity(selected);
    return;
  }
  if (target.type !== "node") return;
  // Reuse the authorised lookup without flying the camera or adding a marker.
  const timeout = setTimeout(() => controller.abort(), 10_000);
  try {
    const node = await fetchFocusedNode(
      fetch,
      import.meta.env.PUBLIC_GEWEBE_API_BASE ?? "",
      target.id,
      controller.signal,
    );
    if (node && valid()) enterFokus({ type: "node", id: node.id, data: node });
  } finally {
    clearTimeout(timeout);
  }
}
