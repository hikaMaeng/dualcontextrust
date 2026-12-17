import { ChevronDown, Folder, FolderOpen, Plus } from "lucide-react";
import type { FormEvent, ReactNode } from "react";
import { useState } from "react";
import { Button } from "../../components/ui/button";
import { Checkbox, Input } from "../../components/ui/input";
import type { Texts } from "../../i18n";
import { projectPath } from "../../lib/project-path";
import { provisionProject } from "./catalog";
import { ProjectDeleteButton, ProjectDeleteStatus } from "./delete";
import { RSC } from "./resource";
import { useProjectCatalog } from "./use-catalog";
import { TemplatePicker, TemplateStatus, refreshing } from "./templates";

export { ProjectDeleteStatus, useProjectCatalog };

export function ProjectNavigation({ active, children, t }: { active: string | null; children: ReactNode; t: Texts }) {
  const catalog = useProjectCatalog();

  return (
    <section>
      <Button asChild variant="outline" className="mb-3 w-full justify-start">
        <a href="/#new-project"><Plus aria-hidden="true" className="h-4 w-4" />{t[RSC.APP_PROJECTS_CREATE_BUTTON]}</a>
      </Button>
      <nav aria-label={t[RSC.APP_PROJECTS_LIST_LABEL]}>
        {catalog.loadFailed && <p role="alert" className="px-2 text-xs text-muted">{t[RSC.APP_PROJECTS_LOAD_ERROR_ALERT]}</p>}
        <ul className="grid gap-2">
          {catalog.projects?.map((project) => {
            const { id, name, state } = project;
            const selected = id === active;
            const Icon = selected ? FolderOpen : Folder;
            const requesting = catalog.requesting.has(id);
            const busy = requesting || state === "deleting";
            const blocked = busy || state === "delete-failed";
            const label = <>
              <Icon aria-hidden="true" className="h-4 w-4 shrink-0" />
              <span className="min-w-0 flex-1 wrap-anywhere">{name}<span className="block text-xs font-normal text-muted">
                <bdi dir="ltr">{id}</bdi>{!project.isOwner && ` · ${t["app.members.participant"]}`}
              </span></span>
              {selected && !blocked && <ChevronDown aria-hidden="true" className="h-4 w-4 shrink-0" />}
            </>;
            const style = `flex min-w-0 flex-1 items-center gap-2 rounded-md px-2 py-1.5 text-sm ${selected ? "font-semibold" : "text-muted"}`;
            return (
              <li key={id} data-testid={selected ? "project-identity" : undefined}>
                <div className={`flex items-center gap-0.5 rounded-md pe-1 ${selected ? "bg-canvas" : ""}`}>
                  {blocked ? <span className={`${style} opacity-60`} aria-disabled="true">{label}</span> :
                    <a href={projectPath(id)} aria-current={selected ? "location" : undefined} className={`${style} hover:text-fg`}>{label}</a>}
                  {!busy && !refreshing(project) && project.isOwner && !(project.template && state === "starting") && <ProjectDeleteButton project={project} t={t} />}
                </div>
                <ProjectDeleteStatus project={project} requesting={requesting} requestFailed={catalog.requestFailed.has(id)} t={t} />
                {!blocked && project.template && <TemplateStatus project={project} compact />}
                {selected && !blocked && (!project.template || state === "ready") && <div className="ms-3 mt-1 border-s border-line ps-1">{children}</div>}
              </li>
            );
          })}
        </ul>
      </nav>
    </section>
  );
}

export function ProjectCreate({ t }: { t: Texts }) {
  const [template, setTemplate] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<RSC | null>(null);
  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const id = String(form.get("id")).trim();
    setError(null);
    setPending(true);
    try {
      const kind = template ? template + (form.has("textOnly") ? "-text" : "") : undefined;
      const file = template === "archive" ? form.get("archive") : null;
      if (template === "archive" && (!(file instanceof File) || !file.size || file.size > 16 * 1024 * 1024)) throw new Error("invalid");
      await provisionProject(id, String(form.get("name")).trim(), form.has("integrationOnly"), kind, file instanceof File ? file : undefined);
      window.location.assign(projectPath(id));
    } catch (failure) {
      const message = failure instanceof Error ? failure.message : "";
      setError(message === "exists" ? RSC.APP_PROJECTS_CREATE_EXISTS_ALERT
        : message === "invalid" ? RSC.APP_PROJECTS_CREATE_INVALID_ALERT : RSC.APP_PROJECTS_CREATE_FAILED_ALERT);
      setPending(false);
    }
  };
  return (
    <section className="max-w-lg rounded-lg border border-line bg-card p-6" id="new-project">
      <h1 className="mb-5 text-xl font-semibold">{t[RSC.APP_PROJECTS_CREATE_TITLE_TEXT]}</h1>
      <form className="grid gap-4" onSubmit={(event) => void submit(event)}>
        <TemplatePicker value={template} onChange={setTemplate} disabled={pending} />
        <label className="grid gap-1 text-sm">{t[RSC.APP_PROJECTS_NAME_LABEL]}
          <Input name="name" required maxLength={80} disabled={pending} />
        </label>
        <label className="grid gap-1 text-sm">{t[RSC.APP_PROJECTS_ID_LABEL]}
          <Input name="id" required maxLength={32} pattern="[a-z0-9]([a-z0-9\-]{0,30}[a-z0-9])?" disabled={pending} />
        </label>
        <label className="flex items-start gap-2 text-sm"><Checkbox className="mt-0.5" name="integrationOnly" disabled={pending} />
          {t["app.tokens.dedicated"]}
        </label>
        <Button type="submit" disabled={pending} className="justify-self-start">{t[RSC.APP_PROJECTS_CREATE_BUTTON]}</Button>
        {pending && <p role="status" className="text-sm text-muted">{t[RSC.APP_PROJECTS_CREATE_PENDING_STATUS]}</p>}
        {error && <p role="alert" className="text-sm text-destructive">{t[error]}</p>}
      </form>
    </section>
  );
}
