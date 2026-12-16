import { useState } from "react";
import { Database, Download, FileArchive, Globe2, LoaderCircle, RotateCw } from "lucide-react";
import type { Project } from "dualcontext_domain/front";
import { Button } from "../../components/ui/button";
import { Checkbox, Input } from "../../components/ui/input";
import { resolveLanguage } from "../../i18n";

const ko = resolveLanguage() === "ko";
const options = [
  ["", Database, ko ? "빈 프로젝트" : "Blank project", ko ? "자료와 조사원을 직접 구성합니다." : "Set up your own sources and researchers."],
  ["knowledge", Globe2, ko ? "최신 지식 · IT · AI" : "Current knowledge · IT · AI",
    ko ? "서버에서 시사·통계·기술 뉴스·모델 사양·논문을 새로 수집합니다. 인터넷 연결이 필요합니다." : "Fetch current events, statistics, technology news, model specifications and research. Requires internet access on the server."],
  ["archive", FileArchive, ko ? "폐쇄망에 자료 반입" : "Import offline edition",
    ko ? "연결된 서버에서 받은 지식 ZIP으로 구성합니다. 외부에 접속하지 않습니다." : "Use a knowledge ZIP from a connected server. No external collection."],
] as const;

export function TemplatePicker({value,onChange,disabled}:{value:string;onChange:(id:string)=>void;disabled:boolean}) {
  const [tooLarge,setTooLarge]=useState(false);
  return <fieldset disabled={disabled} className="grid gap-2 text-sm">
    <legend className="mb-2 font-medium">{ko ? "프로젝트 생성 템플릿" : "Project template"}</legend>
    {options.map(([key,Icon,title,caption]) => <label key={key}
      className={`flex cursor-pointer items-start gap-3 rounded-lg border p-3 ${value===key?"border-fg bg-canvas":"border-line hover:bg-canvas"}`}>
      <input className="mt-1" type="radio" name="template" value={key} checked={value===key} onChange={()=>{setTooLarge(false);onChange(key);}}/>
      <Icon className="mt-0.5 size-4 shrink-0" aria-hidden="true"/>
      <span><span className="font-semibold">{title}</span><span className="mt-1 block text-xs leading-5 text-muted">{caption}</span></span>
    </label>)}
    {value==="archive" && <label className="mt-1 grid gap-2">
      {ko ? "지식 자료 ZIP · 최대 16 MB" : "Knowledge ZIP · up to 16 MB"}
      <Input type="file" name="archive" required accept=".zip,application/zip" onChange={e=>{
        const bad=(e.currentTarget.files?.[0]?.size??0)>16*1024*1024;
        setTooLarge(bad);e.currentTarget.setCustomValidity(bad?(ko?"16 MB 이하의 ZIP을 선택하세요.":"Select a ZIP up to 16 MB."):"");
      }}/>
      {tooLarge && <span role="alert" className="text-destructive">{ko?"파일이 16 MB보다 큽니다.":"File exceeds 16 MB."}</span>}
    </label>}
    {value && <label className="flex items-start gap-2 pt-1"><Checkbox className="mt-0.5" name="textOnly"/>
      <span>{ko?"모델 없이 전문 검색만 사용":"Use full-text search without models"}
        <span className="mt-1 block text-xs leading-5 text-muted">{ko?"기본 설정은 내부 임베딩·대화 모델로 조사원과 인용 검증을 구성합니다.":"The default uses internal embedding and chat models for retrieval and citations."}</span>
      </span>
    </label>}
  </fieldset>;
}

const stages:Record<string,string> = ko ? {
  queued:"작업 대기 중",collecting:"최신 자료 수집 중",indexing:"자료 검증 및 검색 색인 구성 중",ready:"준비 완료",
  "collection-failed":"자료 수집 실패 · 외부 연결과 출처 상태를 확인하세요.",
  "index-failed":"색인 구성 실패 · 내부 모델 서버와 작업 기록을 확인하세요.",
  "archive-failed":"자료 검증 실패 · 올바른 ZIP으로 새 프로젝트를 만드세요.",
  failed:"프로젝트 데이터베이스 생성 실패"
} : {
  queued:"Queued", collecting:"Collecting current sources",indexing:"Checking data and building indexes",ready:"Ready",
  "collection-failed":"Collection failed. Check external connectivity and sources.",
  "index-failed":"Indexing failed. Check internal models and worker logs.",
  "archive-failed":"Invalid archive. Create a project with a valid ZIP.",failed:"Database setup failed."
};

export function TemplateStatus({project,compact=false}:{project:Project;compact?:boolean}) {
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState(false);
  const stage=project.state==="failed" && project.templateStage==="queued"?"failed":project.templateStage??"queued";
  const endpoint="/api/project-catalog/"+encodeURIComponent(project.id)+"/template";
  const retry=async()=>{
    setError(false);setBusy(true);
    try {if(!(await fetch(endpoint,{method:"POST"})).ok) throw new Error();}
    catch {setError(true);}
    finally {setBusy(false);}
  };
  if (compact) return <div className="ms-8 text-xs text-muted">
    {stage==="ready"? <span>{project.collected} {project.isOwner && <a href={endpoint} download className="inline-flex items-center gap-1 underline"><Download className="size-3"/>ZIP</a>}</span>:stages[stage]}
  </div>;
  return <section className="max-w-xl rounded-lg border border-line bg-card p-6">
    <h1 className="mb-3 text-xl font-semibold">{project.name}</h1>
    <p className="flex gap-2 text-sm" role="status">{project.state==="starting" && <LoaderCircle className="size-4 animate-spin"/>}{stages[stage]}</p>
    {project.state==="starting" && <p className="mt-3 text-sm text-muted">{ko?"서버에서 계속 처리합니다. 창을 닫아도 프로젝트 목록에서 진행 상황을 확인할 수 있습니다.":"You can close this window. Check progress in the project list."}</p>}
    {project.isOwner && ["collection-failed","index-failed"].includes(stage) &&
      <Button className="mt-4" disabled={busy} onClick={()=>void retry()}><RotateCw className="size-4"/>{ko?"다시 시도":"Retry"}</Button>}
    {error && <p role="alert">{ko?"다시 시도하지 못했습니다.":"Could not retry."}</p>}
  </section>;
}
