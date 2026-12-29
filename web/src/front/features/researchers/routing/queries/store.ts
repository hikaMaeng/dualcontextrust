import type { RoutingExpectation, RoutingQuery, RoutingQueryCandidate, RoutingQueryInput, RoutingQueryPatch, RoutingQueryPurpose } from "dualcontext_domain/common";
import { SliceModel } from "../kit/slice";
import type { Status, StoreContext } from "../store/context";
import { candidateToInput, hasQuery, importToInput, parseImport, toInputs, type QueryItem } from "./model";

export type QueriesState = {
  /** 대상 조사원 세트 + 공통 세트. 새 조사원(id 없음)의 질의는 저장하지 않고 여기에만 있다(카드 상점의 수명과 같다). */
  items: QueryItem[];
  status: Status;
  /** 마지막 쓰기(추가 · 수정 · 삭제 · 가져오기) 실패. */
  writeFailed: boolean;
  candidates: RoutingQueryCandidate[];
  candidatesStatus: Status;
  /** 생성 질의(아직 고르지 않음). 저장하지 않는다. */
  generated: RoutingQueryInput[];
  generateStatus: Status;
  import: { status: Status; error: "parse" | "empty" | null; added: number; skipped: number };
};

const toItem = (query: RoutingQuery, common: boolean): QueryItem => {
  const { createdAt: _createdAt, ...rest } = query;
  return { ...rest, common };
};

/** 로그 후보를 몇 개까지 읽는가. */
export const candidateLimit = 30;

/**
 * 점검 질의 하위 모델. 저장된 조사원이면 서버(/routing-queries)에 쓰고, 새 조사원이면 화면에만 둔다(점검 요청에 그대로 싣는다).
 */
export class QueriesModel extends SliceModel<QueriesState> {
  constructor(private readonly ctx: StoreContext) {
    super({
      items: [], status: "idle", writeFailed: false, candidates: [], candidatesStatus: "idle", generated: [], generateStatus: "idle",
      import: { status: "idle", error: null, added: 0, skipped: 0 }
    });
  }

  private keys = new WeakMap<QueryItem, string>();
  private sequence = 0;

  key(item: QueryItem) {
    if (item.id !== null) return String(item.id);
    if (!this.keys.has(item)) this.keys.set(item, `local-${++this.sequence}`);
    return this.keys.get(item)!;
  }

  private get researcherId(): number | null {
    return this.ctx.draft().id;
  }

  /** 점검 요청에 싣는 질의 세트. */
  inputs(): RoutingQueryInput[] {
    return toInputs(this.value.items);
  }

  async load(): Promise<void> {
    const id = this.researcherId;
    this.mutate((s) => void (s.status = "running"));
    try {
      const [own, common] = await Promise.all([id === null ? Promise.resolve([]) : this.ctx.api.listQueries(id), this.ctx.api.listQueries("common")]);
      this.mutate((s) => {
        const local = s.items.filter((item) => item.id === null);
        s.items = [...own.map((q) => toItem(q, false)), ...common.map((q) => toItem(q, true)), ...local];
        s.status = "done";
      });
    } catch {
      this.mutate((s) => void (s.status = "failed"));
    }
  }

  private async write<T>(action: () => Promise<T>): Promise<T | null> {
    try {
      const result = await action();
      if (this.value.writeFailed) this.mutate((s) => void (s.writeFailed = false));
      return result;
    } catch {
      this.mutate((s) => void (s.writeFailed = true));
      return null;
    }
  }

  /** 질의를 더한다. 저장된 조사원이면 서버에 만든다. */
  async add(inputs: RoutingQueryInput[]): Promise<void> {
    const fresh = inputs.filter((input) => input.text.trim() !== "" && !hasQuery(this.value.items, input.text));
    if (fresh.length === 0) return;
    const id = this.researcherId;
    if (id === null) {
      this.mutate((s) => void (s.items = [...s.items, ...fresh.map(input => ({ ...input, id: null, common: false }))]));
      return;
    }
    const created = await this.write(() => this.ctx.api.createQueries(fresh.map((input) => ({ ...input, researcherId: id }))));
    if (created) this.mutate((s) => void (s.items = [...s.items, ...created.map(q => toItem(q, false))]));
  }

  async update(index: number, patch: RoutingQueryPatch): Promise<void> {
    const item = this.value.items[index];
    if (!item || item.common) return;
    if (item.id !== null) {
      const saved = await this.write(() => this.ctx.api.updateQuery(item.id as number, patch));
      if (!saved) return;
    }
    const key = this.key(item);
    this.mutate(s => {
      s.items = s.items.map(row => {
        if (this.key(row) !== key) return row;
        const next = { ...row, ...patch };
        if (next.id === null) this.keys.set(next, key);
        return next;
      });
    });
  }

  async remove(index: number): Promise<void> {
    const item = this.value.items[index];
    if (!item || item.common) return;
    if (item.id !== null && (await this.write(() => this.ctx.api.deleteQuery(item.id as number).then(() => true))) === null) return;
    this.mutate(s => void (s.items = s.items.filter(row => this.key(row) !== this.key(item))));
  }

  /** 평가 세트 JSON 을 가져온다. 대상 조사원 이름으로 route-eval 의 topics 를 기대값으로 바꾼다. */
  async importText(text: string, fallbackSet: string): Promise<void> {
    const parsed = parseImport(text, this.ctx.draft().name, fallbackSet);
    if ("error" in parsed) {
      this.mutate((s) => void (s.import = { status: "failed", error: parsed.error, added: 0, skipped: 0 }));
      return;
    }
    const id = this.researcherId;
    this.mutate((s) => void (s.import = { status: "running", error: null, added: 0, skipped: parsed.skipped }));
    let added = 0;
    if (id === null) {
      const inputs = parsed.sets.flatMap(({ set, items }) => items.map((item) => importToInput(item, set, null)));
      const before = this.value.items.length;
      await this.add(inputs);
      added = this.value.items.length - before;
    } else {
      for (const { set, items } of parsed.sets) {
        const created = await this.write(() => this.ctx.api.importQueries({ researcherId: id, set, items }));
        if (!created) {
          this.mutate((s) => void (s.import = { status: "failed", error: null, added, skipped: parsed.skipped }));
          return;
        }
        added += created.length;
        this.mutate((s) => void (s.items = [...s.items, ...created.map(q => toItem(q, false))]));
      }
    }
    this.mutate((s) => void (s.import = { status: "done", error: null, added, skipped: parsed.skipped }));
  }

  async loadCandidates(): Promise<void> {
    this.mutate((s) => void (s.candidatesStatus = "running"));
    try {
      const candidates = await this.ctx.api.candidates(this.researcherId, candidateLimit);
      this.mutate((s) => {
        s.candidates = candidates;
        s.candidatesStatus = "done";
      });
    } catch {
      this.mutate((s) => void (s.candidatesStatus = "failed"));
    }
  }

  /** 로그 후보에 라벨을 달아 실제 질의로 더하고 후보 목록에서 뺀다. */
  async labelCandidate(candidate: RoutingQueryCandidate, expect: RoutingExpectation, purpose: RoutingQueryPurpose): Promise<void> {
    await this.add([candidateToInput(candidate, this.researcherId, expect, purpose)]);
    if (hasQuery(this.value.items, candidate.query)) this.mutate((s) => void (s.candidates = s.candidates.filter((c) => c !== candidate)));
  }

  /** 양성 · 이웃 질의를 생성한다(저장하지 않음, 작성자가 고른다). */
  async generate(positive: number, neighbor: number, verifyShare: number): Promise<void> {
    this.mutate((s) => void (s.generateStatus = "running"));
    try {
      const { queries } = await this.ctx.api.generate({ draft: this.ctx.draft(), positive, neighbor, verifyShare });
      this.mutate((s) => {
        s.generated = queries;
        s.generateStatus = "done";
      });
    } catch {
      this.mutate((s) => void (s.generateStatus = "failed"));
    }
  }

  /** 고른 생성 질의를 세트에 더한다. 고르지 않은 것은 버린다. */
  async acceptGenerated(indices: number[]): Promise<void> {
    const picked = this.value.generated.filter((_, index) => indices.includes(index)).map((q) => ({ ...q, researcherId: this.researcherId }));
    this.mutate((s) => void (s.generated = []));
    await this.add(picked);
  }
}
