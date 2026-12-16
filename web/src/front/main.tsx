import React, { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import { Activity, Cable, FlaskConical, GitBranch, History, ListChecks, Network, PenLine, Search, Settings, Users } from "lucide-react";
import { Button } from "./components/ui/button";
import { AccountMenu, AuthGate } from "./features/auth";
import { PlanView } from "./features/plan";
import { ProceduresView } from "./features/procedures";
import { ProjectCreate, ProjectDeleteStatus, ProjectNavigation, useProjectCatalog } from "./features/projects";
import { IntegrationTokens } from "./features/projects/tokens";
import { ProjectMembers } from "./features/projects/members";
import { ResearchersView } from "./features/researchers";
import { RouterView } from "./features/router";
import { RunsView } from "./features/runs";
import { SettingsView } from "./features/settings";
import { legacySettingsHash } from "./features/settings/route";
import { TryView } from "./features/try";
import { WritersView } from "./features/writers";
import { direction, resolveLanguage, texts } from "./i18n";
import { api } from "./lib/api";
import { activeProject, projectPath } from "./lib/project-path";
import { RSC } from "./resource";
import "./styles.css";

const language = resolveLanguage();
const t = texts(language);

const oldHash = window.location.pathname === "/" ? window.location.hash : "";
const compactRoute = /^#(?:datasets|runs\/[0-9a-f-]{36})$/.test(oldHash);
if (compactRoute) window.location.replace(`/compact${oldHash}`);

document.documentElement.lang = language;
document.documentElement.dir = direction(language);

type Page = "researchers" | "procedures" | "router" | "plan" | "writers" | "settings" | "try" | "runs" | "mcp" | "members";
type DatabaseStatus = { koreanConfig: boolean; koreanSample: string | null };

const pages: { id: Page; label: string; icon: typeof Search }[] = [
  { id: "researchers", label: t[RSC.APP_NAV_RESEARCHERS_BUTTON], icon: Search },
  { id: "procedures", label: t[RSC.APP_NAV_PROCEDURES_BUTTON], icon: ListChecks },
  { id: "router", label: t[RSC.APP_NAV_ROUTER_BUTTON], icon: GitBranch },
  { id: "plan", label: t[RSC.APP_NAV_PLAN_BUTTON], icon: Network },
  { id: "writers", label: t[RSC.APP_NAV_WRITERS_BUTTON], icon: PenLine },
  { id: "settings", label: t[RSC.APP_NAV_SETTINGS_BUTTON], icon: Settings },
  { id: "members", label: t["app.members.title"], icon: Users },
  { id: "try", label: t[RSC.APP_NAV_TRY_BUTTON], icon: FlaskConical },
  { id: "runs", label: t[RSC.APP_NAV_RUNS_BUTTON], icon: History },
  { id: "mcp", label: language === "ko" ? "MCP 연결" : "MCP connection", icon: Cable },
];

// `#runs/227` 처럼 화면 안의 하위 경로가 붙은 해시도 첫 마디로 화면을 정한다(하위 경로는 그 화면이 해석한다).
// 옛 주소(`#aiserver`)는 기록을 남기지 않고 새 주소로 바꾼 뒤 읽는다.
const fromHash = (): Page => {
  const moved = legacySettingsHash(window.location.hash);
  if (moved) window.history.replaceState(null, "", moved);
  return pages.find((entry) => entry.id === window.location.hash.slice(1).split("/")[0])?.id ?? "researchers";
};

function RuntimeStatus({ project }: { project: string | null }) {
  const [status, setStatus] = useState<DatabaseStatus | "error" | null>(null);
  useEffect(() => {
    if (!project) return;
    let active = true;
    void api<DatabaseStatus>("/status").then((result) => { if (active) setStatus(result); })
      .catch(() => { if (active) setStatus("error"); });
    return () => { active = false; };
  }, [project]);
  return (
    <div className="mt-auto grid gap-2 px-1">
      <p role="status" data-testid="service-state" className="text-xs leading-5 text-muted">
        {status === "error" || (status && !status.koreanConfig)
          ? t[RSC.APP_RUNTIME_ERROR_ALERT]
          : status
            ? `${t[RSC.APP_RUNTIME_READY_STATUS]} ${status.koreanSample ?? ""}`
            : ""}
      </p>
      <Button asChild variant="outline" size="sm">
        <a href={project ? `${projectPath(project)}/health` : "/health"}>
          <Activity aria-hidden="true" className="h-4 w-4" />
          {t[RSC.APP_SHELL_HEALTH_BUTTON]}
        </a>
      </Button>
    </div>
  );
}

function App({ email }: { email: string }) {
  const project = activeProject();
  const [page, setPage] = useState<Page>(fromHash);
  const catalog = useProjectCatalog();
  const entry = catalog.projects?.find((item) => item.id === project);
  const requesting = project !== null && catalog.requesting.has(project);
  const blocked = entry && (requesting || entry.state === "deleting" || entry.state === "delete-failed");
  const missing = Boolean(project && catalog.projects && !entry && !requesting);
  const showProject = Boolean(entry && !blocked);
  const manageMembers = entry?.isOwner && entry.state === "ready";

  useEffect(() => {
    const onHash = () => setPage(fromHash());
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);

  useEffect(() => {
    if (!compactRoute && /^#(?:researchers|procedures|routing|plan|writers|settings|try|runs|mcp)(?:\/.*)?$/.test(oldHash)) {
      void fetch("/api/projects").then((response) => response.ok ? response.json() as Promise<string[]> : [])
        .then(([project]) => {
          if (project) window.location.replace(`${projectPath(project)}${oldHash.replace(/^#routing/, "#router")}`);
        })
        .catch(() => undefined);
    }
  }, []);

  useEffect(() => {
    if (missing) window.location.replace("/");
    else if (entry && page === "members" && !manageMembers) window.location.replace("#researchers");
  }, [missing, entry, page, manageMembers]);

  return (
    <div className="workspace-shell flex min-h-screen bg-canvas text-fg">
      <aside className="workspace-sidebar sticky top-0 flex h-screen w-60 shrink-0 flex-col gap-4 overflow-y-auto border-e border-line bg-sidebar p-3">
        <a className="px-2 pt-1 text-base font-semibold" href="/">DualContext <span className="ms-1 text-xs font-normal text-muted">Rust</span></a>
        <ProjectNavigation active={project} t={t}>
          <nav aria-label={t[RSC.APP_SHELL_NAV_PRIMARY_LABEL]} className="grid gap-1">
            {pages.filter(({ id }) => id !== "members" || manageMembers).map(({ id, label, icon: Icon }) => (
              <Button key={id} asChild variant="ghost" size="sm" className="justify-start">
                <a href={`#${id}`} aria-current={page === id ? "page" : undefined}>
                  <Icon aria-hidden="true" className="h-4 w-4" />{label}
                </a>
              </Button>
            ))}
          </nav>
        </ProjectNavigation>
        {(!project || showProject) && <RuntimeStatus project={project} />}
        <AccountMenu email={email} ko={language === "ko"} />
      </aside>
      <main className="workspace-main min-w-0 flex-1 p-8">
        {!project && <ProjectCreate t={t} />}
        {entry && blocked && <section className="rounded-lg border border-line bg-card p-5">
          <h1 className="mb-2 text-xl font-semibold">{entry.name}</h1>
          <ProjectDeleteStatus project={entry} requesting={requesting} live={false} t={t} />
        </section>}
        {showProject && page === "researchers" && <ResearchersView t={t} />}
        {showProject && page === "procedures" && <ProceduresView t={t} />}
        {showProject && page === "router" && <RouterView t={t} />}
        {showProject && page === "plan" && <PlanView t={t} />}
        {showProject && page === "writers" && <WritersView t={t} />}
        {showProject && page === "settings" && <SettingsView t={t} />}
        {showProject && manageMembers && page === "members" &&
          <ProjectMembers project={entry} owner={email} t={t} />}
        {showProject && page === "try" && <TryView t={t} />}
        {showProject && page === "runs" && <RunsView t={t} />}
        {showProject && project && page === "mcp" && <McpConnection project={project} owner={!!manageMembers} dedicated={!!entry?.integrationOnly} />}
      </main>
    </div>
  );
}

function McpConnection({ project, owner, dedicated }: { project: string; owner: boolean; dedicated: boolean }) {
  const [status, setStatus] = useState("");
  const ko = language === "ko";
  const tools = [
    ["HTTP", `${location.origin}${projectPath(project)}/mcp`],
    ["stdio", `docker exec -i --user 65532:65532 dualcontextrust-app-1 dualcontextrust --stdio --project ${project}`],
  ];
  return (
    <section className="grid max-w-4xl gap-4">
      <h1 className="text-xl font-semibold">{ko ? "MCP 연결" : "MCP connection"}</h1>
      {owner && <IntegrationTokens key={project} project={project} dedicated={dedicated} t={t} />}
      {tools.filter(([name]) => !dedicated || name !== "HTTP").map(([name, value]) => <div key={name} className="grid gap-3 rounded-lg border border-line bg-card p-4">
        <h2 className="text-sm font-semibold">{name}</h2>
        <code className="text-sm break-all text-muted">{value}</code>
        {name === "HTTP" && <p className="text-sm text-muted">
          {ko ? "클라이언트의 Authorization 헤더에 Bearer 키(DC_HTTP_API_KEY)를 설정하세요."
            : "Set the client's Authorization header to Bearer followed by the DC_HTTP_API_KEY value."}
        </p>}
        <Button className="w-fit" variant="outline" size="sm" onClick={() => {
          void navigator.clipboard.writeText(value).then(
            () => setStatus(ko ? `${name} 연결을 복사했습니다.` : `Copied ${name} connection.`),
            () => setStatus(ko ? "복사하지 못했습니다." : "Could not copy the connection."),
          );
        }}>{ko ? `${name} 복사` : `Copy ${name}`}</Button>
      </div>)}
      <p role="status" className="text-sm text-muted">{status}</p>
    </section>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <AuthGate ko={language === "ko"}>{(email) => <App email={email} />}</AuthGate>
  </React.StrictMode>
);
