import type { NeighborComparison } from "dualcontext_domain/common";
import type { Texts } from "../../../../../i18n";
import { RSC } from "../resource";

/** 이웃 대조: 같은 그룹에서 설명 임베딩이 가까운 조사원, 겹치는 주제와 그 조사원만의 주제, 이 조사원만의 주제. */
export function NeighborsView({ neighbors, t }: { neighbors: NeighborComparison; t: Texts }) {
  return (
    <div role="group" aria-label={t[RSC.RESEARCHERS_ROUTING_DRAFT_NEIGHBORS_LABEL]} data-testid="routing-draft-neighbors" className="grid gap-2 rounded-md border border-line p-2 text-sm">
      {neighbors.neighbors.length === 0 ? (
        <p className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_NONEIGHBORS_MESSAGE]}</p>
      ) : (
        <ul aria-label={t[RSC.RESEARCHERS_ROUTING_DRAFT_NEIGHBORS_LABEL]} className="grid gap-2">
          {neighbors.neighbors.map((neighbor) => (
            <li key={neighbor.id} data-testid="routing-draft-neighbor" data-similarity={neighbor.similarity} className="grid gap-0.5">
              <span className="font-semibold">{neighbor.name} <span className="font-mono font-normal text-muted">{neighbor.similarity.toFixed(3)}</span></span>
              {neighbor.shared.length > 0 && <span><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_SHARED_LABEL]}: </span>{neighbor.shared.join(", ")}</span>}
              {neighbor.onlyNeighbor.length > 0 && <span><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_ONLYNEIGHBOR_LABEL]}: </span>{neighbor.onlyNeighbor.join(", ")}</span>}
            </li>
          ))}
        </ul>
      )}
      {neighbors.unique.length > 0 && <p><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_UNIQUE_LABEL]}: </span>{neighbors.unique.join(", ")}</p>}
    </div>
  );
}
