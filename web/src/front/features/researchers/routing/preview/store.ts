import type { DraftPreview } from "../api/index";
import { SliceModel } from "../kit/slice";
import type { Status, StoreContext } from "../store/context";

export type PreviewState = { query: string; result: DraftPreview | null; status: Status };

/** 단일 질의 미리보기: 저장하지 않은 초안을 후보에 넣고 실제 라우팅을 한 번 돌린다(POST /router/preview 의 draft). 결과는 마지막 한 번만 둔다. */
export class PreviewModel extends SliceModel<PreviewState> {
  constructor(private readonly ctx: StoreContext) {
    super({ query: "", result: null, status: "idle" });
  }

  setQuery(query: string): void {
    this.mutate((s) => void (s.query = query));
  }

  async run(): Promise<void> {
    const query = this.value.query.trim();
    if (query === "") return;
    this.mutate((s) => void (s.status = "running"));
    try {
      const result = await this.ctx.api.preview(query, this.ctx.draft());
      this.mutate((s) => {
        s.result = result;
        s.status = "done";
      });
    } catch {
      this.mutate((s) => void (s.status = "failed"));
    }
  }
}
