/**
 * Keys for writes that may be repeated. The same request keeps its key, so a
 * retry after a lost answer never creates a second entry. Once a write is
 * confirmed, `forget` makes the same text a new request again.
 */
export function repeatableKeys() {
  const none = { key: "", request: "" };
  let last = none;
  return {
    keyFor(request: unknown): string {
      const text = JSON.stringify(request);
      if (last.request !== text)
        last = { key: crypto.randomUUID(), request: text };
      return last.key;
    },
    forget() {
      last = none;
    },
  };
}
