// Notify all route selectors within one browser event.
const listeners = new Set<() => void>();
const changed = () => listeners.forEach((listener) => listener());

export function subscribeHash(listener: () => void) {
  if (!listeners.size) window.addEventListener("hashchange", changed);
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (!listeners.size) window.removeEventListener("hashchange", changed);
  };
}
