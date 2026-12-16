const $ = (id) => document.getElementById(id);
const project = $("project");
const view = $("view");
const menu = [...document.querySelectorAll("nav a")];
let workspace;
let shownProject;
let generation = 0;

const kindNames = {
  pgvector: "벡터 데이터", hybrid: "BM25 + 임베딩", codebase: "코드베이스", crawler: "웹 크롤러",
  duckduckgo: "웹 검색", folder: "폴더", documents: "등록 문서",
};
const modes = { classic: "기본 조사", decompose: "질의 분해", reevaluate: "재평가 및 보강" };
const stateNames = { ok: "완료", success: "완료", running: "실행 중", cancelled: "취소됨", error: "실패", ready: "검색 가능" };
const titles = {
  researchers: ["조사원", "자료를 수집할 출처와 연결할 프로시저를 관리합니다."],
  procedures: ["프로시저", "수집 자료를 읽는 순서와 추출할 정보를 정의합니다."],
  routing: ["라우터", "그룹과 개별 라우터에서 조사원과 프로시저를 어떻게 고를지 정합니다."],
  plan: ["컨텍스트 계획", "질의 분해, 사전 컨텍스트, 재평가에 쓰는 한도와 프롬프트를 정합니다."],
  writers: ["라이터", "조사원과 프로시저가 모은 자료를 컨텍스트로 조립할 라이터를 정합니다."],
  settings: ["설정", "프로젝트에서 사용하는 OpenAI 호환 임베딩 서버와 LLM 서버를 연결합니다."],
  datasets: ["데이터셋", "조사원이 읽는 벡터 데이터셋과 등록 문서를 관리합니다."],
  try: ["시험 실행", "질문을 보내고 조사원, 프로시저, 라이터가 만든 컨텍스트를 확인합니다."],
  runs: ["실행 로그", "시험 실행과 MCP 호출에 쓰인 설정과 결과를 확인합니다."],
  mcp: ["MCP 연결", "이 프로젝트의 컨텍스트를 MCP 클라이언트에서 사용합니다."],
};

function element(tag, attrs = {}, ...children) {
  const item = document.createElement(tag);
  for (const [name, value] of Object.entries(attrs)) {
    if (value != null && value !== false) item.setAttribute(name, value === true ? "" : String(value));
  }
  for (const child of children.flat()) if (child != null) item.append(child);
  return item;
}
const p = (text, attrs) => element("p", attrs, text);
const heading = (text) => element("h2", {}, text);
const action = (text, run, attrs = {}) => {
  const button = element("button", { type: "button", ...attrs }, text);
  button.addEventListener("click", run);
  return button;
};
const link = (text, href) => element("a", { href }, text);
const opts = (labels) => Object.entries(labels).map(([value, label]) => [value, label]);
const pathFor = (id = project.value) => `/api/projects/${encodeURIComponent(id)}`;

async function request(url, options) {
  const response = await fetch(url, options);
  if (response.status === 401) location.reload();
  if (response.status === 204) return undefined;
  const raw = await response.text();
  let value;
  try { value = JSON.parse(raw); } catch { value = { error: raw }; }
  if (!response.ok) throw Error(value.error || `HTTP ${response.status}`);
  return value;
}

const send = (url, method, data) => request(url, {
  method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(data),
});
const config = () => workspace.config;

function notify(text, bad = false) {
  const note = $("notification");
  note.hidden = !text;
  note.textContent = text || "";
  note.setAttribute("role", bad ? "alert" : "status");
  note.classList.toggle("error", bad);
}

async function save(next, keys = {}) {
  const id = project.value;
  const result = await send(`${pathFor(id)}/settings`, "PUT", { revision: workspace.revision, config: next, ...keys });
  if (id !== project.value) return false;
  workspace = result;
  return true;
}

function field(label, value, options = {}) {
  const { type = "text", choices, optional = false, rows = 5 } = options;
  let input;
  let read;
  if (choices) {
    input = element("select");
    for (const [id, name] of choices) input.append(element("option", { value: id }, name));
    input.value = value == null ? "" : value;
    read = () => options.numeric ? (input.value ? Number(input.value) : null) : input.value;
  } else if (["area", "json", "lines"].includes(type)) {
    input = element("textarea", { rows, spellcheck: type !== "json" });
    input.value = type === "json" ? JSON.stringify(value, null, 2) : type === "lines" ? (value || []).join("\n") : value || "";
    if (type === "json") input.classList.add("code");
    read = () => {
      if (type === "json") {
        try { return JSON.parse(input.value); } catch { throw Error(`${label} 항목의 JSON을 확인하세요.`); }
      }
      if (type === "lines") return input.value.split(/\r?\n|,/).map((s) => s.trim()).filter(Boolean);
      return input.value;
    };
  } else {
    input = element("input", { type, autocomplete: type === "password" ? "new-password" : "off" });
    if (type === "checkbox") input.checked = Boolean(value); else input.value = value ?? "";
    if (!optional && !["checkbox", "password"].includes(type)) input.required = true;
    read = () => type === "checkbox" ? input.checked : type === "number" ? Number(input.value) : input.value.trim();
  }
  const box = element("label", { class: type === "checkbox" ? "field check" : "field" }, element("span", {}, label), input);
  return { box, input, read };
}

function form(name, fields, handle, extra = null, submitText = "저장") {
  const submit = element("button", { type: "submit", class: "primary" }, submitText);
  const status = element("p", { role: "status", class: "form-status" });
  const buttons = element("div", { class: "actions" }, submit, extra);
  const result = element("form", { class: "form", "aria-label": name }, Object.values(fields).map((entry) => entry.box), buttons, status);
  result.addEventListener("submit", async (event) => {
    event.preventDefault();
    submit.disabled = true;
    status.textContent = "";
    try {
      const data = Object.fromEntries(Object.entries(fields).map(([key, value]) => [key, value.read()]));
      await handle(data);
    } catch (error) {
      status.textContent = error.message;
      status.setAttribute("role", "alert");
    } finally { submit.disabled = false; }
  });
  return result;
}

function table(label, headers, rows) {
  const header = element("thead", {}, element("tr", {}, headers.map((text) => element("th", { scope: "col" }, text))));
  const body = element("tbody", {}, rows.map((row) => element("tr", {}, row.map((value) => element("td", {}, value ?? "—")))));
  return element("div", { class: "table-wrap" }, element("table", { "aria-label": label }, header, body));
}

function details(name, body) {
  return element("details", {}, element("summary", {}, name), body);
}
const pre = (text) => element("pre", { class: "text-block" }, typeof text === "string" ? text : JSON.stringify(text, null, 2));
const panel = (title, ...body) => element("section", { class: "panel", "aria-label": title }, heading(title), body.flat());
const groupChoices = (entries, none) => [...(none ? [["", "없음"]] : []), ...entries.map((item) => [item.id, item.name])];

function resources(key, title, rows, summary, defaults, fields, empty, beforeSave) {
  const dialog = element("dialog", { "aria-label": `${title} 편집` });
  const filter = field(`${title} 찾기`, "", { optional: true, type: "search" });
  const results = element("div");
  function draw() {
    const needle = filter.read().toLowerCase();
    const matches = rows.filter((item) => `${item.name} ${summary(item).join(" ")}`.toLowerCase().includes(needle));
    results.replaceChildren(matches.length
      ? table(`${title} 목록`, ["이름", "설정", "상태"], matches.map((item) => [
        action(item.name, () => edit(item), { class: "item-link", "aria-label": `${item.name} 편집` }), ...summary(item),
      ]))
      : p(needle ? "일치하는 항목이 없습니다." : empty, { class: "empty" }));
  }
  function edit(item) {
    const isNew = !item;
    const data = item ? structuredClone(item) : { id: Math.max(0, ...rows.map((v) => v.id)) + 1, ...defaults() };
    const finish = async (nextRows, updated) => {
      const next = structuredClone(config());
      next[key] = nextRows;
      if (beforeSave) beforeSave(next, updated, data);
      if (!await save(next)) return;
      dialog.close();
      await render("설정을 저장했습니다.");
    };
    const remove = isNew ? null : action("삭제", async () => {
      if (!confirm(`${data.name} 항목을 삭제할까요?`)) return;
      try { await finish(rows.filter((other) => other.id !== data.id), null); } catch (error) {
        const status = dialog.querySelector(".form-status");
        status.setAttribute("role", "alert");
        status.textContent = error.message;
      }
    }, { class: "danger" });
    dialog.replaceChildren(
      element("div", { class: "dialog-header" }, heading(isNew ? `${title} 추가` : data.name), action("닫기", () => dialog.close())),
      form(`${title} 설정`, fields(data), async (values) => {
        const updated = { ...data, ...values };
        const nextRows = isNew ? [...rows, updated] : rows.map((old) => old.id === data.id ? updated : old);
        await finish(nextRows, updated);
      }, remove),
    );
    dialog.showModal();
  }
  filter.input.addEventListener("input", draw);
  draw();
  return element("section", { class: "panel", "aria-label": `${title} 관리` },
    element("div", { class: "toolbar" }, heading(title), action(`${title} 추가`, () => edit(), { class: "primary" })),
    filter.box, results, dialog);
}

function researchers() {
  const cfg = config();
  return resources("researchers", "조사원", cfg.researchers,
    (r) => [`${kindNames[r.type]} · ${cfg.groups.find((g) => g.id === r.groupId)?.name ?? "그룹 없음"}`, r.enabled ? "사용" : "중지"],
    () => ({ name: "", enabled: true, description: "", keywords: [], type: "documents", config: { topK: 5 }, procedureIds: [], defaultProcedureId: null, groupId: cfg.groups[0]?.id, router: null, routing: null }),
    (r) => ({
      name: field("이름", r.name), description: field("설명", r.description, { type: "area", rows: 3 }),
      enabled: field("조사원 사용", r.enabled, { type: "checkbox" }),
      type: field("자료 출처", r.type, { choices: opts(kindNames) }),
      groupId: field("조사원 그룹", r.groupId, { choices: groupChoices(cfg.groups), numeric: true }),
      keywords: field("키워드", r.keywords, { type: "lines", rows: 3 }),
      procedureIds: field("연결 프로시저 ID", r.procedureIds, { type: "json", rows: 2 }),
      defaultProcedureId: field("기본 프로시저", r.defaultProcedureId, { choices: groupChoices(cfg.procedures, true), numeric: true }),
      config: field("자료 출처 설정 (JSON)", r.config, { type: "json" }),
      router: field("개별 라우터 (JSON)", r.router, { type: "json", rows: 3 }),
      routing: field("라우팅 프로필 (JSON)", r.routing, { type: "json", rows: 3 }),
    }), "조사원이 없습니다. 라우터와 그룹을 만든 뒤 조사원을 추가하세요.");
}

function procedures() {
  const cfg = config();
  return resources("procedures", "프로시저", cfg.procedures,
    (p) => [`ID ${p.id} · ${p.steps.length}단계`, p.enabled ? "사용" : "중지"],
    () => ({ name: "", enabled: true, appliesWhen: [], steps: [], impacts: [], outputFormat: "" }),
    (p) => ({ name: field("이름", p.name), enabled: field("프로시저 사용", p.enabled, { type: "checkbox" }),
      appliesWhen: field("적용 조건", p.appliesWhen, { type: "lines" }), steps: field("분석 순서", p.steps, { type: "lines" }),
      impacts: field("추출할 정보", p.impacts, { type: "lines" }), outputFormat: field("출력 형식", p.outputFormat, { type: "area", rows: 3 }),
    }), "등록된 프로시저가 없습니다.", (next, updated, original) => {
      if (updated) return;
      for (const r of next.researchers) {
        r.procedureIds = r.procedureIds.filter((id) => id !== original.id);
        if (r.defaultProcedureId === original.id) r.defaultProcedureId = null;
      }
    });
}

function routing() {
  const cfg = config();
  return [
    resources("routers", "라우터", cfg.routers,
      (r) => [r.stage.steps.map((s) => ({ keyword: "키워드", embedding: "임베딩", llm: "LLM" })[s.type]).join(" → "), `${r.stage.steps.length}단계`],
      () => ({ name: "", stage: { steps: [{ type: "keyword", topK: 3, parts: true }] } }),
      (r) => ({ name: field("이름", r.name), stage: field("단계 설정 (JSON)", r.stage, { type: "json", rows: 10 }) }), "라우터가 없습니다."),
    resources("groups", "조사원 그룹", cfg.groups,
      (g) => [cfg.routers.find((r) => r.id === g.routerId)?.name, `조사원 ${cfg.researchers.filter((r) => r.groupId === g.id).length}개`],
      () => ({ name: "", description: "", routerId: cfg.routers[0]?.id, procedureRouterId: null }),
      (g) => ({ name: field("이름", g.name), description: field("설명", g.description, { type: "area", rows: 3 }),
        routerId: field("조사원 라우터", g.routerId, { choices: groupChoices(cfg.routers), numeric: true }),
        procedureRouterId: field("프로시저 라우터", g.procedureRouterId, { choices: groupChoices(cfg.routers, true), numeric: true }),
      }), "조사원 그룹이 없습니다."),
    panel("공통 라우팅", form("공통 라우팅 설정", {
      split: field("복합 질의 분해 (JSON)", cfg.routing.split, { type: "json", rows: 7 }),
      procedure: field("공통 프로시저 라우팅 (JSON)", cfg.routing.procedure, { type: "json", rows: 7 }),
    }, (routing) => saveConfig({ ...cfg, routing }))),
  ];
}

function writers() {
  return resources("writers", "라이터", config().writers,
    (w) => [`${w.engine === "llm" ? "LLM" : "템플릿"} · ${w.mode === "per_pair" ? "쌍별" : "일괄"}`, w.active ? "활성" : "대기"],
    () => ({ name: "", engine: "template", mode: "batch", prompt: "", active: false }),
    (w) => ({ name: field("이름", w.name), engine: field("작성 방식", w.engine, { choices: opts({ template: "템플릿", llm: "LLM" }) }),
      mode: field("처리 단위", w.mode, { choices: opts({ batch: "일괄", per_pair: "쌍별" }) }),
      active: field("프로젝트의 기본 라이터로 사용", w.active, { type: "checkbox" }),
      prompt: field("LLM 프롬프트", w.prompt, { type: "area", rows: 12 }),
    }), "기본 템플릿으로 조립합니다.", (next, updated) => {
      if (updated?.active) next.writers.forEach((w) => { w.active = w.id === updated.id; });
    });
}

async function saveConfig(next, keys = {}) {
  if (await save(next, keys)) await render("설정을 저장했습니다.");
}

function plan() {
  const cfg = config();
  const c = cfg.plan;
  return panel("계획 설정", form("컨텍스트 계획 설정", {
    mode: field("기본 실행 모드", c.mode, { choices: opts(modes) }),
    maxLevels: field("최대 의존성 단계", c.maxLevels, { type: "number" }),
    maxNeedsPerItem: field("항목별 사전 요구 상한", c.maxNeedsPerItem, { type: "number" }),
    maxItems: field("최초 계획 항목 수", c.maxItems, { type: "number" }),
    maxProvidedChars: field("사전 컨텍스트 글자 수", c.maxProvidedChars, { type: "number" }),
    dedupe: field("중복 정리", c.dedupe, { choices: opts({ name: "이름", llm: "LLM" }) }),
    gapCheck: field("빈틈 조사", c.gapCheck, { choices: opts({ off: "끔", shadow: "판정만 기록", on: "사용" }) }),
    reevaluate: field("재평가 설정 (JSON)", c.reevaluate, { type: "json", rows: 6 }),
    prompts: field("계획 프롬프트 (JSON)", c.prompts, { type: "json", rows: 8 }),
  }, (plan) => saveConfig({ ...cfg, plan })));
}

function settings() {
  return ["embedding", "chat"].map((kind) => {
    const cfg = config();
    const endpoint = cfg.ai[kind];
    const embedding = kind === "embedding";
    const name = embedding ? "임베딩 서버" : "LLM 서버";
    const baseUrl = field("서버 주소", endpoint.baseUrl, { optional: true });
    const model = field("모델", endpoint.model, { optional: true });
    const list = element("datalist", { id: `${kind}-models` });
    model.input.setAttribute("list", list.id);
    model.box.append(list);
    const modelStatus = element("p", { role: "status" });
    const loadModels = action("모델 목록 불러오기", async () => {
      loadModels.disabled = true;
      try {
        const models = await request(`${pathFor()}/models?kind=${kind}`);
        list.replaceChildren(...models.map((value) => element("option", { value })));
        modelStatus.textContent = models.length ? models.join(" · ") : "모델 목록이 비어 있습니다.";
      } catch (error) { modelStatus.textContent = error.message; } finally { loadModels.disabled = false; }
    });
    return panel(name, form(`${name} 설정`, { baseUrl, model,
      ...(!embedding && { contextTokens: field("컨텍스트 창 (토큰)", endpoint.contextTokens, { type: "number" }) }),
      key: field(endpoint.hasApiKey ? "API 키 (저장됨, 비우면 유지)" : "API 키", "", { type: "password" }),
      clear: field("저장된 API 키 지우기", false, { type: "checkbox" }),
    }, async ({ key, clear, ...data }) => {
      const keys = key || clear ? { [`${kind}Key`]: clear ? "" : key } : {};
      await saveConfig({ ...cfg, ai: { ...cfg.ai, [kind]: { ...endpoint, ...data } } }, keys);
    }, loadModels), modelStatus);
  });
}

async function datasets() {
  const rows = await request(`${pathFor()}/datasets`);
  return [
    panel("벡터 데이터셋", rows.length ? table("데이터셋 목록", ["이름", "활성 빌드", "문서", "청크"], rows.map((row) => [
      row.name, row.activeBuildId == null ? "준비되지 않음" : `#${row.activeBuildId} · ${stateNames[row.status] || row.status}`, row.documents, row.chunks,
    ])) : p("활성 벡터 데이터셋이 없습니다.", { class: "empty" })),
    panel("문서 등록", form("문서 등록", {
      id: field("문서 ID", ""), revision: field("판본", "1"), title: field("제목", ""),
      text: field("본문", "", { type: "area", rows: 9 }), origin: field("출처", "", { optional: true }),
    }, async ({ origin, ...document }) => {
      await send(`${pathFor()}/documents`, "POST", { ...document, origin: origin || null });
      notify("문서를 등록했습니다.");
    }, null, "문서 등록")),
  ];
}

function tryRun() {
  const cfg = config();
  const output = element("section", { "aria-label": "시험 실행 결과", class: "run-output" });
  const stage = element("p", { role: "status" });
  output.append(stage);
  const active = cfg.writers.find((writer) => writer.active);
  const flow = element("ol", { class: "flow", "aria-label": "컨텍스트 생성 순서" },
    [["라우팅", `${cfg.groups.length}개 그룹`, "#routing"], ["자료 수집", `${cfg.researchers.filter((r) => r.enabled).length}개 조사원`, "#researchers"],
     ["프로시저 적용", `${cfg.procedures.filter((p) => p.enabled).length}개 프로시저`, "#procedures"], ["컨텍스트 작성", active?.name || "기본 조립", "#writers"]]
      .map(([label, value, href]) => element("li", {}, link(label, href), p(value))));
  const query = field("질문", "", { type: "area", rows: 5 });
  query.input.required = true;
  query.input.placeholder = "예: 상법에서 회사 합병의 포괄승계는 무슨 뜻인가?";
  const trial = form("시험 실행", { query, mode: field("실행 모드", cfg.plan.mode, { choices: opts(modes) }),
    writerId: field("라이터", "", { choices: [["", "지정 안 함 (그래프 정책 따름)"], ...groupChoices(cfg.writers)], numeric: true }),
    size: field("컨텍스트 길이", "", { choices: opts({ "": "전체", small: "짧게", medium: "보통", large: "길게" }) }),
  }, async ({ size, ...input }) => {
    const current = generation;
    const base = pathFor();
    output.replaceChildren(stage);
    stage.textContent = "실행을 시작합니다.";
    const pending = await send(`${base}/runs`, "POST", { ...input, size: size || null });
    const url = `${base}/runs/${pending.runId}`;
    const cancel = action("시험 실행 취소", async () => {
      try { await send(`${url}/cancel`, "POST", {}); } catch (error) { stage.textContent = error.message; }
    });
    output.append(cancel);
    while (current === generation) {
      const item = await request(url);
      if (item.status !== "running") {
        output.replaceChildren(runResult(item));
        return;
      }
      stage.textContent = ({ route: "라우터가 조사원을 고르는 중", research: "자료 및 프로시저를 확인하는 중", write: "컨텍스트를 작성하는 중" })[item.stage] || "실행 대기 중";
      await new Promise((resolve) => setTimeout(resolve, 700));
    }
  }, null, "컨텍스트 만들기");
  return [flow, panel("질문", trial), output];
}

function runResult(item) {
  const result = item.result ?? {};
  const resultPanels = [panel("실행 결과", p(`${stateNames[item.status] || item.status} · ${item.source === "mcp" ? "MCP" : "시험 실행"}`), item.error ? p(item.error, { role: "alert" }) : null)];
  if (item.settingsRevision) resultPanels[0].append(p(`설정 판본 ${item.settingsRevision}`));
  if (result.warnings?.length) resultPanels[0].append(element("ul", {}, result.warnings.map((warning) => element("li", {}, warning))));
  if (result.context) resultPanels.push(panel("생성된 컨텍스트", pre(result.context)));
  else if (item.status === "ok") resultPanels.push(panel("생성된 컨텍스트", p("질문에 맞는 자료를 찾지 못했습니다.", { class: "empty" })));
  if (result.pairs?.length) resultPanels.push(panel("조사원과 프로시저",
    ...result.pairs.map((pair) => details(`${pair.researcher}${pair.procedure ? ` · ${pair.procedure}` : ""} (${pair.materials?.length ?? pair.materialCount ?? 0}개 자료)`,
      element("div", {}, pair.error ? p(pair.error, { role: "alert" }) : null, (pair.materials || []).map((m) =>
        element("article", { class: "material" }, element("h3", {}, m.title), m.origin ? p(m.origin) : null, pre(m.text))))))));
  if (result.answers) resultPanels.push(panel("답변 비교", element("div", { class: "comparison" },
    ...[["before","증강 전"],["after","증강 후"]].map(([key, label]) =>
      element("article", {}, element("h3", {}, label), pre(result.answers[key]?.text || result.answers[key]?.error || "응답 없음"))))));
  if (result.plan) resultPanels.push(panel("컨텍스트 계획", p(`종료 사유 ${result.plan.stop ?? "—"}`),
    result.plan.items?.length ? table("계획 항목", ["항목", "선행 아이템", "상태"], result.plan.items.map((item) => [
      item.name, item.needs.join(", "), item.status,
    ])) : null, details("단계 상세", pre(result.plan))));
  if (result.routing) resultPanels.push(panel("라우팅 기록",
    Array.isArray(result.routing) && result.routing.length > 0 ? table("라우팅 선택", ["구분", "라우터 또는 조사원", "선택"],
      result.routing.map((entry) => [entry.kind, entry.router || entry.researcher, entry.selected?.join(", ") || "—"])) : null,
    details("라우팅 상세", pre(result.routing))));
  if (result.writer) resultPanels.push(panel("라이터 기록", p(`${result.writer.name || "기본 조립"} · ${result.writer.calls}회`),
    result.writer.errors?.length ? pre(result.writer.errors.join("\n")) : null));
  if (result.nodes?.length) resultPanels.push(panel("과거 실행 노드", details("실행 단계", pre(result.nodes))));
  return element("div", { class: "results" }, resultPanels);
}

async function runs(id) {
  if (id) return [link("← 실행 목록", "#runs"), runResult(await request(`${pathFor()}/runs/${encodeURIComponent(id)}`))];
  const history = element("div", { class: "history" });
  const notice = element("p", { role: "status" });
  const base = pathFor();
  async function load(q, offset) {
    const limit = 30;
    const params = new URLSearchParams({ q, offset, limit: limit + 1 });
    history.setAttribute("aria-busy", "true");
    try {
      const list = await request(`${base}/runs?${params}`);
      const rows = list.slice(0, limit).map((item) => [
        link(item.query || item.id, `#runs/${encodeURIComponent(item.id)}`),
        item.source === "mcp" ? "MCP" : item.legacy ? "기존 서비스" : (item.source === "api" ? "HTTP" : "시험 실행"),
        stateNames[item.status] || item.status,
        new Date(item.createdAt).toLocaleString("ko-KR"),
      ]);
      history.replaceChildren(rows.length ? table("실행 목록", ["질문", "출처", "상태", "시간"], rows) : p("실행 기록이 없습니다.", { class: "empty" }),
        element("div", { class: "actions" },
          action("이전 페이지", () => load(q, offset - limit), { disabled: offset === 0 }),
          action("다음 페이지", () => load(q, offset + limit), { disabled: list.length <= limit })),
        );
      notice.textContent = rows.length ? `${offset + 1}–${offset + rows.length}번째 실행` : "";
      notice.setAttribute("role", "status");
    } catch (error) {
      notice.textContent = error.message;
      notice.setAttribute("role", "alert");
    } finally { history.setAttribute("aria-busy", "false"); }
  }
  const search = form("실행 검색", { q: field("질문 검색", "", { type: "search", optional: true }) }, ({ q }) => load(q, 0), null, "검색");
  await load("", 0);
  return panel("최근 실행", search, history, notice);
}

function mcp() {
  const id = project.value;
  const url = `${location.origin}/api/projects/${encodeURIComponent(id)}/mcp`;
  const stdio = `docker exec -i --user 65532:65532 dualcontextrust-app-1 dualcontextrust --stdio --project ${id}`;
  const copy = (value) => action("복사", async () => {
    await navigator.clipboard.writeText(value);
    notify("클립보드에 복사했습니다.");
  });
  return [panel("HTTP 연결", pre(url), copy(url)), panel("stdio 연결", pre(stdio), copy(stdio)),
    panel("augment_context", table("MCP 도구 인자", ["인자", "사용법"], [
      ["query", "확인이 필요한 질문"], ["effort", "light 기본 조사 · middle 질의 분해 · high / xhigh 재평가"],
      ["size", "small · medium · large · 생략하면 전체"],
    ]))];
}

const views = { researchers, procedures, routing, plan, writers, settings, datasets, try: tryRun, runs, mcp };

async function render(message) {
  if (!project.value) return;
  const current = ++generation;
  notify();
  const [requested, id] = location.hash.slice(1).split("/");
  const name = Object.hasOwn(views, requested) ? requested : "try";
  const [title, description] = titles[name];
  $("project-name").textContent = project.value === "dualcontext" ? "DualContext" : project.value;
  $("view-title").textContent = title;
  $("view-description").textContent = description;
  menu.forEach((item) => item.hash === `#${name}` ? item.setAttribute("aria-current", "page") : item.removeAttribute("aria-current"));
  view.setAttribute("aria-busy", "true");
  view.replaceChildren(p("불러오는 중", { role: "status" }));
  try {
    if (shownProject !== project.value || !workspace) {
      const id = project.value;
      const value = await request(`${pathFor(id)}/settings`);
      if (current !== generation) return;
      workspace = value;
      shownProject = id;
    }
    const content = await views[name](id ? decodeURIComponent(id) : null);
    if (current !== generation) return;
    view.replaceChildren(...[content].flat());
    $("connection").textContent = "프로젝트 DB 연결됨";
    if (message) notify(message);
  } catch (error) {
    if (current !== generation) return;
    view.replaceChildren();
    notify(error.message, true);
  } finally { if (current === generation) view.setAttribute("aria-busy", "false"); }
}

project.addEventListener("change", () => {
  localStorage.setItem("dualcontext.project", project.value);
  if (location.hash.startsWith("#runs/")) location.hash = "#runs"; else render();
});
window.addEventListener("hashchange", () => render());

$("sign-out").addEventListener("click", async () => {
  try {
    await request("/api/auth/logout", { method: "POST" });
    location.reload();
  } catch (error) {
    notify(error.message, true);
  }
});

try {
  const [session, projects] = await Promise.all([request("/api/auth/session"), request("/api/projects")]);
  if (!projects.length) location.replace("/");
  window.addEventListener("focus", () => {
    void Promise.all([request("/api/auth/session"), request("/api/projects")]).then(([current, ids]) => {
      if (current.email !== session.email || !ids.includes(project.value)) location.reload();
      else if (ids.join() !== Array.from(project.options, option => option.value).join()) {
        const selected = project.value;
        populate(ids);
        project.value = selected;
      }
    }).catch(() => {});
  });
  function populate(ids) {
    project.replaceChildren(...ids.map((id) => element("option", { value: id }, id === "dualcontext" ? "DualContext" : id)));
  }
  populate(projects);
  const saved = localStorage.getItem("dualcontext.project");
  if (projects.includes(saved)) project.value = saved;
  project.disabled = false;
  await render();
} catch (error) {
  $("connection").textContent = "프로젝트 연결 실패";
  notify(error.message, true);
}
