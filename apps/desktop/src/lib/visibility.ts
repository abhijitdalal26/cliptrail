/** Native startup state is asynchronous. An explicit show or hide always
 * takes precedence over a read that was already in flight. */
export function createVisibility(initial: boolean) {
  let visible = initial;
  let generation = 0;
  const listeners = new Set<() => void>();
  const set = (next: boolean) => {
    generation++;
    if (visible === next) return;
    visible = next;
    listeners.forEach((fn) => fn());
  };
  return {
    snapshot: () => visible,
    set,
    initialize: async (read: Promise<boolean>) => {
      const request = generation;
      const value = await read;
      if (request === generation) set(value);
    },
    subscribe: (fn: () => void) => {
      listeners.add(fn);
      return () => { listeners.delete(fn); };
    },
  };
}

/** WebView2 can animate a hidden native window before its first show. */
export function bindTrayVisibility(visibility: ReturnType<typeof createVisibility>, root: Pick<Element, "toggleAttribute">) {
  const update = () => root.toggleAttribute("data-in-tray", !visibility.snapshot());
  update();
  return visibility.subscribe(update);
}
