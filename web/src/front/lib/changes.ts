import { adminPath } from "./project-path.ts";

// Keep references to unchanged JSON subtrees, including memoized component inputs.
export function share<T>(previous: T, next: T): T {
  if (Object.is(previous, next)) return previous;
  if (!previous || !next || typeof previous !== "object" || typeof next !== "object" ||
      Array.isArray(previous) !== Array.isArray(next)) return next;
  const keys = Object.keys(next) as (keyof T)[];
  let equal = keys.length === Object.keys(previous).length;
  // next is a freshly decoded, unshared response.
  for (const key of keys) {
    if (!Object.hasOwn(previous, key)) { equal = false; continue; }
    const child = share(previous[key], next[key]);
    if (child !== previous[key]) equal = false;
    next[key] = child;
  }
  return equal ? previous : next;
}

type Listener = { key: string; request: () => void; connection: (connected: boolean) => void };

// Share the project stream across visible consumers. The catalog uses the control database.
class Channel {
  private listeners = new Set<Listener>();
  private source: EventSource | null = null;
  private connected: boolean | undefined;
  private opening?: number;

  private readonly url: () => string;

  constructor(url: () => string) { this.url = url; }

  subscribe(listener: Listener) {
    this.listeners.add(listener);
    if (this.listeners.size === 1) {
      document.addEventListener("visibilitychange", this.visibility);
      this.visibility();
    } else if (this.connected !== undefined) listener.connection(this.connected);
    return () => {
      this.listeners.delete(listener);
      if (!this.listeners.size) {
        document.removeEventListener("visibilitychange", this.visibility);
        this.close();
      }
    };
  }

  private close() {
    window.clearTimeout(this.opening);
    this.source?.close();
    this.source = null;
    this.connected = undefined;
  }

  private status(value: boolean) {
    window.clearTimeout(this.opening);
    if (value === this.connected) return;
    this.connected = value;
    this.listeners.forEach((listener) => listener.connection(value));
  }

  private visibility = () => {
    if (document.hidden) {
      this.close();
      return;
    }
    if (this.source) return;
    if (typeof EventSource === "undefined") return this.status(false);
    const source = this.source = new EventSource(this.url());
    this.opening = window.setTimeout(() => this.status(false), 4000);
    source.onmessage = ({ data }) => {
      if (this.source !== source) return;
      if (data === "offline") return this.status(false);
      const wasReady = this.connected;
      this.status(true);
      if (wasReady && data !== "ready") {
        this.listeners.forEach((listener) => {
          if (data === "sync" || data === listener.key) listener.request();
        });
      }
    };
    source.onerror = () => {
      if (source !== this.source) return;
      this.status(false);
      if (source.readyState === EventSource.CLOSED) {
        this.source = null;
        this.opening = window.setTimeout(this.visibility, 15000);
      }
    };
  };
}

const catalog = new Channel(() => "/api/catalog-events");
const project = new Channel(() => adminPath("/changes"));

type Options = {
  fallbackMs?: number;
  fallback?: () => boolean;
  onError: (error: unknown) => void;
  // A successful request may end observation for a terminal job.
  complete?: () => boolean;
};

// At most one read per subscriber. A burst during a read requires only one follow-up.
export function observe(key: string, read: (signal: AbortSignal) => Promise<void>, options: Options) {
  let active = true, connected = false, pending = false, failures = 0;
  let current: AbortController | undefined;
  let timer: number | undefined;
  const request = async () => {
    if (!active || document.hidden) return;
    if (current) { pending = true; return; }
    window.clearTimeout(timer);
    const controller = current = new AbortController();
    try {
      await read(AbortSignal.any([controller.signal, AbortSignal.timeout(30000)]));
      failures = 0;
    } catch (error) {
      if (!controller.signal.aborted) {
        failures++;
        options.onError(error);
      }
    } finally {
      current = undefined;
      if (active && !document.hidden) {
        if (options.complete?.()) stop();
        else if (pending) { pending = false; void request(); }
        else if (failures || (!connected && (options.fallback?.() ?? true))) {
          const delay = failures ? Math.min(30000, 1000 * 2 ** failures) : options.fallbackMs ?? 5000;
          timer = window.setTimeout(request, delay);
        }
      }
    }
  };
  const pause = () => {
    if (!document.hidden) return;
    window.clearTimeout(timer);
    pending = false;
  };
  document.addEventListener("visibilitychange", pause);
  const unsubscribe = (key === "catalog" ? catalog : project).subscribe({
    key, request, connection(online) { connected = online; void request(); },
  });
  function stop() {
    active = false;
    current?.abort();
    window.clearTimeout(timer);
    document.removeEventListener("visibilitychange", pause);
    unsubscribe();
  }
  return { stop, request };
}
