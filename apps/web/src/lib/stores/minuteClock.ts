import { readable } from "svelte/store";

// Shared wall clock for labels that change with time (e.g. "Vorbei").
// Ticks on each full minute while at least one subscriber exists.
export const minuteClock = readable(new Date(), (set) => {
  let timer: ReturnType<typeof setTimeout>;
  const schedule = () => {
    const now = Date.now();
    timer = setTimeout(
      () => {
        set(new Date());
        schedule();
      },
      60_000 - (now % 60_000),
    );
  };
  set(new Date());
  schedule();
  return () => clearTimeout(timer);
});
