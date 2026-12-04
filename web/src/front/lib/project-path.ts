const pattern = /^\/projects\/([a-z0-9](?:[a-z0-9_-]{0,30}[a-z0-9])?)\/?$/;

export function activeProject() {
  return typeof window === "undefined" ? null : pattern.exec(window.location.pathname)?.[1] ?? null;
}

export const projectPath = (id: string) => `/projects/${encodeURIComponent(id)}`;

export function adminPath(path: string) {
  const project = activeProject();
  return `${project ? projectPath(project) : ""}/api/admin${path}`;
}
