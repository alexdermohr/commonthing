/**
 * Keys for writes that may be repeated. The same request keeps its key, so a
 * retry after a lost answer never creates a second entry.
 */
export function repeatableKeys(): (request: unknown) => string {
  let last = { key: "", request: "" };
  return (request) => {
    const text = JSON.stringify(request);
    if (last.request !== text)
      last = { key: crypto.randomUUID(), request: text };
    return last.key;
  };
}
