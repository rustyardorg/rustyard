// Registry data, fetched from the static files on rustyard.store and kept in
// module memory. Each file is revalidated with If-None-Match at most every
// REFRESH_MS. When a fetch fails, the last good copy stays in use.

import type { AppRecord, IncumbentRecord, Index, List } from "./types.ts";

export const REFRESH_MS = 10 * 60 * 1000;
/** After a failed fetch, wait this long before trying again. */
const RETRY_MS = 60 * 1000;

export class DataUnavailable extends Error {}

interface Entry<T> {
  value?: T;
  etag?: string;
  checkedAt: number;
  pending?: Promise<void>;
}

/** One JSON file at a URL, cached with its ETag. */
class Resource<T> {
  private entry: Entry<T> = { checkedAt: 0 };
  private readonly url: string;
  private readonly parse: (body: unknown) => T;

  constructor(url: string, parse: (body: unknown) => T) {
    this.url = url;
    this.parse = parse;
  }

  /**
   * The current value. Waits for the first fetch; afterwards a stale value is
   * returned at once and refreshed in the background through `waitUntil`.
   * `undefined` when the file does not exist (404) and never did.
   */
  async get(waitUntil?: (p: Promise<unknown>) => void): Promise<T | undefined> {
    const e = this.entry;
    const now = Date.now();
    const due = now - e.checkedAt >= (e.value === undefined && e.checkedAt > 0 ? RETRY_MS : REFRESH_MS);
    if (due && !e.pending) {
      e.pending = this.refresh().finally(() => {
        e.pending = undefined;
      });
    }
    if (e.pending) {
      // Let the fetch finish even if this request ends first.
      waitUntil?.(e.pending);
      if (e.value === undefined) await e.pending;
    }
    return e.value;
  }

  private async refresh(): Promise<void> {
    const e = this.entry;
    try {
      const headers: Record<string, string> = { accept: "application/json" };
      if (e.etag && e.value !== undefined) headers["if-none-match"] = e.etag;
      const res = await fetch(this.url, { headers });
      if (res.status === 304 && e.value !== undefined) {
        e.checkedAt = Date.now();
        return;
      }
      if (res.status === 404) {
        await res.body?.cancel();
        e.value = undefined;
        e.etag = undefined;
        e.checkedAt = Date.now();
        return;
      }
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const value = this.parse(await res.json());
      e.value = value;
      e.etag = res.headers.get("etag") ?? undefined;
      e.checkedAt = Date.now();
    } catch (err) {
      // Keep the last good copy. Log the file, never a caller's query.
      console.error(`registry data: fetching ${this.url} failed: ${err instanceof Error ? err.message : err}`);
      // Try again after RETRY_MS (see `get`).
      e.checkedAt = e.value === undefined ? Date.now() : Date.now() - REFRESH_MS + RETRY_MS;
    }
  }
}

function parseIndex(body: unknown): Index {
  const index = body as Index;
  if (index?.schema !== 1 || !Array.isArray(index.apps)) {
    throw new Error("unsupported registry index");
  }
  return index;
}

function parseList<T>(body: unknown): List<T> {
  const list = body as List<T>;
  if (list?.schema !== 1 || !Array.isArray(list.items)) throw new Error("unsupported list");
  return list;
}

export interface Snapshot {
  index: Index;
  apps: List<AppRecord>;
  /** Records from apps.json by id. */
  records: Map<string, AppRecord>;
  incumbents: List<IncumbentRecord>;
}

/** Everything one base URL serves. */
export class Registry {
  private readonly index: Resource<Index>;
  private readonly apps: Resource<{ list: List<AppRecord>; byId: Map<string, AppRecord> }>;
  private readonly incumbents: Resource<List<IncumbentRecord>>;
  private readonly details = new Map<string, Resource<Record<string, unknown>>>();

  private readonly base: string;

  constructor(base: string) {
    this.base = base;
    this.index = new Resource(`${base}/index.json`, parseIndex);
    this.apps = new Resource(`${base}/apps.json`, (b) => {
      const list = parseList<AppRecord>(b);
      return { list, byId: new Map(list.items.map((a) => [a.id, a])) };
    });
    this.incumbents = new Resource(`${base}/incumbents.json`, (b) => parseList<IncumbentRecord>(b));
  }

  async snapshot(waitUntil?: (p: Promise<unknown>) => void): Promise<Snapshot> {
    const [index, apps, incumbents] = await Promise.all([
      this.index.get(waitUntil),
      this.apps.get(waitUntil),
      this.incumbents.get(waitUntil),
    ]);
    if (!index || !apps || !incumbents) throw new DataUnavailable("registry data is not available right now");
    return { index, apps: apps.list, records: apps.byId, incumbents };
  }

  /** `apps/<id>.json`, for an id known to be in the registry. */
  async detail(id: string, waitUntil?: (p: Promise<unknown>) => void): Promise<Record<string, unknown> | undefined> {
    let r = this.details.get(id);
    if (!r) {
      r = new Resource(`${this.base}/apps/${encodeURIComponent(id)}.json`, (b) => b as Record<string, unknown>);
      this.details.set(id, r);
    }
    return r.get(waitUntil);
  }
}

const registries = new Map<string, Registry>();

export function registry(base: string): Registry {
  const key = base.replace(/\/+$/, "");
  let r = registries.get(key);
  if (!r) {
    r = new Registry(key);
    registries.set(key, r);
  }
  return r;
}
