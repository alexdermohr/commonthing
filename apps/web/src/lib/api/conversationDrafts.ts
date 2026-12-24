import { sensitiveSession } from "$lib/auth/sensitiveSession";

const PREFIX = "weltgewebe:conversation-drafts:";
const MAX_DRAFTS = 20;

type Drafts = Record<string, unknown>;

function readAll(accountId: string): Drafts {
  try {
    const stored: unknown = JSON.parse(
      sensitiveSession.read(accountId, PREFIX + accountId) ?? "{}",
    );
    return stored && typeof stored === "object" && !Array.isArray(stored)
      ? (stored as Drafts)
      : {};
  } catch {
    return {};
  }
}

/** Unsent text of this tab; signing out or another account erases it. */
export function readDraft<T>(accountId: string, slot: string): T | null {
  return (readAll(accountId)[slot] as T | undefined) ?? null;
}

/** Keeps the newest drafts only; `null` forgets this one. */
export function keepDraft(
  accountId: string,
  slot: string,
  draft: object | null,
): void {
  const { [slot]: previous, ...others } = readAll(accountId);
  if (!draft && previous === undefined) return;
  const entries = Object.entries(others);
  if (draft) entries.push([slot, draft]);
  const key = PREFIX + accountId;
  if (!entries.length) sensitiveSession.remove(accountId, key);
  else
    sensitiveSession.write(
      accountId,
      key,
      JSON.stringify(Object.fromEntries(entries.slice(-MAX_DRAFTS))),
    );
}

/** Drops what was sent, but never text that replaced it in the meantime. */
export function forgetDraft(
  accountId: string,
  slot: string,
  sent: object,
): void {
  const stored = readDraft<object>(accountId, slot);
  if (JSON.stringify(stored) === JSON.stringify(sent))
    keepDraft(accountId, slot, null);
}
