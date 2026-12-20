// The only transferable intent is a prompt, never a URL, a draft or an account.
// Expire it on the next visit to the map, including a cancelled login.
const key = "commonthing.offer-node-on-return.v1";

export function rememberNodeOffer(event?: MouseEvent) {
  if (
    event &&
    (event.defaultPrevented ||
      event.button !== 0 ||
      event.metaKey ||
      event.ctrlKey ||
      event.shiftKey ||
      event.altKey)
  )
    return;
  try {
    sessionStorage.setItem(key, String(Date.now()));
  } catch {
    // The standard contribution action is always available without storage.
  }
}

export function hasNodeOffer(): boolean {
  try {
    const value = sessionStorage.getItem(key);

    const age = Date.now() - Number(value);
    return value !== null && age >= 0 && age < 15 * 60 * 1000;
  } catch {
    return false;
  }
}

export function takeNodeOffer(): boolean {
  const valid = hasNodeOffer();
  try {
    sessionStorage.removeItem(key);
  } catch {
    return false;
  }
  return valid;
}
