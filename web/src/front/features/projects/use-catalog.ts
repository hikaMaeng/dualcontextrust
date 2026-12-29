import { useSyncExternalStore } from "react";
import { catalog } from "./catalog";

export function useProjectCatalog() {
  useSyncExternalStore(catalog.subscribe, catalog.getVersion, catalog.getVersion);
  return catalog;
}

// The shell only needs this project's state and permission. Navigation observes the entire catalog.
export function useCurrentProject(id: string | null, showName: boolean) {
  const snapshot = () => {
    if (!id || catalog.projects === null) return "";
    const project = catalog.projects.find(item => item.id === id);
    if (!project) return "missing";
    const requesting = catalog.requesting.has(id);
    return JSON.stringify(project.state === "ready" && !requesting
      ? [project.state, project.isOwner, project.integrationOnly, showName && project.name]
      : [project, requesting]);
  };
  useSyncExternalStore(catalog.subscribe, snapshot, snapshot);
  const entry = catalog.projects?.find((item) => item.id === id);
  const requesting = id !== null && catalog.requesting.has(id);
  return { entry, requesting, missing: Boolean(id && catalog.projects && !entry && !requesting) };
}
