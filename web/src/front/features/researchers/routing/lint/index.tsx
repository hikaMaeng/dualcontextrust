import type { Texts } from "../../../../i18n";
import { useModel } from "../kit/use-model";
import { Section } from "../section/index";
import type { RoutingStore } from "../store/index";
import { lintDetail, lintText } from "./model";
import { RSC } from "./resource";

/** 정적 검사(저장 때 경고, 차단 없음). 임베딩 자동 재계산과 같은 때 다시 받는다. */
export function LintSection({ store, t }: { store: RoutingStore; t: Texts }) {
  const lint = useModel(store.live).value.lint;
  return (
    <Section name="lint" title={t[RSC.RESEARCHERS_ROUTING_LINT_HEADING_TEXT]} hint={t[RSC.RESEARCHERS_ROUTING_LINT_HINT_MESSAGE]}>
      {lint && lint.warnings.length === 0 && <p role="status" data-testid="routing-lint-clean" className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_LINT_CLEAN_STATUS]}</p>}
      {lint && lint.warnings.length > 0 && (
        <ul aria-label={t[RSC.RESEARCHERS_ROUTING_LINT_HEADING_TEXT]} data-testid="routing-lint-warnings" className="grid gap-1 text-sm">
          {lint.warnings.map((warning, index) => {
            const detail = lintDetail(warning);
            return (
              <li key={`${warning.code}-${index}`} data-code={warning.code} className="text-danger">
                {t[lintText[warning.code]]}{detail && <span className="ms-1 text-muted">({detail})</span>}
              </li>
            );
          })}
        </ul>
      )}
    </Section>
  );
}
