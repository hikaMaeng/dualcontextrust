# DualContext 운영 데이터 복사

운영 컨테이너 `dualcontext`의 프로젝트 DB `dc_dualcontext`를 Rust판 PostgreSQL 서버의 같은 이름으로 복원했다. 복제 DB와 Rust판의 `dc_rust_default`는 같은 PostgreSQL 서버에 있는 별도 데이터베이스다. 복제 DB에 저장된 기존 역할은 객체 소유권에 사용하고 로그인은 열지 않는다.

| 복사한 데이터 | 검증 |
| --- | --- |
| 활성 PostgreSQL 프로젝트 DB | 테이블 47개, 행 9,732개. 같은 트랜잭션 스냅샷에서 덤프를 만들고 원본 테이블별 행 수와 내용 해시를 계산했다. 복원한 DB의 집계가 모두 일치했다. 원본과 복제본의 스키마 덤프도 일치했다. |
| 시퀀스와 인덱스 | 저장된 시퀀스 37개가 모두 일치했다. 원본과 복제본의 인덱스는 각각 89개이며 복제본에서 유효하지 않은 인덱스는 0개다. |
| 실행 기록 | 기존 실행 294건과 단계 기록 780건을 복제 DB에 복원했다. |
| 애플리케이션 파일 | 코드베이스 캐시, 데이터셋 파일, 프로젝트 파일 및 등록 정보를 tar로 묶었다. tar로 원본 파일과 다시 비교했다. |
| 종료된 이전 PostgreSQL 디렉터리 | `pg_controldata`로 종료 상태를 확인하고 전체 `pgdata`를 별도 tar로 복사했다. |
| Rust 검색용 원문 | 데이터셋 8,160건과 크롤링 텍스트 92건을 `dc_rust_default.dc_imported_documents`에 적재했다. 자료 ID, 판본, 제목, 본문, 출처를 원본 내보내기와 행 단위로 비교했다. |

백업 Docker 볼륨은 `dualcontextrust_legacy_20261201150719`다. 그 안에 `dc_dualcontext.dump`, `relations.txt`, `application-files.tar.gz`, `dormant-pgdata.tar.gz`, `SHA256SUMS`가 있다. SHA-256 검사를 통과했다. 볼륨에는 원본 프로젝트 설정이 들어 있으므로 접근 권한을 PostgreSQL 사용자로 제한했다. 호스트 전체 개발 폴더 `F:/dev`는 기존 컨테이너의 읽기 전용 바인드 마운트로 유지했다.

PostgreSQL 17에서 원본과 같은 `vector 0.8.7` 및 `textsearch_ko 1.0`을 확인했다. Rust판의 단일 컨테이너는 이 볼륨을 연결하고 로컬 `dualcontextrust-postgres:pg17-vector087`를 베이스 이미지로 쓴다. 이 이미지는 `ai4-lab/pgvector-ko:pg17`에 기존 운영 컨테이너의 `vector.so`, `vector.control`, `vector--0.8.7.sql`, `vector--0.8.6--0.8.7.sql`을 같은 PostgreSQL 17 확장 경로에 넣어 빌드했다.

## Rust 서비스에서 복원본 사용

`DC_LEGACY_PROJECTS=dualcontext`를 지정하면 Rust 앱은 복원된 `dc_dualcontext`에 프로젝트 로그인으로 연결한다. 첫 기동 때 조사원, 프로시저, 그룹, 라우터, 라이터, 계획, 모델 설정을 Rust 관리 화면에 옮긴다. 이후 설정 수정은 복원본에 추가한 `dc_workspace`에 저장한다. 벡터 테이블과 크롤링 청크, 기존 실행 기록은 복원본에서 읽는다. 운영 TypeScript 서비스의 DB는 별도 서버와 볼륨에 있다.

조사원은 등록 문서, 기존 벡터 테이블, 활성 데이터셋 빌드, 덕덕고 결과, 폴더, 코드베이스, 크롤링 자료를 읽는다. 로컬 코드베이스는 관리자가 읽기 전용으로 마운트한 디렉터리를 사용한다. Rust판 관리 화면에서 데이터셋 빌드, Hugging Face 가져오기와 라우팅 품질 점검을 실행할 수 있다. [화면과 기능 대조](parity-review.md) · [검색 적재 SQL](../scripts/legacy/export-search.sql) · [행 대조 SQL](../scripts/legacy/commit-search.sql)
