import { memo } from "react";
import { Card, CardContent, CardHeader, CardTitle } from "../../../components/ui/card";
import type { Texts } from "../../../i18n";
import type { GroupRow, Reload, RouterRow } from "../model/index";
import { GroupRowEditor } from "./row/index";
import { RSC } from "./resource";

type Props = { groups: GroupRow[]; routers: RouterRow[]; t: Texts; onChanged: Reload };

/**
 * 조사원 그룹 관리: 그룹마다 라우터 인스턴스 하나를 할당한다. 조사원은 정확히 한 그룹에 속하고(조사원 화면에서 고른다),
 * 그룹의 라우터가 그 그룹 조사원들 안에서만 고른다. 1번(전역)은 기본 그룹이다.
 */
export const GroupsEditor = memo(function GroupsEditor({ groups, routers, t, onChanged }: Props) {
  return (
    <Card role="group" aria-labelledby="groups-heading">
      <CardHeader><CardTitle id="groups-heading">{t[RSC.ROUTER_GROUPS_HEADING_TEXT]}</CardTitle></CardHeader>
      <CardContent className="grid gap-3">
        <p className="max-w-3xl text-sm text-muted">{t[RSC.ROUTER_GROUPS_HINT_MESSAGE]}</p>
        <ul aria-label={t[RSC.ROUTER_GROUPS_LIST_LABEL]} className="grid gap-2">
          {groups.map((group) => (
            <li key={group.id}><GroupRowEditor key={`${group.id}-${group.name}-${group.routerId}`} group={group} routers={routers} t={t} onChanged={onChanged} /></li>
          ))}
        </ul>
        <h3 className="text-sm font-semibold">{t[RSC.ROUTER_GROUPS_NEW_HEADING_TEXT]}</h3>
        <GroupRowEditor group={null} routers={routers} t={t} onChanged={onChanged} />
      </CardContent>
    </Card>
  );
});
