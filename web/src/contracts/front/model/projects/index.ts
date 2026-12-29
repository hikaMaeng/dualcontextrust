import { Emitter } from "../Emitter.js";

export type ProjectDeletionStage = "queued" | "engine" | "database" | "storage" | "registry";
export type Project = { id: string; name: string; isOwner: boolean; integrationOnly?: boolean; creating?: boolean;
  template?: string; templateStage?: string; collected?: string; refreshStage?: string; refreshedAt?: string } & (
  { state: "inactive" | "starting" | "ready" | "failed" } |
  { state: "deleting" | "delete-failed"; deleteStage: ProjectDeletionStage }
);

// See packages/dualcontext_domain/docs/constraints.md#소비자--불변식.
export class ProjectCatalog extends Emitter {
  projects: readonly Project[] | null = null;
  loadFailed = false;
  revision = 0;
  readonly requesting = new Set<string>();
  readonly requestFailed = new Set<string>();

  reset() {
    this.projects = null;
    this.revision++;
    this.loadFailed = false;
    this.requesting.clear();
    this.requestFailed.clear();
    this.emit();
  }

  receive(projects: Project[] | null, revision: number) {
    if (revision !== this.revision) return;
    const failed = projects === null;
    const changed = projects !== null && JSON.stringify(projects) !== JSON.stringify(this.projects);
    if (!changed && failed === this.loadFailed) return;
    if (changed) {
      this.projects = projects;
      for (const project of projects) {
        if (project.state === "deleting" || project.state === "delete-failed") this.requestFailed.delete(project.id);
      }
    }
    this.loadFailed = failed;
    this.emit();
  }

  beginDelete(id: string) {
    if (this.requesting.has(id) || this.projects?.find((item) => item.id === id)?.state === "deleting") return false;
    this.revision++;
    this.requestFailed.delete(id);
    this.requesting.add(id);
    this.emit();
    return true;
  }

  finishDelete(id: string, result: ProjectDeletionStage | "missing" | null) {
    this.revision++;
    this.requesting.delete(id);
    if (result === "missing") this.projects = this.projects?.filter((project) => project.id !== id) ?? null;
    else if (result === null) this.requestFailed.add(id);
    else if (this.projects) {
      this.projects = this.projects.map((project) => project.id === id
        ? { ...project, state: "deleting", deleteStage: result }
        : project);
    }
    this.emit();
  }
}
