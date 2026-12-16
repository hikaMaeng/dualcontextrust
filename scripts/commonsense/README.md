# 온프레미스 일반 상식

[프로젝트 관리 화면](http://127.0.0.1:18083/projects/commonsense-ko/)에서 조사원과 자료를 확인한다. MCP 주소는 `http://127.0.0.1:18083/api/projects/commonsense-ko/mcp`다. 인증에는 인스턴스의 `DC_HTTP_API_KEY`를 Bearer 키로 쓴다. 기존 프로젝트에 연결한 클라이언트는 이 주소를 별도 도구로 등록해야 일반 상식을 함께 조회할 수 있다.

`augment_context`에 한국어 질문을 보내면 서버가 인용문을 돌려준다. 출처 주소는 응답의 `structuredContent.citations[].origin`에 있다. 예컨대 “2027년 한국 최저임금은 시간당 얼마야?”처럼 대상과 시점을 함께 적으면 다른 해의 수치와 구별하기 쉽다. 답변을 작성하는 모델에는 다음 지침을 권한다.

> 사내 규정과 현장 수치는 사내 자료에서 찾는다. 일반 상식은 별도로 조회한다. 통계에는 지역과 관측 연도를 붙이고, 제도는 적용 기간을 확인한다. 오늘의 날씨, 실시간 시세나 자료에 없는 사내 상황은 확인할 수 없다고 답한다. 인용문이 비어 있거나 서로 충돌하면 추측하지 않는다.

## 2026년 12월 15일 수집본

| 자료 | 항목 | 쓰임 |
| --- | ---: | --- |
| 한국어 위키백과 26개 분야 | 1,766 | 과학, 제조, 전기, 정보기술, 인체, 생활, 경제, 법, 역사, 지리, 언어, 문화 등 |
| 세계은행 세계개발지표(WDI) | 765 | 한국을 포함한 69개국과 세계 전체의 인구, 경제, 환경 등 11개 지표 |
| 기관 발표 | 10 | 최저임금, 기준금리, 출생, 수출입, 연휴, 인터넷 보급, 기후, 전력 수요, 국제기구 |
| 자체 작성 사례 | 40 | 불량률, 수율, 단위 환산, 전력량, 결로 등 |
| 합계 | 2,581 | 배포본의 `manifest.json`에서 파일별 건수와 SHA-256 확인 |

각 데이터셋에 조사원 한 명을 배정했다. 통합 원문 조사원까지 모두 30명이다. 분야별 그룹은 표제어와 일상 표현을 대조해 한 질문당 최대 세 명을 고른다. 국가 통계, 공식 발표, 생활 응용 그룹도 각각 따로 판단한다. 분야별 키워드가 맞지 않으면 통합 원문 조사원이 한국어 전문 색인을 조회한다. 이 색인은 같은 자료에서 만들었으므로 항목 수에 다시 더하지 않는다.

분야별 조사원은 저장된 원문에서 벡터 유사도와 BM25를 함께 쓴다. 웹 검색과 크롤링은 꺼져 있다. 현재 설정에서 질문 임베딩은 `embeddinggemma2:mp` 768차원, 인용 검증은 `qwen4-35b`가 맡는다. 둘 다 컨테이너에서 `http://host.docker.internal:18180/v1`로 요청한다. 현장에서는 이 주소의 게이트웨이와 추론 서버도 내부망에서 동작해야 한다. 모델 장애 시 전문 검색 전용 구성으로 자동 전환하지 않는다.

## 자료를 해석하는 기준

[표제어 목록](topics.txt)에서 분야와 검색 표현을 골랐다. [한국어 위키백과](https://ko.wikipedia.org/) 기여자의 글에서 도입부를 발췌했다. 동음이의어 목록, 수식이 깨진 항목과 미완성 문장을 걸러내고 공백을 정리했다. 개별 문서의 고정 판본 링크와 [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) 표기를 남겼다. 재배포할 때도 출처, 변경 사실과 라이선스 표기를 유지한다. [위키미디어 이용 약관](https://foundation.wikimedia.org/wiki/Policy:Terms_of_Use/en#7._Licensing_of_Content)을 참고한다. 백과 내용은 전수 검증하지 않았다. 건강과 법률 항목은 용어를 이해할 때 참고하고 개인별 판단에는 쓰지 않는다.

[세계은행 WDI](https://databank.worldbank.org/source/world-development-indicators)의 지표별 관측값을 최근 6개 연도 범위에서 최대 세 개씩 뽑았다. 지표명과 국가명을 번역하고 수치를 반올림했다. 원자료 기관은 각 항목의 지표 링크에 나온다. [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)과 [세계은행 데이터 이용 조건](https://www.worldbank.org/en/about/legal/terms-of-use-for-datasets)을 참고한다. 공개값이 없는 국가·지표 조합은 제외했다. [기관 발표 요약](current.tsv)은 기준일을 확인한 수치만 담았다. [계산 예제](practice.tsv)의 가상 단가와 환율은 실제 시세로 쓰지 않는다.

## 폐쇄망에서 설치

이미 설치한 프로젝트에는 아래 생성 명령을 실행하지 않는다. 설치 도구는 로컬 Docker 운영 권한으로 카탈로그에 새 프로젝트를 요청하고 새 프로젝트 DB에 업로드 자료와 빌드 작업을 등록한다. 서비스의 기본 워커가 색인을 만든다. 이 도구는 DualContext Rust `6d28143`의 DB 구조를 기준으로 작성했다. 다른 서버에 옮길 때는 먼저 버전과 프로젝트 ID를 확인한다.

압축을 푼 폴더 안에서 Python 3.10 이상으로 실행한다. 자료 확인과 설치에는 Python 표준 라이브러리와 Docker CLI만 필요하다. 설치 전에 파일별 해시를 대조한다. 기본 컨테이너 이름이 다르면 설치 명령에 `--container 이름`을 덧붙인다. 이 검사는 신뢰한 배포본에서 파일이 바뀌었는지 확인하는 용도다.

```powershell
python snapshot.py data
python install.py create data
python install.py status data
```

29건이 모두 `ready`이고 마지막 열이 `True`이면 다음 명령으로 조사원 설정과 한국어 인용 지침을 적용한다. 생성 도중 연결이 끊겼다면 `stage`로 등록하지 못한 파일을 이어서 올린다. 이미 등록된 파일과 내용이 다르거나 조사원을 발행한 프로젝트에는 덮어쓰지 않는다.

```powershell
python install.py publish data
python install.py policy data --graph graph.json
python probe.py --report smoke.json
```

시험 도구와 온라인 수집 도구는 Python `requests`가 필요하다. 시험 도구는 환경 변수 `DC_HTTP_API_KEY`를 읽고 저장소에서 실행할 때는 루트의 `.env`도 확인한다. `probe.py`는 인용문에 기대한 표현이 들어 있는지와 출처 유무를 확인한다. 최종 답변의 정확도는 따로 평가해야 한다.

### 모델 서버 없이 검색할 때

내부 추론 서버가 없는 현장에서는 별도의 빈 프로젝트에 다음 구성을 설치한다. 이 구성은 한국어 전문 검색과 원문 인용만 쓴다. 백과는 첫 문장만 색인한다. “광합성”, “대한민국 총인구”처럼 명사와 지표명을 중심으로 검색한다. 자연어 질문에서는 무관한 문장도 섞일 수 있다.

```powershell
python install.py standalone data --project commonsense-ko-lexical
python probe.py --project commonsense-ko-lexical --literal
```

## 갱신 절차

외부망에서 새 폴더를 만든다. 기존 폴더를 재사용하면 수집기가 이미 내려받은 분야를 건너뛴다. 매월 통계와 기관 발표를 확인하고 분기마다 표제어와 백과 판본을 점검하는 주기를 권한다. 금리 결정이나 제도 변경일에는 관련 항목을 먼저 검토한다. 자동 갱신 작업은 등록하지 않았다.

1. `topics.txt`의 표제어와 `indicators.py`의 대상 국가 및 지표를 검토한다.
2. `current.tsv`의 기관 원문과 날짜를 확인한다. 시점이 바뀌면 `examples.py`의 확인일도 맞춘다. 이전 발표를 새 날짜로만 바꾸면 안 된다.
3. 다음 명령으로 새 자료를 만든 뒤 이전 판본과 건수, 출처, 누락과 잘못된 동음이의어를 대조한다.

```powershell
python collect.py next/data
python indicators.py next/data
python examples.py next/data
python snapshot.py next/data --write
```

새 판본은 `--project commonsense-ko-202701`처럼 별도 ID로 설치한다. 모든 명령에 같은 ID를 사용한다. 그래프는 대상 프로젝트 ID에 묶여 있다. 다른 ID에는 저장소 루트에서 다음과 같이 다시 컴파일하고 결과물을 폐쇄망으로 옮긴 뒤 `policy` 명령의 `--graph`로 지정한다.

```powershell
cargo build --locked --offline --example commonsense_graph
python -c "from pathlib import Path; import subprocess; Path('new-graph.json').write_bytes(subprocess.check_output(['target/debug/examples/commonsense_graph.exe','commonsense-ko-202701']))"
```

새 판본에서 시점이 지난 시험 문항도 갱신한다. MCP 응답과 출처를 확인한 뒤 클라이언트 주소를 바꾼다. 문제가 생기면 이전 프로젝트 주소로 되돌린다.
## 2026년 12월 15일 로컬 시험

배포 파일의 `tests/hybrid.json`과 `tests/lexical.json`에 질문별 응답 시간, 원문 제목과 출처가 있다. 서버는 기존 컨테이너 한 개를 유지했다. 외부망을 물리적으로 차단하지는 않았다. 시험 실행 기록에서 모델 호출 대상은 호스트의 18180번 포트 한 곳이었다.

| 시험 | 결과 | 서버 응답 시간 |
| --- | --- | --- |
| 조사원과 인용 검증, 동시 요청 2개 | 12문항 통과. 11문항에서 기대한 표현과 출처를 확인했고 실시간 현장 기온은 근거 없음으로 처리 | 34~59초, 중앙값 38.5초 |
| 조사원 발행 전 전문 검색, 순차 호출 | 5문항 모두 기대한 근거 포함. 다른 항목이 함께 나오기도 함 | 7~14초, 중앙값 8초 |

첫 시험에서 전문 검색은 광합성의 정의를 놓쳤다. 백과의 첫 문장만 보조 색인에 넣고 항목 번호를 네 자리로 맞춘 뒤 다시 시험했다. 조사원 시험에서는 동시 요청 3개 중 임베딩 요청 한 건이 시간 제한을 넘겼다. 원문에서 조사를 뺀 값을 후속 검색어로 지정해 검증에 실패한 사례도 있었다. 한국어 인용 지침을 적용하고 동시 요청을 2개로 줄인 결과가 위 표다. 동시 요청 3개 이상의 안정성과 전체 분야의 답변 정확도는 확인하지 않았다.
