# DualContext Rust 운영 지침

## 운영 컨테이너는 하나

루트 `compose.yml`에는 `app` 서비스 하나만 둔다. 운영 인스턴스마다 이 서비스를 컨테이너 한 개로 실행한다. PostgreSQL, Ruvent, HTTP·MCP 서버와 워커는 모두 이 컨테이너에서 실행한다. DB 초기화와 마이그레이션도 컨테이너 시작 과정에서 처리한다.

Compose의 별도 서비스, 프로필, 오버라이드, 사이드카, 일회성 컨테이너로 운영 기능을 분리하지 않는다. `app`의 복제본 수도 1로 고정한다. 워커 수는 `scripts/start.ps1 -Workers`로 조절한다.

배포는 `scripts/start.ps1`을 사용한다. 스크립트는 모든 Compose 프로필을 포함해 서비스와 복제본이 각각 하나인지 검사한다. 배포 뒤에는 운영 프로젝트에 컨테이너 하나만 남았는지도 확인한다.

컨테이너를 교체할 때 PostgreSQL과 Ruvent의 기존 볼륨을 다시 연결한다. 호스트에는 HTTP 포트만 게시한다. PostgreSQL과 Ruvent는 컨테이너 내부 루프백에 바인딩한다.
