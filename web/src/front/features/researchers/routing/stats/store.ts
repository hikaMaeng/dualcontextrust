import type { ResearcherOperationalStats } from "dualcontext_domain/common";
import { SliceModel } from "../kit/slice";
import type { Status, StoreContext } from "../store/context";

/** 운영 통계가 보는 최근 실행 수(서버 기본과 같다). */
export const statsWindowRuns = 200;

export type StatsState = { stats: ResearcherOperationalStats | null; status: Status };

/** 5단계 운영 피드백: 최근 실행에서 선택 수, 자료 0 비율, 기준값 근처 탈락 질의. 저장된 조사원만. */
export class StatsModel extends SliceModel<StatsState> {
  constructor(private readonly ctx: StoreContext) {
    super({ stats: null, status: "idle" });
  }

  async load(): Promise<void> {
    const id = this.ctx.draft().id;
    if (id === null) return;
    this.mutate((s) => void (s.status = "running"));
    try {
      const stats = await this.ctx.api.stats(id, statsWindowRuns);
      this.mutate((s) => {
        s.stats = stats;
        s.status = "done";
      });
    } catch {
      this.mutate((s) => void (s.status = "failed"));
    }
  }
}
