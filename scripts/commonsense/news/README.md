# 시사와 산업 동향 · 2026년 12월 16일판

[프로젝트 화면](http://127.0.0.1:18083/projects/commonsense-ko-news261216/)에서 조사원을 확인한다. 시사 질문을 맡길 클라이언트에는 `http://127.0.0.1:18083/api/projects/commonsense-ko-news261216/mcp`를 등록한다. 인증에는 내부 서버가 발급한 Bearer 키가 필요하다. 기존 `commonsense-ko`와 사내 프로젝트의 연결은 그대로 유지한다. 새 주소로 보낸 질문에만 이번 자료가 쓰인다.

`augment_context`에 “12월 발표에서 당진과 울산 AI 데이터센터가 각각 풀어야 할 문제는 뭐야?”처럼 묻는다. 답변 모델은 `structuredContent.citations`에서 본문과 출처(`origin`)를 함께 읽는다. 이 예에서 당진의 산단 입주 조건과 울산의 전력계통영향평가가 모두 나오는지 살핀다. 발표에서 제시한 목표일과 실제 승인일을 구별한다. 자료에 없는 실시간 값이나 후속 결정은 확인할 수 없다고 답한다.

## 무엇을 담았나

| 자료 | 범위 | 색인 항목 |
| --- | --- | ---: |
| 국내 정책 기사 | 10월 215건, 11월 223건, 12월 1~16일 136건 | 1,781 |
| 국제 사건 | 10월 1일~12월 15일 영문 사건 요약과 관련 보도 링크 459개 | 366 |
| 쟁점별 비교 | 사업 단계, 목표와 실적, 예외 조건, 기관별 전망, 실적 공시 | 28 |
| 시장 시계열 | 환율 네 종류 216개 관측값과 유가 두 종류 97개 관측값을 월별로 묶고 비교 | 24 |
| 합계 | 전문 검색에도 같은 자료를 사용 | 2,199 |

국내 분야 11개를 12월과 10~11월로 나누고 해외 분야 4개, 시장 시계열, 쟁점별 비교에 조사원을 한 명씩 배정했다. 통합 원문 검색을 포함한 조사원 29명이 다섯 그룹으로 나뉜다. 검색은 저장한 자료만 사용한다. 제목과 본문에는 상대적인 날짜 표현이 남아 있으므로 발행일을 기준으로 읽는다.

- 국내 기사는 [대한민국 정책브리핑](https://www.korea.kr/news/policyNewsList.do)의 공공누리 제1유형 표시를 기사마다 확인하고 본문을 발췌했다. 기관명과 원문 링크를 보존했다. 정부 발표 비중이 높아 현장 반응이나 독립적인 검증을 대표하지 않는다.
- 해외 연표는 [영어 위키백과 시사 포털](https://en.wikipedia.org/wiki/Portal:Current_events) 기여자의 글을 발췌하고 분야와 일부 한국어 검색어를 붙였다. 각 항목의 고정 판본 링크, 변경 표시와 [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)을 유지한다. 날짜는 사건일이다. `reports`는 연표가 인용한 보도 링크다. 링크된 매체의 기사 전문은 포함하지 않았고 링크를 모두 대조하지도 않았다.
- 비교 자료는 기관 발표와 기업 공시를 읽고 정리했다. 근거 주소는 `url`과 `related`에 있다. [ECB](https://www.ecb.europa.eu/stats/eurofxref/eurofxref-hist-90d.xml) 유로 기준환율로 원화 교차환율을 계산했다. 환율은 12월 15일까지, 미국 EIA의 [브렌트유](https://www.eia.gov/dnav/pet/hist/rbrted.htm)와 [WTI](https://www.eia.gov/dnav/pet/hist/rwtcd.htm) 현물은 12월 8일까지다. 월평균은 관측일만 계산했다. 12월은 부분 집계다.

## 폐쇄망 반입

현재 서버에 이미 설치한 프로젝트는 재생성하지 않는다. 아래 절차는 같은 구조의 별도 서버에 설치할 때 쓴다. 운영 중인 DualContext Rust 서버의 프로젝트 DB와 레지스트리 구조를 확인한다. 설치 도구는 로컬 Docker 운영 권한으로 `dualcontextrust-app-1` 안의 PostgreSQL에 새 프로젝트와 색인 작업을 등록한다. 서버 버전이 달라지면 스키마 호환성을 먼저 점검한다.

1. 압축 파일의 SHA-256을 전달받은 값과 대조한다. 압축을 풀고 그 폴더에서 Python 3.10 이상으로 파일별 해시, 건수와 기준일을 확인한다.
2. 컨테이너에서 내부 모델 주소 `http://host.docker.internal:18180/v1`로 연결되는지 확인한다. 기본 구성은 `embeddinggemma2:mp` 768차원과 `qwen4-35b`를 쓴다. 내부 게이트웨이와 추론 서버의 외부 경로도 차단한다.
3. 프로젝트를 만들고 28개 빌드가 모두 `ready`이고 마지막 열이 `True`인지 확인한다. 등록 도중 끊기면 `create` 대신 `stage`로 이어서 등록한다.

```powershell
python scripts/commonsense/news/pack.py . verify
python scripts/commonsense/news/edition.py create .
python scripts/commonsense/news/edition.py status .
```

4. 조사원과 인용 정책을 발행하고 시험한다. 시험에만 Python `requests`와 환경 변수 `DC_HTTP_API_KEY`가 필요하다. `evaluation.json`은 이 판본의 로컬 시험 기록이다. 현장에서는 외부망 차단 상태에서 같은 문항과 내부 업무 질문을 시험하고 인용 근거와 최종 답변을 따로 채점한다.

```powershell
python scripts/commonsense/news/edition.py publish .
python scripts/commonsense/news/edition.py policy .
python scripts/commonsense/news/check_mcp.py local-results.json
```

모델 서버가 없는 경우에는 2~4단계를 생략하고 `python scripts/commonsense/news/edition.py standalone . --project commonsense-ko-text261216`으로 별도 전문 검색 프로젝트를 만든다. 이 구성에서는 날짜와 고유명사를 짧게 나열해 검색하고 인용문의 적합성을 직접 확인한다. 기본 구성에서 자동으로 전환되지는 않는다.

## 로컬 시험 결과

2026년 12월 16일에 동시 요청을 두 건으로 제한하고 MCP 질문 아홉 개를 보냈다. 여덟 문항에서 기대한 표현과 출처를 찾거나 실시간 현장 가격에 근거가 없음을 확인했다. 응답은 38.5~87.7초, 중앙값은 59.4초였다. 외부망을 물리적으로 차단한 상태나 별도 전문 검색 구성에서는 이번 판본을 시험하지 않았다.

“11월 취업자 수는 늘었는데 청년 고용률은 어떻게 변했나?”의 인용문에는 청년 고용률과 하락 폭이 있었지만 전체 취업자 증가 인원은 제목에만 나왔다. 본문만 검사하므로 미통과로 기록했다. 두 수치를 각각 물은 추가 시험에서는 본문에 모두 나왔다. `python scripts/commonsense/news/check_mcp.py followup.json --only 10`으로 재현한다. 이 시험은 자료 검색과 인용 범위를 점검한다. 최종 답변의 사실 정확도나 다른 질문의 성공률을 보장하지 않는다.

## 다음 판본 만들기

이 판본의 기준일은 고정돼 있다. 인터넷에 연결된 준비망에서 Python `requests`와 `lxml`을 설치한 뒤 원할 때마다 새 자료를 수집한다. 한 번에 최대 31일을 지정한다. 아래 명령은 12월 15~16일 자료를 새 폴더에 모으는 예다.

```powershell
python scripts/commonsense/news/updates.py review-1216 --start 2026-12-15 --end 2026-12-16
```

`candidates`에는 분야별 JSONL이, `review.json`에는 건수와 해시, 시장별 마지막 관측일이 남는다. 관측일이 비어 있으면 해당 기간에 확인된 값이 없다. 유가 발표와 해외 연표가 늦어질 수 있으므로 직전 2주를 겹쳐 수집한다. 국내 기사는 원문 주소와 단락, 해외 사건은 날짜와 본문, 시장 값은 동일 지표와 관측일을 대조해 정정과 중복을 구분한다. 수집 도구는 운영 DB에 접속하지 않는다.

검토한 자료로 새 판본을 만들 때는 `edition.py`의 프로젝트 ID·기준일·월 구분을 바꾸고 `briefs.py`에서 후속 발표와 정정 여부를 확인한다. 시험 문항과 `pack.py`의 기준 기간·기대 건수도 갱신한다. 이 작업은 자동화하지 않았다.

그래프는 프로젝트 ID에 묶인다. 서버 소스 트리에서 `cargo build --offline --locked --example news_graph`로 도구를 빌드한다. 새 ID를 인자로 실행해 표준 출력의 UTF-8 JSON을 새 판본의 `graph.json`으로 저장한다. 새 프로젝트의 출처, 날짜, 누락 응답을 확인한 뒤 연결 주소를 바꾼다. 이전 판본은 주소를 되돌려 다시 조회한다.
