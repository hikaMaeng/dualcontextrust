import type { DataProfile, DraftSuggestion, NeighborComparison } from "dualcontext_domain/common";
import { SliceModel } from "../kit/slice";
import type { Status, StoreContext } from "../store/context";

export type DraftState = {
  profile: DataProfile | null;
  profileStatus: Status;
  neighbors: NeighborComparison | null;
  neighborsStatus: Status;
  suggestions: DraftSuggestion[];
  suggestStatus: Status;
  /** 받아들인 제안의 순번(화면에 「반영됨」 표시). 새 제안을 받으면 비운다. */
  applied: number[];
};

/** 1단계 초안: 데이터 프로필 · 이웃 대조 · 설명/키워드 제안. 제안은 작성자가 받아들여야 폼에 반영된다. */
export class DraftModel extends SliceModel<DraftState> {
  constructor(private readonly ctx: StoreContext) {
    super({ profile: null, profileStatus: "idle", neighbors: null, neighborsStatus: "idle", suggestions: [], suggestStatus: "idle", applied: [] });
  }

  async loadProfile(): Promise<void> {
    this.mutate((s) => void (s.profileStatus = "running"));
    try {
      const profile = await this.ctx.api.profile(this.ctx.draft());
      this.mutate((s) => {
        s.profile = profile;
        s.profileStatus = "done";
      });
    } catch {
      this.mutate((s) => void (s.profileStatus = "failed"));
    }
  }

  async loadNeighbors(): Promise<void> {
    this.mutate((s) => void (s.neighborsStatus = "running"));
    try {
      const neighbors = await this.ctx.api.neighbors(this.ctx.draft());
      this.mutate((s) => {
        s.neighbors = neighbors;
        s.neighborsStatus = "done";
      });
    } catch {
      this.mutate((s) => void (s.neighborsStatus = "failed"));
    }
  }

  /** 설명 · 키워드 초안을 받는다. 프로필을 먼저 받았으면 함께 보낸다(서버가 다시 뽑지 않게). */
  async suggest(): Promise<void> {
    this.mutate((s) => void (s.suggestStatus = "running"));
    try {
      const { drafts } = await this.ctx.api.suggest({ mode: "draft", draft: this.ctx.draft(), ...(this.value.profile ? { profile: this.value.profile } : {}) });
      this.mutate((s) => {
        s.suggestions = drafts;
        s.applied = [];
        s.suggestStatus = "done";
      });
    } catch {
      this.mutate((s) => void (s.suggestStatus = "failed"));
    }
  }

  markApplied(index: number): void {
    if (!this.value.applied.includes(index)) this.mutate((s) => void s.applied.push(index));
  }
}
