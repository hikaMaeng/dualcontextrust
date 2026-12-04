import { useState } from "react";
import { Button } from "../../components/ui/button";
import type { Texts } from "../../i18n";
import { RunComposition } from "./composition";
import { RSC as COMPOSITION } from "./composition/resource";
import { RunList } from "./list";
import { initialQuery, type ListQuery } from "./query";
import { RSC } from "./resource";
import { compositionHash } from "./route";
import { useRunsRoute } from "./route/use-runs-route";
import { NodeScreen } from "./view/node-screen";
import { RunView } from "./view";

/**
 * 실행 로그. 목록(`#runs`) · 뷰(`#runs/<id>`) · 노드 하나만 보는 화면(`#runs/<id>/node/<키>`) · 토큰 구성(`#runs/composition`)은 분리된 화면이고 해시로 오가므로 브라우저 뒤로가기가 동작한다.
 * 목록 조회 조건(필터 · 검색 · 쪽)은 이 컴포넌트가 들고 있어, 뷰에서 「목록으로」 돌아와도 직전 상태 그대로다.
 */
export function RunsView({ t }: { t: Texts }) {
  const route = useRunsRoute();
  const [query, setQuery] = useState<ListQuery>(initialQuery);

  return (
    <section aria-labelledby="page-title" className="grid gap-4">
      <h1 id="page-title" className="text-2xl font-semibold">{t[RSC.RUNS_TITLE_TEXT]}</h1>
      {route.kind === "node" ? (
        <NodeScreen key={`${route.id}:${route.key}`} id={route.id} nodeKey={route.key} t={t} />
      ) : route.kind === "view" ? (
        <RunView key={route.id} id={route.id} t={t} />
      ) : route.kind === "composition" ? (
        <RunComposition a={route.a} b={route.b} t={t} />
      ) : (
        <>
          <div className="flex justify-end">
            <Button asChild variant="outline" size="sm">
              <a href={compositionHash()} data-testid="runs-composition-open">{t[COMPOSITION.RUNS_COMPOSITION_OPEN_BUTTON]}</a>
            </Button>
          </div>
          <RunList query={query} onQuery={setQuery} t={t} />
        </>
      )}
    </section>
  );
}
