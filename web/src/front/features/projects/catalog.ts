import { ProjectCatalog, type Project, type ProjectDeletionStage } from "dualcontext_domain/front";

export const catalog = new ProjectCatalog();

export async function projectCatalog(signal?: AbortSignal): Promise<Project[]> {
  const response = await fetch("/api/project-catalog", signal === undefined ? undefined : { signal });
  if (!response.ok) throw new Error("project-list-failed");
  return response.json() as Promise<Project[]>;
}

export async function provisionProject(id: string, name: string, integrationOnly: boolean, template?: string, file?: File) {
  const data = { id, name, integrationOnly, template };
  const response = file && template
    ? await fetch("/api/project-catalog/import?" + new URLSearchParams({ id, name, integrationOnly: String(integrationOnly), template }),
        { method: "POST", headers: { "content-type": "application/zip" }, body: file })
    : await fetch("/api/project-catalog", {
        method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(data)
      });
  if (!response.ok) throw new Error(response.status === 409 ? "exists" : response.status === 400 ? "invalid" : "failed");
  if (template) return;
  const limit = Date.now() + 5 * 60 * 1000;
  while (Date.now() < limit) {
    const project = (await projectCatalog()).find((entry) => entry.id === id);
    if (project?.state === "ready") return;
    if (project?.state === "failed") break;
    await new Promise((resolve) => window.setTimeout(resolve, 1000));
  }
  throw new Error("failed");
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
}

async function refreshCatalog() {
  const revision = catalog.revision;
  const projects = await projectCatalog(AbortSignal.timeout(5_000)).catch(() => null);
  catalog.receive(projects, revision);
  const deleting = catalog.requesting.size > 0 || catalog.projects?.some((project) => project.state === "deleting");
  window.setTimeout(() => void refreshCatalog(), deleting ? 1_000 : 3_000);
}

void refreshCatalog();
