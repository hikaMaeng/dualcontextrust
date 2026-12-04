import { useSyncExternalStore } from "react";
import { catalog } from "./catalog";

export function useProjectCatalog() {
  useSyncExternalStore(catalog.subscribe, catalog.getVersion, catalog.getVersion);
  return catalog;
}
