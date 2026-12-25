// See https://kit.svelte.dev/docs/types
// for information about these interfaces
declare global {
  namespace App {
    interface PageState {
      // Opaque per-document key; discovery queries remain in memory.
      discoveryHistoryId?: string;
      siteBackToken?: string;
      // Where that entry was opened from, so Back never doubles the map link.
      siteBackFrom?: string;
    }
  }
}
export {};
