import type { ReactNode } from "react";
import type { Evidence, RoutingExpectation, RoutingQueryKind, RoutingQueryPurpose } from "dualcontext_domain/common";
import type { Texts } from "../../../../i18n";
import type { Status } from "../store/context";
import { RSC } from "../resource";

/** 카드 안의 한 절: 접근성 이름은 제목(h3)이 준다. name 은 시험 훅(data-testid="routing-<name>")과 제목 id 를 만든다. */
export function Section({ name, title, hint, children }: { name: string; title: string; hint?: string; children: ReactNode }) {
  const headingId = `routing-${name}-heading`;
  return (
    <section aria-labelledby={headingId} data-testid={`routing-${name}`} className="grid gap-2 border-t border-line pt-3">
      <h3 id={headingId} className="text-sm font-semibold">{title}</h3>
      {hint && <p className="max-w-3xl text-sm text-muted">{hint}</p>}
      {children}
    </section>
  );
}

/** 비동기 작업 상태 한 줄(진행 중 · 실패만 보인다). */
export function StatusLine({ status, testId, t }: { status: Status; testId: string; t: Texts }) {
  if (status === "running") return <p role="status" data-testid={`${testId}-running`} className="text-sm text-muted">{t[RSC.RESEARCHERS_ROUTING_RUNNING_STATUS]}</p>;
  if (status === "failed") return <p role="alert" data-testid={`${testId}-failed`} className="text-sm text-danger">{t[RSC.RESEARCHERS_ROUTING_FAILED_ALERT]}</p>;
  return null;
}

export const expectText: Record<RoutingExpectation, RSC> = { select: RSC.RESEARCHERS_ROUTING_EXPECT_SELECT_TEXT, avoid: RSC.RESEARCHERS_ROUTING_EXPECT_AVOID_TEXT };
export const purposeText: Record<RoutingQueryPurpose, RSC> = { tune: RSC.RESEARCHERS_ROUTING_PURPOSE_TUNE_TEXT, verify: RSC.RESEARCHERS_ROUTING_PURPOSE_VERIFY_TEXT };
export const kindText: Record<RoutingQueryKind, RSC> = {
  positive: RSC.RESEARCHERS_ROUTING_KIND_POSITIVE_TEXT,
  neighbor: RSC.RESEARCHERS_ROUTING_KIND_NEIGHBOR_TEXT,
  unrelated: RSC.RESEARCHERS_ROUTING_KIND_UNRELATED_TEXT,
  real: RSC.RESEARCHERS_ROUTING_KIND_REAL_TEXT,
  imported: RSC.RESEARCHERS_ROUTING_KIND_IMPORTED_TEXT,
  manual: RSC.RESEARCHERS_ROUTING_KIND_MANUAL_TEXT,
  log: RSC.RESEARCHERS_ROUTING_KIND_LOG_TEXT
};
const evidenceText: Record<Evidence["kind"], RSC> = {
  chunk: RSC.RESEARCHERS_ROUTING_EVIDENCE_CHUNK_TEXT,
  title: RSC.RESEARCHERS_ROUTING_EVIDENCE_TITLE_TEXT,
  symbol: RSC.RESEARCHERS_ROUTING_EVIDENCE_SYMBOL_TEXT,
  readme: RSC.RESEARCHERS_ROUTING_EVIDENCE_README_TEXT,
  finding: RSC.RESEARCHERS_ROUTING_EVIDENCE_FINDING_TEXT,
  run: RSC.RESEARCHERS_ROUTING_EVIDENCE_RUN_TEXT
};

/** 근거 목록(접어 둔다). 제안 · 생성 질의 · 프로필 항목이 어디서 왔는지 보인다. */
export function EvidenceList({ evidence, testId, t }: { evidence: Evidence[]; testId: string; t: Texts }) {
  if (evidence.length === 0) return null;
  return (
    <details data-testid={testId} className="text-sm">
      <summary className="cursor-pointer text-muted">{t[RSC.RESEARCHERS_ROUTING_EVIDENCE_LABEL]} ({evidence.length})</summary>
      <ul aria-label={t[RSC.RESEARCHERS_ROUTING_EVIDENCE_LABEL]} className="mt-1 grid gap-1">
        {evidence.map((entry, index) => (
          <li key={`${entry.kind}-${entry.ref}-${index}`} data-kind={entry.kind} className="grid gap-0.5">
            <span className="text-muted">{t[evidenceText[entry.kind]]} · <span className="font-mono">{entry.ref}</span></span>
            {entry.excerpt && <q className="text-fg">{entry.excerpt}</q>}
          </li>
        ))}
      </ul>
    </details>
  );
}
