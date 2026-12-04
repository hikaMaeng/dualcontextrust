import type { GapCheck } from "dualcontext_domain/common";
import { Card, CardContent, CardHeader, CardTitle } from "../../../components/ui/card";
import type { Texts } from "../../../i18n";
import { RSC } from "./resource";

const choices: { value: GapCheck; text: RSC; hint: RSC }[] = [
  { value: "on", text: RSC.PLAN_GAP_ON_TEXT, hint: RSC.PLAN_GAP_ON_MESSAGE },
  { value: "shadow", text: RSC.PLAN_GAP_SHADOW_TEXT, hint: RSC.PLAN_GAP_SHADOW_MESSAGE },
  { value: "off", text: RSC.PLAN_GAP_OFF_TEXT, hint: RSC.PLAN_GAP_OFF_MESSAGE }
];

type Props = { value: GapCheck; t: Texts; onChange: (value: GapCheck) => void };

/** 빈틈 조사 3택(적용 · 기록만 · 끔). 계획 모드에서만 쓰인다. 라디오마다 한 줄 설명이 aria-describedby 로 붙는다. */
export function GapChoice({ value, t, onChange }: Props) {
  return (
    <Card>
      <CardHeader><CardTitle id="plan-gap-heading">{t[RSC.PLAN_GAP_HEADING_TEXT]}</CardTitle></CardHeader>
      <CardContent className="grid gap-2">
        <p className="max-w-3xl text-sm text-muted">{t[RSC.PLAN_GAP_HINT_MESSAGE]}</p>
        <fieldset className="grid gap-2" aria-labelledby="plan-gap-heading" data-testid="plan-gap">
          {choices.map((choice) => (
            <label key={choice.value} className="flex items-start gap-2 rounded-md border border-line p-3 text-sm">
              <input
                type="radio"
                name="plan-gap"
                value={choice.value}
                checked={value === choice.value}
                onChange={() => onChange(choice.value)}
                aria-describedby={`plan-gap-${choice.value}-hint`}
                data-testid={`plan-gap-${choice.value}`}
                className="mt-1 accent-[var(--color-accent)]"
              />
              <span className="grid gap-0.5">
                <span className="font-medium text-fg">{t[choice.text]}</span>
                <span id={`plan-gap-${choice.value}-hint`} className="text-muted">{t[choice.hint]}</span>
              </span>
            </label>
          ))}
        </fieldset>
      </CardContent>
    </Card>
  );
}
