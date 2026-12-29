import type { ResearcherGroup, Researcher, ResearcherDraft, RoutingQueryInput } from "dualcontext_domain/common";
import { createAuthoringApi, type AuthoringApi } from "../api/index";
import { DraftModel } from "../draft/store";
import { FindingsModel } from "../findings/store";
import { CheckModel } from "../funnel/store";
import { ImproveModel } from "../improve/store";
import { SliceModel } from "../kit/slice";
import { LiveModel } from "../live/store";
import { PreviewModel } from "../preview/store";
import { QueriesModel } from "../queries/store";
import { StatsModel } from "../stats/store";
import { realTimers, type StoreContext, type Timers } from "./context";
import { draftFingerprint, queriesFingerprint } from "./model";

/**
 * 라우팅 카드 하나의 상점: 하위 모델을 묶고, 초안 · 질의가 바뀌면 임베딩 단계 자동 재계산을 예약하고 받아 둔 예상 호출 수를 버린다.
 * 하위 모델끼리는 서로를 잡지 않고 StoreContext 의 함수로만 초안 · 질의를 읽는다.
 */
export class RoutingStore {
  readonly draft: SliceModel<ResearcherDraft>;
  /** 이름 → id 표시용 조사원 목록(이웃 질의의 expectedOthers 이름). */
  readonly researchers = new SliceModel<{ id: number; name: string }[]>([]);
  readonly queries: QueriesModel;
  readonly live: LiveModel;
  readonly check: CheckModel;
  readonly assist: DraftModel;
  readonly improve: ImproveModel;
  readonly stats: StatsModel;
  readonly findings: FindingsModel;
  readonly preview: PreviewModel;
  private readonly unsubscribe: () => void;
  private draftKey: string;
  private queriesKey = "";
  private loaded = false;
  /** 저장 전(새 조사원) 카드에서 만든 질의. 저장된 뒤 처음 읽을 때 서버에 옮기고 비운다. */
  private adopted: RoutingQueryInput[] = [];

  constructor(initial: ResearcherDraft, private readonly api: AuthoringApi = createAuthoringApi(), timers: Timers = realTimers) {
    this.draft = new SliceModel(initial);
    this.draftKey = draftFingerprint(initial);
    const ctx: StoreContext = { api, timers, draft: () => this.draft.value, queryInputs: () => this.queries.inputs() };
    this.queries = new QueriesModel(ctx);
    this.live = new LiveModel(ctx);
    this.check = new CheckModel(ctx);
    this.assist = new DraftModel(ctx);
    this.stats = new StatsModel(ctx);
    this.findings = new FindingsModel(ctx);
    this.improve = new ImproveModel(ctx, (input) => this.findings.create(input));
    this.preview = new PreviewModel(ctx);
    this.queriesKey = queriesFingerprint(this.queries.inputs());
    this.unsubscribe = this.queries.subscribe(() => {
      const key = queriesFingerprint(this.queries.inputs());
      if (key === this.queriesKey) return;
      this.queriesKey = key;
      this.inputsChanged();
    });
  }

  /** 새 조사원 카드의 저장하지 않은 질의를 넘겨받는다(start 가 서버에 만든다). */
  adopt(inputs: RoutingQueryInput[]): void {
    this.adopted = inputs;
  }

  /** 지금 초안 + 질의 세트의 지문(자동 재계산의 키). */
  liveKey(): string {
    return `${this.draftKey}:${this.queriesKey}`;
  }

  /** 폼이 렌더마다 부른다. 라우팅에 영향을 주는 내용이 같으면 아무것도 하지 않는다. */
  setDraft(draft: ResearcherDraft): void {
    const key = draftFingerprint(draft);
    if (key === this.draftKey) return;
    const groupChanged = draft.groupId !== this.draft.value.groupId;
    this.draftKey = key;
    this.draft.set(draft);
    this.inputsChanged();
    // 분석 기록은 소속 그룹 · 그 라우터 기록도 읽으므로 그룹이 바뀌면 다시 읽는다.
    if (groupChanged && this.loaded) void this.findings.load();
  }

  private inputsChanged(): void {
    this.check.invalidateEstimate();
    this.live.schedule(this.liveKey());
  }

  /** 처음 붙을 때 한 번: 질의 · 조사원 목록 · 기록 · 운영 정보를 읽고 첫 계산을 예약한다. */
  async start(researchers?: Researcher[], groups?: ResearcherGroup[]): Promise<void> {
    if (researchers) this.researchers.set(researchers);
    this.findings.groups = groups;
    if (this.loaded) return;
    this.loaded = true;
    if (!researchers) void this.api.researchers().then((list: Researcher[]) => this.researchers.set(list.map(({ id, name }) => ({ id, name }))), () => undefined);
    await this.queries.load();
    if (this.adopted.length > 0 && this.draft.value.id !== null) {
      const inputs = this.adopted;
      this.adopted = [];
      await this.queries.add(inputs);
    }
    this.live.schedule(this.liveKey());
    void this.check.loadHistory();
    void this.stats.load();
    void this.findings.load();
  }

  dispose(): void {
    this.unsubscribe();
    this.live.dispose();
    this.check.dispose();
    this.improve.dispose();
  }
}

/** 상점 수명: 카드가 사라져도(다른 화면으로 갔다 와도) 진행 중인 점검과 결과가 남도록 조사원 id 별로 둔다. */
const registryLimit = 8;
/**
 * 키: 조사원 id(새 조사원은 "new"). 범위: 이 브라우저 탭. 수명: 페이지를 다시 읽을 때까지.
 * 상한: registryLimit 개(가장 오래 쓰지 않은 것부터 dispose 하고 지운다).
 * 비우는 주체: storeFor — 넘칠 때, 그리고 새 조사원이 저장돼 같은 이름의 저장된 조사원 카드가 처음 열릴 때 "new" 상점(질의는 넘겨준다).
 */
const registry = new Map<string, RoutingStore>();

export function storeKey(draft: ResearcherDraft): string {
  return draft.id === null ? "new" : String(draft.id);
}

export function storeFor(draft: ResearcherDraft): RoutingStore {
  const key = storeKey(draft);
  const found = registry.get(key);
  if (found) {
    registry.delete(key);
    registry.set(key, found);
    return found;
  }
  const store = new RoutingStore(draft);
  const pending = registry.get("new");
  if (draft.id !== null && pending && pending.draft.value.name.trim() !== "" && pending.draft.value.name === draft.name) {
    store.adopt(pending.queries.value.items.filter((item) => item.id === null).map(({ id: _id, common: _common, ...input }) => ({ ...input, researcherId: draft.id })));
    dropStore("new");
  }
  registry.set(key, store);
  while (registry.size > registryLimit) {
    const [oldest, evicted] = registry.entries().next().value as [string, RoutingStore];
    evicted.dispose();
    registry.delete(oldest);
  }
  return store;
}

export function dropStore(key: string): void {
  registry.get(key)?.dispose();
  registry.delete(key);
}
