# DualContext Rust

DualContext는 프로젝트의 자료를 조사하고, 질문에 참고할 컨텍스트를 만든다. 라우터가 조사원을 고르면 조사원이 출처에서 자료를 수집한다. 기본 경로는 검증한 원문을 인용한다. 요청이나 그래프에서 라이터를 지정하면 원문 뒤에 프로시저의 적용 기준이나 라이터의 해석을 덧붙인다. MCP를 호출한 클라이언트는 이 컨텍스트로 최종 답변을 쓴다.

관리 화면에서 조사원, 프로시저, 라우터와 그룹, 컨텍스트 계획, 라이터, 모델을 설정한다. 시험 실행에는 수집 자료, 라우팅 기록, 컨텍스트, 모델이 만든 증강 전후 답변이 남는다. 시험 실행과 MCP는 같은 Rust 엔진을 쓴다.

[GF 운영 절차](scripts/native/README.md)는 Windows 서비스 관리, NAS 동기화, 한국어 검색 시험과 복구 방법을 다룬다.

개발과 검증, Git 게시는 개발 PC에서 마친다. GF 배포는 사용자가 별도로 지시할 때 진행한다. [작업 지침](AGENTS.md)에 완료 기준과 배포 범위를 정리했다.

## 독립 Docker 설치

시작 스크립트는 `Cargo.lock`에 고정된 Ruvent 커밋을 받아 Linux용 바이너리를 빌드한다. `docker/Dockerfile`은 pgvector 배포 이미지(PostgreSQL 17.12, pgvector 0.8.7)에 MeCab-ko, 한국어 사전과 `textsearch_ko`를 추가한다. Compose의 `app` 컨테이너 하나에서 PostgreSQL, Ruvent, HTTP·MCP 서버, 워커와 Crawl4AI를 실행한다. `-Workers`는 컨테이너 안의 워커 수다.

```powershell
Set-Location -LiteralPath F:/dev/dualcontextrust -ErrorAction Stop
./scripts/start.ps1 -Workers 2
Invoke-RestMethod http://127.0.0.1:18083/health
```

계정을 만든 뒤 브라우저에서 `http://127.0.0.1:18083/`을 열어 로그인한다. 화면별 지원 기능은 [화면과 기능 대조](docs/parity-review.md)에 정리했다. 다음 값은 `.env`에서 관리한다.

| 설정 | 용도 |
| --- | --- |
| `DC_PROJECTS` | 새 Rust 프로젝트 ID 목록. 쉼표로 구분하며 기본값은 `default` |
| `DC_LEGACY_PROJECTS` | 현재 볼륨에 복원된 기존 프로젝트. 예를 들어 `dualcontext`는 `dc_dualcontext`에 연결 |
| `DC_DEFAULT_PROJECT` | 웹의 첫 프로젝트와 인자 없는 stdio 연결 대상 |
| `DC_SOURCE_DIR` · `DC_SOURCE_PROJECT` | 로컬 폴더와 코드베이스를 읽을 경로와 그 경로를 쓰는 프로젝트 |
| `DC_HTTP_PORT` | 호스트에 게시할 HTTP 포트. 기본값은 `18083` |
| `DC_HTTP_HOST` | TLS 프록시에서 사용할 호스트 이름. 프록시는 원래 `Host`를 전달한다 |
| `DC_HTTP_API_KEY` | HTTP MCP와 프로젝트 목록·문서 등록·증강·호출 취소 API에 쓰는 Bearer 키 |

처음 실행하면 `.env`에 접속 키를 생성한다. 컨테이너 교체 시 기존 PostgreSQL 볼륨을 다시 연결한다. 복원한 프로젝트에 예상한 DB가 없으면 시작을 중단한다. 운영 인스턴스를 교체할 때는 [백업과 복원 절차](docs/runtime.md#백업과-복원)를 따른다.

### 로그인 계정

Docker 운영자가 계정을 만든다. 로그인하면 자신이 만든 프로젝트와 구성원으로 참여한 프로젝트가 보인다. 로컬 HTTP는 루프백 주소에서 열고, 다른 기기에서 접속할 때는 TLS 프록시의 HTTPS 주소를 사용한다.

```powershell
$email = Read-Host '로그인 이메일'
$secret = Read-Host '새 비밀번호' -AsSecureString
$previousEncoding = $OutputEncoding
try {
    $OutputEncoding = [Text.UTF8Encoding]::new($false)
    [Net.NetworkCredential]::new('', $secret).Password |
        docker compose exec -T --user 65532:65532 app dualcontextrust account set-password $email
    if ($LASTEXITCODE -ne 0) { throw '계정 설정 실패' }
} finally {
    $OutputEncoding = $previousEncoding
    $secret.Dispose()
}
```

왼쪽 위 DualContext 옆의 톱니바퀴를 누르면 **설정**의 **계정** 탭이 열린다. 여기서 **비밀번호 변경** 또는 **로그아웃**을 선택한다. 새 비밀번호는 6자 이상이어야 하며 UTF-8 기준으로 256바이트까지 허용한다. 비밀번호를 변경하거나 위 명령으로 재설정하면 모든 기기에서 로그아웃된다.

계정을 지우려면 Docker에서 `dualcontextrust account remove <이메일>`을 실행한다. 프로젝트 자료는 그대로 보관된다.

### 프로젝트 생성 템플릿

**새 프로젝트 개설**에서 **최신 지식 · IT · AI**를 선택하면 서버가 생성 시점의 뉴스·공시·통계와 개발 자료를 수집하고 조사원과 색인을 구성한다. 폐쇄망에서는 준비망의 프로젝트 이름 아래 **ZIP**을 눌러 내려받은 뒤 **폐쇄망에 자료 반입**으로 개설한다. [수집 범위와 운영 방법](scripts/commonsense/recipe/README.md)을 참고한다.

### 프로젝트 구성원 관리

프로젝트를 만든 사람이 소유자다. 소유자는 프로젝트 메뉴의 **구성원 관리**에서 같은 서버에 등록된 이메일을 입력하고 **추가**를 누른다. 추가된 계정으로 로그인하면 프로젝트 이름 아래에 **참가자**가 표시된다. 이미 로그인한 경우에도 목록을 새로 불러올 때 반영된다.

참가자는 자료와 설정을 편집하고 실행 결과를 조회할 수 있다. 구성원 관리와 프로젝트 삭제는 소유자만 맡는다. 소유자가 **제외**를 누르고 확인하면 그 계정은 다음 요청부터 프로젝트에 접근할 수 없다. 서버용 Bearer 키와 Docker의 stdio 연결은 계정별 권한과 별개로 동작한다.

기존 서버를 처음 업그레이드할 때 계정이 하나면 그 계정이 기존 프로젝트를 맡는다. 계정이 없는 서버에서는 처음 만든 계정이 기본 프로젝트의 소유자가 된다. 기존 계정이 여러 개이거나 소유자 계정을 삭제한 경우에는 Docker 운영자가 소유자 없는 프로젝트에 다음 명령으로 소유자를 지정한다.

```powershell
$email = Read-Host '소유자 이메일'
$project = Read-Host '프로젝트 ID'
docker compose exec -T --user 65532:65532 app dualcontextrust account assign-project $email $project
```

## MCP

HTTP 주소는 `http://127.0.0.1:18083/api/projects/<프로젝트>/mcp`다. HTTP 클라이언트는 `Authorization: Bearer <DC_HTTP_API_KEY>` 헤더를 보낸다. 기존 `.env`를 쓰는 인스턴스는 새 키를 추가하고 재배포한다. stdio 연결에는 다음 명령을 등록한다.

```powershell
docker compose -f F:/dev/dualcontextrust/compose.yml --env-file F:/dev/dualcontextrust/.env exec -T --user 65532:65532 app dualcontextrust --stdio --project dualcontext
```

`augment_context`는 `query`, 선택 `effort`, 선택 `size`를 받는다.

| effort | 실행 |
| --- | --- |
| `light` | 라우팅, 수집, 원문 검증과 인용 조립 |
| `middle` | 질문을 컨텍스트 항목으로 분해하고 사전 요구를 먼저 조사 |
| `high` | 분해 후 작성한 답변을 평가하고 부족한 자료를 한 번 보강 |
| `xhigh` | 부족한 자료를 최대 세 번 보강 |

MCP 응답에는 컨텍스트와 수집 범위가 들어간다. 내부 평가용 답변은 해당 실행 기록에서 확인한다. `size`를 생략하면 작성한 컨텍스트 전체를 반환한다.

## 복원 데이터

Rust 서비스는 복원본에서 조사원, 프로시저, 그룹, 라우터, 라이터, 모델 설정, 계획을 읽어 첫 설정을 만든다. 벡터 검색은 같은 DB의 자료와 활성 빌드를 사용한다. 기존 실행은 실행 로그에서 열 수 있다. 데이터 복제 범위와 현재 지원 항목은 [운영 데이터 복사 기록](docs/data-copy.md)에 있다. [실행 및 저장 계약](docs/runtime.md)

관리 화면에서 새로 만든 프로젝트는 검산 라이터를 기본으로 쓴다. 기존 프로젝트의 설정은 유지한다. 관리자에서 검산 라이터와 근거 보강을 선택해 발행하면 그 프로젝트의 MCP 요청에도 적용된다. [그래프 편집과 실험 재현 방법](docs/experiments.md)을 참고한다.

## 검증

```powershell
cargo test --locked
# 대상 인스턴스의 DC_HTTP_API_KEY를 환경 변수로 지정한 뒤 실행
./scripts/smoke.ps1 -OtherProject reviewtest
```

인증 스모크에는 `DC_AUTH_SMOKE_EMAIL`, `DC_AUTH_SMOKE_PASSWORD`, `DC_HTTP_API_KEY`를 전달한다. `--change-password`는 시험용 계정에서 사용한다.

구성원 관리까지 검사하려면 두 번째 시험 계정을 `DC_MEMBER_SMOKE_EMAIL`과 `DC_MEMBER_SMOKE_PASSWORD`에 설정하고 `--members`를 붙인다. 이 검사는 임시 프로젝트를 만들고 삭제한다.

```powershell
python scripts/auth-smoke.py http://127.0.0.1:18083 --project default
```

인증이 적용된 인스턴스를 벤치마크할 때는 엔드포인트 이름에 맞춰 `DC_BENCHMARK_<NAME>_EMAIL`과 `DC_BENCHMARK_<NAME>_PASSWORD`를 전달한다.
