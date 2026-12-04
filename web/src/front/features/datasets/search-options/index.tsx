import { Field } from "../../../components/layout";
import { Input, Select } from "../../../components/ui/input";
import type { Texts } from "../../../i18n";
import { searchOptionDefaults, searchOptionProblems, type IdentifierSearchMode, type SearchOptionProblem, type SearchOptionsForm } from "./model";
import { RSC } from "./resource";

const problemKeys: Record<SearchOptionProblem, RSC> = {
  "per-doc-invalid": RSC.DATASETS_SEARCH_OPTIONS_PERDOC_INVALID_ALERT,
  "min-score-invalid": RSC.DATASETS_SEARCH_OPTIONS_MINSCORE_INVALID_ALERT
};

/**
 * 데이터셋 조사원의 검색 옵션: 문서당 청크 수 · 관련도 기준(시험 검색 점수를 보고 정함) · 식별자 검색(자동/켬/끔).
 * 빈 값은 서버 기본값이다(자리표시에 보인다). 옛 테이블 조사원에는 보이지 않는다(그 값은 폼 모델이 그대로 보존).
 */
export function DatasetSearchOptions({ value, onChange, t }: { value: SearchOptionsForm; onChange: (value: SearchOptionsForm) => void; t: Texts }) {
  const problems = searchOptionProblems(value);
  return (
    <fieldset data-testid="researcher-dataset-search" className="grid gap-3 rounded-md border border-line p-3">
      <legend className="px-1 text-sm text-muted">{t[RSC.DATASETS_SEARCH_OPTIONS_LEGEND_LABEL]}</legend>
      <div className="grid gap-3 sm:grid-cols-3">
        <div className="grid content-start gap-1">
          <Field label={t[RSC.DATASETS_SEARCH_OPTIONS_PERDOC_LABEL]}>
            <Input
              type="number"
              min={1}
              max={20}
              step={1}
              data-testid="researcher-dataset-perdoc"
              placeholder={String(searchOptionDefaults.perDoc)}
              aria-invalid={problems.includes("per-doc-invalid") || undefined}
              value={value.perDoc}
              onChange={(event) => onChange({ ...value, perDoc: event.target.value })}
            />
          </Field>
          <p className="text-xs text-muted">{t[RSC.DATASETS_SEARCH_OPTIONS_PERDOC_HINT_MESSAGE]}</p>
        </div>
        <div className="grid content-start gap-1">
          <Field label={t[RSC.DATASETS_SEARCH_OPTIONS_MINSCORE_LABEL]}>
            <Input
              type="number"
              min={0}
              max={1}
              step={0.01}
              data-testid="researcher-dataset-minscore"
              placeholder={String(searchOptionDefaults.minScore)}
              aria-invalid={problems.includes("min-score-invalid") || undefined}
              value={value.minScore}
              onChange={(event) => onChange({ ...value, minScore: event.target.value })}
            />
          </Field>
          <p className="text-xs text-muted">{t[RSC.DATASETS_SEARCH_OPTIONS_MINSCORE_HINT_MESSAGE]}</p>
        </div>
        <div className="grid content-start gap-1">
          <Field label={t[RSC.DATASETS_SEARCH_OPTIONS_IDENTIFIER_LABEL]}>
            <Select
              data-testid="researcher-dataset-identifier"
              value={value.identifierSearch}
              onChange={(event) => onChange({ ...value, identifierSearch: event.target.value as IdentifierSearchMode })}
            >
              <option value="auto">{t[RSC.DATASETS_SEARCH_OPTIONS_IDENTIFIER_AUTO_TEXT]}</option>
              <option value="on">{t[RSC.DATASETS_SEARCH_OPTIONS_IDENTIFIER_ON_TEXT]}</option>
              <option value="off">{t[RSC.DATASETS_SEARCH_OPTIONS_IDENTIFIER_OFF_TEXT]}</option>
            </Select>
          </Field>
          <p className="text-xs text-muted">{t[RSC.DATASETS_SEARCH_OPTIONS_IDENTIFIER_HINT_MESSAGE]}</p>
        </div>
      </div>
      {problems.length > 0 && (
        <ul className="grid gap-1 text-sm text-danger">
          {problems.map((problem) => <li key={problem} role="alert">{t[problemKeys[problem]]}</li>)}
        </ul>
      )}
    </fieldset>
  );
}
