import type { Project, ProjectDeletionStage } from "dualcontext_domain/front";
import { Trash2 } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { Button } from "../../../components/ui/button";
import type { Texts } from "../../../i18n";
import { requestProjectDeletion } from "../catalog";
import { RSC } from "./resource";

const stages: Record<ProjectDeletionStage, RSC> = {
  queued: RSC.APP_PROJECTS_DELETE_QUEUED_STATUS,
  engine: RSC.APP_PROJECTS_DELETE_ENGINE_STATUS,
  database: RSC.APP_PROJECTS_DELETE_DATABASE_STATUS,
  storage: RSC.APP_PROJECTS_DELETE_STORAGE_STATUS,
  registry: RSC.APP_PROJECTS_DELETE_REGISTRY_STATUS
};

export function ProjectDeleteStatus({ project, requesting, requestFailed = false, live = true, t }: {
  project: Project; requesting: boolean; requestFailed?: boolean; live?: boolean; t: Texts;
}) {
  if (requesting || project.state === "deleting") {
    const stage = project.state === "deleting" ? project.deleteStage : "queued";
    return <p role={live ? "status" : undefined} className="px-2 pb-1 text-xs text-muted">{t[stages[stage]]}</p>;
  }
  if (project.state === "delete-failed" || requestFailed) {
    return <p role={live ? "alert" : undefined} className="px-2 pb-1 text-xs text-danger">
      {t[project.state === "delete-failed" ? RSC.APP_PROJECTS_DELETE_FAILED_ALERT : RSC.APP_PROJECTS_DELETE_REQUEST_ALERT]}
    </p>;
  }
  return null;
}

export function ProjectDeleteButton({ project, t }: { project: Project; t: Texts }) {
  const [confirming, setConfirming] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useId();
  const description = useId();
  const retry = project.state === "delete-failed";
  const label = t[retry ? RSC.APP_PROJECTS_DELETE_RETRY_BUTTON : RSC.APP_PROJECTS_DELETE_OPEN_BUTTON]
    .replace("{name}", () => project.name);

  useEffect(() => {
    if (confirming && !dialog.current?.open) dialog.current?.showModal();
  }, [confirming]);

  return (
    <>
      <Button type="button" variant="ghost" size="sm" className="size-8 shrink-0 justify-center px-0 hover:text-danger"
        disabled={project.creating} aria-label={label} title={label} onClick={() => setConfirming(true)}>
        <Trash2 aria-hidden="true" className="size-4" />
      </Button>
      {confirming && <dialog ref={dialog} aria-labelledby={title} aria-describedby={description}
        onClose={() => setConfirming(false)}
        className="fixed inset-0 m-auto w-[calc(100%-2rem)] max-w-md rounded-lg border border-line bg-sidebar p-5 text-fg backdrop:bg-black/60">
        <h2 id={title} className="text-lg font-semibold">{t[RSC.APP_PROJECTS_DELETE_TITLE_TEXT]}</h2>
        <p className="mt-2 break-words text-sm">
          {project.name} <bdi className="text-xs text-muted" dir="ltr">({project.id})</bdi>
        </p>
        <p id={description} className="mt-2 text-sm text-muted">{t[RSC.APP_PROJECTS_DELETE_DESCRIPTION_MESSAGE]}</p>
        <div className="mt-5 flex justify-end gap-2">
          <Button type="button" variant="outline" onClick={() => dialog.current?.close()}>{t[RSC.APP_PROJECTS_DELETE_CANCEL_BUTTON]}</Button>
          <Button type="button" className="bg-danger text-sidebar hover:bg-danger/90" onClick={() => {
            dialog.current?.close();
            void requestProjectDeletion(project.id);
          }}>{t[RSC.APP_PROJECTS_DELETE_CONFIRM_BUTTON]}</Button>
        </div>
      </dialog>}
    </>
  );
}
