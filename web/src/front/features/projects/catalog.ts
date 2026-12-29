import { observe } from "../../lib/changes";
import { ProjectCatalog, type Project, type ProjectDeletionStage } from "dualcontext_domain/front";

export const catalog = new ProjectCatalog();

export async function projectCatalog(signal?: AbortSignal): Promise<Project[]> {
  const response = await fetch("/api/project-catalog", signal === undefined ? undefined : { signal });
  if (!response.ok) throw new Error("project-list-failed");
  return response.json() as Promise<Project[]>;
}

export async function provisionProject(id: string, name: string, integrationOnly: boolean, template?: string, file?: File) {
  const previous = catalog.projects?.find(entry => entry.id === id);
  const data = { id, name, integrationOnly, template };
  const response = file && template
    ? await fetch("/api/project-catalog/import?" + new URLSearchParams({ id, name, integrationOnly: String(integrationOnly), template }),
        { method: "POST", headers: { "content-type": "application/zip" }, body: file })
    : await fetch("/api/project-catalog", {
        method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(data)
      });
  if (!response.ok) throw new Error(response.status === 409 ? "exists" : response.status === 400 ? "invalid" : "failed");
  if (template) { void refreshCatalog(); return; }
  await new Promise<void>((resolve, reject) => {
    const finish = (ok: boolean) => {
      window.clearTimeout(timeout);
      unsubscribe();
      if (ok) resolve();
      else reject(new Error("failed"));
    };
    const check = () => {
      const project = catalog.projects?.find((entry) => entry.id === id);
      if (project === previous && project?.state === "failed") return;
      if (project?.state === "ready" || project?.state === "failed") finish(project.state === "ready");
    };
    const timeout = window.setTimeout(() => finish(false), 300_000);
    const unsubscribe = catalog.subscribe(check);
    void refreshCatalog();
    check();
  });
}

export async function requestProjectDeletion(id: string) {
  if (!catalog.beginDelete(id)) return;
  let result: ProjectDeletionStage | "missing" | null = null;
  try {
    const response = await fetch(`/api/project-catalog/${encodeURIComponent(id)}`, { method: "DELETE", signal: AbortSignal.timeout(10_000) });
    if (response.status === 404) result = "missing";
    else if (response.ok) result = (await response.json() as { stage: ProjectDeletionStage }).stage;
  } catch {
    // A later catalog refresh also handles a lost response to an accepted request.
  }
  catalog.finishDelete(id, result);
  void refreshCatalog();
}

let watcher: ReturnType<typeof observe> | undefined;

export function watchCatalog(onInitial: () => void) {
  let initial = true;
  const ready = () => {
    if (!initial) return;
    initial = false;
    onInitial();
  };
  watcher = observe("catalog", async (signal) => {
    const revision = catalog.revision;
    const projects = await projectCatalog(signal);
    signal.throwIfAborted();
    catalog.receive(projects, revision);
    ready();
  }, {
    onError: () => {
      catalog.receive(null, catalog.revision);
      ready();
    },
    fallbackMs: 3000,
    fallback: () => catalog.requesting.size > 0 || Boolean(catalog.projects?.some(p =>
      p.state === "starting" || p.state === "deleting" ||
      ["queued", "collecting", "indexing"].includes(p.refreshStage ?? ""))),
  });
  return () => {
    watcher?.stop();
    watcher = undefined;
    catalog.reset();
  };
}

export function refreshCatalog() {
  return watcher?.request();
}
