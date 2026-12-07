# DualContext Rust

DualContext는 프로젝트의 자료를 조사하고, 질문에 참고할 컨텍스트를 만든다. 라우터가 조사원을 고르면 조사원이 출처에서 자료를 수집한다. 연결된 프로시저가 자료의 분석 순서와 기준을 제공하고, 라이터가 자료와 분석 관점을 하나의 컨텍스트로 작성한다. MCP를 호출한 클라이언트는 이 컨텍스트로 최종 답변을 쓴다.

관리 화면에서 조사원, 프로시저, 라우터와 그룹, 컨텍스트 계획, 라이터, 모델을 설정한다. 시험 실행에는 수집 자료, 라우팅 기록, 컨텍스트, 모델이 만든 증강 전후 답변이 남는다. 시험 실행과 MCP는 같은 Rust 엔진을 쓴다.

## 시작

시작 스크립트는 `Cargo.lock`에 고정된 Ruvent 커밋을 받아 Linux용 바이너리를 빌드한다. `docker/Dockerfile`은 pgvector 배포 이미지(PostgreSQL 17.12, pgvector 0.8.7)에 MeCab-ko, 한국어 사전과 `textsearch_ko`를 추가한다. Compose의 `app` 컨테이너 하나에서 PostgreSQL, Ruvent, HTTP·MCP 서버, 워커와 Crawl4AI를 실행한다. `-Workers`는 컨테이너 안의 워커 수다.

```powershell
Set-Location -LiteralPath F:/dev/dualcontextrust -ErrorAction Stop
./scripts/start.ps1 -Workers 2
Invoke-RestMethod http://127.0.0.1:18083/health
```

브라우저에서 `http://127.0.0.1:18083/`을 열고 프로젝트를 고르거나 개설한다. 화면별 지원 기능과 기존 서비스와의 차이는 [화면과 기능 대조](docs/parity-review.md)에 정리했다. 다음 값은 `.env`에서 관리한다.

| 설정 | 용도 |
| --- | --- |
| `DC_PROJECTS` | 새 Rust 프로젝트 ID 목록. 쉼표로 구분하며 기본값은 `default` |
| `DC_LEGACY_PROJECTS` | 현재 볼륨에 복원된 기존 프로젝트. 예를 들어 `dualcontext`는 `dc_dualcontext`에 연결 |
| `DC_DEFAULT_PROJECT` | 웹의 첫 프로젝트와 인자 없는 stdio 연결 대상 |
| `DC_SOURCE_DIR` · `DC_SOURCE_PROJECT` | 로컬 폴더와 코드베이스를 읽을 경로와 그 경로를 쓰는 프로젝트 |
| `DC_HTTP_PORT` | 호스트에 게시할 HTTP 포트. 기본값은 `18083` |

처음 실행하면 `.env`에 접속 키를 생성한다. 컨테이너 교체 시 기존 PostgreSQL과 Ruvent 볼륨을 다시 연결한다. 복원한 프로젝트에 예상한 DB가 없으면 시작을 중단한다. 운영 인스턴스를 교체할 때는 [백업과 복원 절차](docs/runtime.md#백업과-복원)를 따른다.

## MCP

HTTP 주소는 `http://127.0.0.1:18083/api/projects/<프로젝트>/mcp`다. stdio 연결에는 다음 명령을 등록한다.

```powershell
docker compose -f F:/dev/dualcontextrust/compose.yml --env-file F:/dev/dualcontextrust/.env exec -T --user 65532:65532 app dualcontextrust --stdio --project dualcontext
```

`augment_context`는 `query`, 선택 `effort`, 선택 `size`를 받는다.

| effort | 실행 |
| --- | --- |
| `light` | 라우팅, 수집, 프로시저, 라이터 |
| `middle` | 질문을 컨텍스트 항목으로 분해하고 사전 요구를 먼저 조사 |
| `high` | 분해 후 작성한 답변을 평가하고 부족한 자료를 한 번 보강 |
| `xhigh` | 부족한 자료를 최대 세 번 보강 |

MCP 응답에는 컨텍스트와 수집 범위가 들어간다. 내부 평가용 답변은 해당 실행 기록에서 확인한다. `size`를 생략하면 작성한 컨텍스트 전체를 반환한다.

## 복원 데이터

Rust 서비스는 복원본에서 조사원, 프로시저, 그룹, 라우터, 라이터, 모델 설정, 계획을 읽어 첫 설정을 만든다. 벡터 검색은 같은 DB의 자료와 활성 빌드를 사용한다. 기존 실행은 실행 로그에서 열 수 있다. 데이터 복제 범위와 현재 지원 항목은 [운영 데이터 복사 기록](docs/data-copy.md)에 있다. [실행 및 저장 계약](docs/runtime.md)

## 검증

```powershell
cargo test --locked
./scripts/smoke.ps1 -OtherProject reviewtest
```
