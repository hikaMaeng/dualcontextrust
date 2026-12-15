import { request } from "../../../lib/api";
import { activeProject } from "../../../lib/project-path";
import type { Definition, Pointer, Publication, Revision } from "./model";

const projectRoot = () => {
  const project = activeProject();
  if (!project) throw new Error("Missing project");
  return "/api/projects/" + encodeURIComponent(project);
};
const root = () => projectRoot() + "/graph";
export const settings = () => request<{ config: Record<string, unknown> }>(projectRoot() + "/settings");

export const PAGE = 20;
export const prompts = () => request<Record<string, string>>(root() + "/prompts");
export const pointer = () => request<Pointer>(root());
export const history = (offset: number) => request<Revision[]>(root() + "/revisions?limit=" + PAGE + "&offset=" + offset);
export const loadRevision = (revision: string) => request<Publication>(root() + "/revisions/" + encodeURIComponent(revision));
export const publish = (expectedGeneration: number, definition: Definition) =>
  request<{ pointer: Pointer; graph: Publication }>(root() + "/revisions", {
    method: "POST",
    body: { expectedGeneration, definition },
  });
export const activate = (expectedGeneration: number, revision: string | null) =>
  request<Pointer>(root() + "/active", {
    method: "PUT",
    body: { expectedGeneration, target: revision ? { kind: "revision", revision } : { kind: "default" } },
  });
