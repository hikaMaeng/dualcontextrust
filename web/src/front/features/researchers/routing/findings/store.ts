import type { ResearcherGroup, FindingStatus, FindingTargetKind, RoutingFinding, RoutingFindingInput } from "dualcontext_domain/common";
import { SliceModel } from "../kit/slice";
import type { Status, StoreContext } from "../store/context";
import { findingInput, sortFindings, targetsFor, type FindingTarget } from "./model";

export type FindingsState = {
  /** 조사원 · 소속 그룹 · 그룹 라우터 기록을 합친 목록. */
  items: RoutingFinding[];
  /** 읽은 대상(이름 표시와 새 기록의 대상 선택). */
  targets: FindingTarget[];
  status: Status;
  writeFailed: boolean;
};

/**
 * 분석 기록: 이 조사원 · 소속 그룹 · 그 그룹 라우터를 대상으로 한 기록(에이전트 세션 · 스크립트 · 작성자 · 개선 재측정이 올린 것).
 * 작성자에게 보이는 자료이며 설명을 바꾸지 않는다. 새 조사원도 그룹 · 라우터 기록은 읽는다.
 */
export class FindingsModel extends SliceModel<FindingsState> {
  constructor(private readonly ctx: StoreContext) {
    super({ items: [], targets: [], status: "idle", writeFailed: false });
  }

  groups?: ResearcherGroup[];

  async load(): Promise<void> {
    const draft = this.ctx.draft();
    this.mutate((s) => void (s.status = "running"));
    try {
      const [groups, routers] = await Promise.all([this.groups ?? this.ctx.api.groups(), this.ctx.api.routers()]);
      const targets = targetsFor(draft, groups, routers);
      const lists = await Promise.all(targets.map((target) => this.ctx.api.listFindings(target.kind, target.id)));
      this.mutate((s) => {
        s.targets = targets;
        s.items = sortFindings(lists.flat());
        s.status = "done";
      });
    } catch {
      this.mutate((s) => void (s.status = "failed"));
    }
  }

  /** 기록을 올린다. 대상은 읽은 대상 중 kind 로 고른다. */
  async add(observation: string, author: string, kind: FindingTargetKind): Promise<boolean> {
    const target = this.value.targets.find((entry) => entry.kind === kind);
    if (!target || observation.trim() === "") return false;
    return (await this.create(findingInput(target, this.ctx.draft(), observation, author))) !== null;
  }

  /** 만든 입력 그대로 올린다(개선 재측정 기록). */
  async create(input: RoutingFindingInput): Promise<RoutingFinding | null> {
    try {
      const created = await this.ctx.api.createFinding(input);
      this.mutate((s) => {
        s.items = sortFindings([created, ...s.items]);
        s.writeFailed = false;
      });
      return created;
    } catch {
      this.mutate((s) => void (s.writeFailed = true));
      return null;
    }
  }

  async setStatus(id: number, status: FindingStatus): Promise<void> {
    try {
      const saved = await this.ctx.api.updateFinding(id, { status });
      this.mutate((s) => {
        s.items = sortFindings(s.items.map((item) => (item.id === id ? saved : item)));
        s.writeFailed = false;
      });
    } catch {
      this.mutate((s) => void (s.writeFailed = true));
    }
  }

  async remove(id: number): Promise<void> {
    try {
      await this.ctx.api.deleteFinding(id);
      this.mutate((s) => {
        s.items = s.items.filter((item) => item.id !== id);
        s.writeFailed = false;
      });
    } catch {
      this.mutate((s) => void (s.writeFailed = true));
    }
  }
}
