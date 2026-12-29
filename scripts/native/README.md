# GF의 DualContext 운영

[운영 웹](https://dual.neurondev.net/)은 Dell 프록시를 거쳐 GF의 47114 포트에 연결된다. GF에서 관리자 권한으로 PowerShell을 열고 아래 명령을 실행한다.

```powershell
Set-Location -LiteralPath 'C:\Users\Public\Desktop\DualContext' -ErrorAction Stop
Get-Service DualContext*
Get-ScheduledTaskInfo DualContext-SyncSources
curl.exe -fsS https://dual.neurondev.net/health
```

## 구성

| 항목 | 위치와 역할 |
| --- | --- |
| DualContextWeb | 웹과 MCP 요청을 받는다. 포트 47114는 Dell만 접근할 수 있다. |
| DualContextController | 프로젝트를 만들고 삭제한다. PostgreSQL 관리자 비밀번호는 이 서비스에만 전달한다. |
| DualContextWorker1, DualContextWorker2 | 조사와 실행 요청을 처리한다. |
| DualContextLedger | Ruvent 0.4.1이 이벤트를 메모리에서 전달한다. 실행 상태는 PostgreSQL에 저장한다. 루프백 포트는 17400이다. |
| DualContextCrawler | Crawl4AI와 Chromium으로 웹 문서를 읽는다. 루프백 포트는 11235다. |
| PostgreSQL-17 | PDFit과 같은 인스턴스에서 포트 15432를 쓴다. `dualcontext_control`은 사용자와 프로젝트를 관리하고, 각 프로젝트는 별도 DB를 쓴다. |

여섯 서비스는 각자 전용 Windows 가상 계정으로 자동 시작한다. 장애 로그는 `logs\서비스이름`에 남는다. `services`의 XML과 `secrets`에는 인증 정보가 있다. 두 폴더와 `recovery`의 접근 권한을 유지하고 내용을 Git이나 로그에 남기지 않는다.

## 코드 검색 갱신

NAS의 `file-station\deploy\dualcontext\sources` 아래에 검색할 자료를 넣는다. 이전 시점에 원본이 있던 bsidesoft, clauding, codebase-memory-mcp, codexmcp, p4system, pdfgpu, pdfit 폴더만 동기화한다. 개발 PC의 변경은 NAS로 자동 전송되지 않는다.

GF의 `DualContext-SyncSources` 작업은 부팅할 때와 15분마다 NAS에서 `source-cache`로 파일을 복사한다. 서비스는 이 폴더를 읽기만 한다. NAS에서 지운 파일은 다음 동기화 때 캐시에서도 사라진다. 캐시에 파일을 직접 추가하지 않는다. 동기화 성공 시간은 `logs\source-sync.ok`에 UTC로 남는다. 검색 인덱스에는 조사원별 갱신 주기도 적용된다.

## 한국어 검색 확인

PostgreSQL 17에서 MeCab-ko 0.996-ko-0.9.2, 사전 2.1.1-20180720, textsearch_ko 1.0, pgvector 0.8.6을 사용한다. 검색용 텍스트는 한글 자모를 NFC로 합친다. Windows 파서가 이모지와 수학 기호 뒤의 글자를 잘못 읽지 않도록 어휘 검색에서 보조 평면 문자를 공백으로 바꾼다. DB 원문은 유지한다.

BM25는 한국어 형태소로 후보를 구한다. 질문에 한글 제목 전체가 독립된 단어로 나오거나 조사가 붙은 경우 후보 정렬에 가중치 2를 적용한다. 임베딩은 GF의 APIBond에서 `embeddinggemma2:mp`로 계산한다. 기존 프로젝트에 저장된 Docker 모델 주소는 `DC_LEGACY_MODEL_LOOPBACK=true`일 때 요청 단계에서만 같은 포트의 루프백 주소로 연결한다.

`ops\verify_korean.py`는 임시 테이블을 만들고 시험 후 롤백한다. PG 접속 환경 변수와 psql 경로를 설정한 관리자 세션에서 아래 명령을 실행한다. 기본 시험 DB는 `dc_rust_reviewtest`다.

```powershell
$env:PGCLIENTENCODING = 'UTF8'
$env:PYTHONUTF8 = '1'
& .\runtime\venv\Scripts\python.exe .\ops\verify_korean.py
```

## 개발 PC에서 검증

기본 작업은 이 PC에서 개발, 검증, 문서 갱신과 Git 게시까지다. Python 3.11 이상, Rust와 빌드한 `web/dist`, vector와 textsearch_ko를 포함한 PostgreSQL 17 시험 이미지를 준비한다. 아래 이미지 이름은 이 PC에 있는 시험용 이미지다.

```powershell
cargo test --locked
cargo build --release --locked
python scripts/native/test_runtime.py --image ai4-lab/pgvector-ko:pg17 --io
python scripts/native/test_runtime.py --image ai4-lab/pgvector-ko:pg17 --hold
```

각 명령이 성공한 뒤 다음 명령을 실행한다. `--io`에는 Python requests가 필요하다. 임시 모델 서버로 실행 이력 검색과 크기 초과 응답, Ruvent 중단 중 기한 만료, 데이터셋 일괄 저장과 웹 재시작을 검사한다. 이 시험은 배포용 확인서를 발급하지 않는다. 일반 실행에 `--long-stream`을 붙이면 150초짜리 응답 중 모델 동시 사용 한도도 검사한다.

일반 시험은 임시 DB를 루프백에서 열고 초기화를 두 번 실행한다. DB 통합 시험과 HTTP·MCP 호출을 검사한다. 워커가 받기 전에 Ruvent를 강제 종료하고 같은 실행 ID로 복구되는지도 검사한다.

`--hold`를 쓰면 Chrome에서 출력된 로컬 주소를 확인할 시간이 15분 주어진다. 화면을 확인한 뒤 별도 PowerShell에서 아래 명령의 이름을 출력된 시험 이름으로 바꿔 실행한다. 시험 프로세스가 정상 종료하면 임시 DB 컨테이너를 제거하고 `target/native-test/passed.json`에 실행 파일 해시와 시험 결과를 남긴다.

```powershell
New-Item -Type File -Path 'target/native-test/dc-native-test-시험이름/finish'
```

로컬 시험 기록과 문서를 갱신하고 해당 변경만 `main`에 통합해 푸시한다. 원격 반영을 확인한 뒤 시험 기록과 빌드 결과를 보관한다. 임시 자원을 정리하고 배포 지시를 기다린다.

## 재배포와 복구

사용자가 지정한 단계만 개발 PC에서 실행한다. SSH의 `gf` 호스트 키를 먼저 확인한다. 아래 명령은 기존 GF 네이티브 설치의 Rust 실행 파일과 브라우저 크롤러를 함께 교체할 때 쓴다. GF에 소스 저장소를 복사하지 않는다. 모드를 생략하면 실행을 거부한다.

| 명령 | 실행 범위 |
| --- | --- |
| `python scripts/native/deploy_gf.py -CheckOnly` | 개발 PC에서 깨끗한 main, 원격 커밋, 잠금 파일, 빌드와 시험 해시를 확인한다. GF에는 접속하지 않는다. |
| `python scripts/native/deploy_gf.py -Prepare` | 검증한 실행 파일, 크롤러, 운영 스크립트와 안내서, 해시 목록을 GF에 전송한다. 임시 루프백 포트에서 후보 Ruvent의 기동을 확인하고 종료한다. |
| `python scripts/native/deploy_gf.py -StageOnly` | 기존 후보 파일을 다시 전송한다. |
| `python scripts/native/deploy_gf.py -CheckCandidate` | 올려 둔 후보의 해시와 기동, 기존 서비스의 공개 응답을 확인한다. |
| `python scripts/native/deploy_gf.py -Deploy` | 같은 후보가 Ready인지 다시 확인한 뒤 백업하고 운영을 전환한다. |
| `python scripts/native/deploy_gf.py -ResumeRun 커밋전체값` | 연결이 끊겼을 때 상태와 운영 해시를 조회한다. 전환 명령을 재실행하지 않는다. |

배포 요청을 받으면 게시한 커밋에 맞는 후보를 재사용한다. 후보가 없으면 준비한다. 준비만 요청받았다면 Ready에서 종료한다. 배포한 뒤 추가한 수정은 새 지시를 기다린다.

1. 전환 도구는 진행 중인 실행과 자료 구축, 관리 작업을 검사한다. 관리 DB와 준비된 프로젝트 DB를 각각 덤프하고 목록을 읽어 확인한다. 실행 파일과 크롤러, 설정도 `recovery` 아래에 보관한다. 덤프 목록 검사는 별도 DB 복원 시험과 구분한다.
2. 웹을 멈춰 새 요청을 차단한 뒤 진행 중인 작업을 다시 확인한다. 워커와 컨트롤러, Ruvent를 멈춘 후 마지막으로 크롤러를 중지한다. 크롤러와 실행 파일을 함께 교체한다. 크롤러가 인증 없는 요청에 401을 반환하는지 확인하고 Ruvent부터 역순으로 시작한다. 시작 또는 공개 상태 확인이 실패하면 이전 크롤러와 실행 파일, 설정을 함께 복구한다. 복구가 중단되면 배포 상태와 로그를 확인하고 해당 백업에서 복원한다. 기존 저널은 구버전 복구용으로 보관한다.
3. 공개 주소에서 Chrome으로 프로젝트를 열고 HTTP·MCP 인용과 한국어 검색을 시험한다. NAS 동기화와 PDFit 응답도 확인한다. 단계별 시간과 결과는 개발 PC의 `target/gf-releases/커밋전체값` 아래에 남긴다.
4. UI와 스키마는 이 도구가 교체하지 않는다. 스키마 변경은 사전에 별도 DB에서 복원과 적용을 시험한다. 작업을 멈추고 백업한 뒤 `secrets\native.json`의 환경 변수와 관리자 비밀번호를 해당 프로세스에만 설정하고 `bin\dualcontextrust.exe provision`을 실행한다. 공용 PostgreSQL 서비스는 계속 가동한다.
5. 최초 이전 원본은 `recovery\20261229`에 있다. 복원 전에 `SHA256SUMS`를 대조한다. `source\postgres.dump`의 대상은 `dualcontext_control`이다. 공용 인스턴스의 `postgres` DB에 넣지 않는다. 전환 이후 변경분은 별도로 보존한다.
