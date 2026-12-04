import type { DataProfile } from "dualcontext_domain/common";
import type { Texts } from "../../../../../i18n";
import { EvidenceList } from "../../section/index";
import { percent } from "../model";
import { RSC } from "../resource";

const sourceText: Record<DataProfile["source"], RSC> = {
  chunks: RSC.RESEARCHERS_ROUTING_DRAFT_SOURCE_CHUNKS_TEXT,
  titles: RSC.RESEARCHERS_ROUTING_DRAFT_SOURCE_TITLES_TEXT,
  symbols: RSC.RESEARCHERS_ROUTING_DRAFT_SOURCE_SYMBOLS_TEXT,
  none: RSC.RESEARCHERS_ROUTING_DRAFT_SOURCE_NONE_TEXT
};

/** 데이터 프로필: 출처, 주제(근거), 대표 용어, 문서 제목, 언어, 시점 범위. 데이터가 없으면 건너뛴 이유. */
export function DataProfileView({ profile, t }: { profile: DataProfile; t: Texts }) {
  if (profile.skipped) {
    return (
      <p role="status" data-testid="routing-draft-profile-skipped" data-reason={profile.skipped} className="text-sm text-muted">
        {profile.skipped === "no-data" ? t[RSC.RESEARCHERS_ROUTING_DRAFT_SKIPPED_NODATA_MESSAGE] : t[RSC.RESEARCHERS_ROUTING_DRAFT_SKIPPED_UNSUPPORTED_MESSAGE]}
      </p>
    );
  }
  return (
    <div role="group" aria-label={t[RSC.RESEARCHERS_ROUTING_DRAFT_PROFILE_LABEL]} data-testid="routing-draft-profile" className="grid gap-2 rounded-md border border-line p-2 text-sm">
      <p><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_SOURCE_LABEL]}: </span>{t[sourceText[profile.source]]}</p>
      {profile.topics.length > 0 && (
        <div className="grid gap-1">
          <span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_TOPICS_LABEL]}</span>
          <ul aria-label={t[RSC.RESEARCHERS_ROUTING_DRAFT_TOPICS_LABEL]} className="grid gap-1">
            {profile.topics.map((topic) => (
              <li key={topic.label} data-testid="routing-draft-topic">
                {topic.label}
                <EvidenceList evidence={topic.evidence} testId="routing-draft-topic-evidence" t={t} />
              </li>
            ))}
          </ul>
        </div>
      )}
      {profile.terms.length > 0 && (
        <p><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_TERMS_LABEL]}: </span>{profile.terms.map((term) => `${term.term} (${term.count})`).join(", ")}</p>
      )}
      {profile.titles.length > 0 && (
        <details>
          <summary className="cursor-pointer text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_TITLES_LABEL]} ({profile.titles.length})</summary>
          <ul className="mt-1 grid gap-0.5">{profile.titles.map((title, index) => <li key={`${title}-${index}`}>{title}</li>)}</ul>
        </details>
      )}
      {profile.languages.length > 0 && (
        <p><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_LANGUAGES_LABEL]}: </span>{profile.languages.map((lang) => `${lang.code} ${percent(lang.share)}`).join(", ")}</p>
      )}
      {profile.period && <p><span className="text-muted">{t[RSC.RESEARCHERS_ROUTING_DRAFT_PERIOD_LABEL]}: </span><span className="font-mono">{profile.period.from} ~ {profile.period.to}</span></p>}
      <EvidenceList evidence={profile.samples} testId="routing-draft-profile-samples" t={t} />
    </div>
  );
}
