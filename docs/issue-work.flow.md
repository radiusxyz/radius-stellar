# GitHub 이슈 작성 및 작업 흐름

이 프로젝트에서 Milestone과 `feat`·`task`·`bug` 라벨로 작업을 관리하기 위한 한국어 가이드다.

> 참고 원문: [repo-market의 issue-workflow.md](https://github.com/radiusxyz/repo-market/blob/main/docs/issue-workflow.md).
> 원문은 접근 권한 문제로 확인하지 못했다. 이 문서는 대화에서 정리한 기준으로 작성한 초안이며, 원문의 검증된 번역본은 아니다.

## 1. Milestone과 Issue의 관계

- **Milestone**: 함께 완료해야 하는 목표 또는 단계. 관련 이슈들을 묶는다.
- **Issue**: 결과와 완료 기준이 명확한 개별 작업.
- **Label**: 이슈의 성격을 표시한다. 기본 유형은 `feat`·`task`·`bug` 중 하나를 선택한다.
- **Pull Request(PR)**: 코드나 문서 변경을 검토받고 병합하는 단위. 관련 이슈를 연결한다.

```text
Milestone: M1 설계 정합성
├── bug: 자격 철회 후 자유 LV 지분 반환 차단 수정
├── task: 지분 반환의 권한·롤백 회귀 테스트
└── task: 수정한 승인 경로와 흐름도 갱신
```

## 2. feat·task·bug 구분

| 라벨 | 의미 | 판단 기준 | 프로젝트 예시 |
| --- | --- | --- | --- |
| `feat` | 새로운 기능 추가 | 기존에 없던 동작이나 기능을 제공한다 | TTL 키퍼 구현, SDK에 청산 기능 추가 |
| `task` | 검증·배포·문서·조사 등의 작업 | 수행할 작업과 확인할 결과가 있다 | 테스트넷 배포, 리소스 측정, 승인 흐름 문서 갱신 |
| `bug` | 잘못된 동작 수정 | 설계나 합의한 요구사항대로 동작하지 않는다 | 상환 후 자격 철회 때문에 자유 LV 지분을 인출하지 못하는 문제 |

- 새로운 기능이면 `feat`를 사용한다.
- 원래 가능해야 하는 동작이 실패하거나 결과가 잘못되면 `bug`를 사용한다.
- 조사·검증·배포·문서 정리가 목적이면 `task`를 사용한다.
- 버그 수정에 필요한 회귀 테스트는 같은 이슈의 체크리스트에 포함할 수 있다. 담당자나 완료 시점이 달라 별도 추적이 필요할 때만 `task`로 분리한다.
- 여기서 `feat`·`task`·`bug`는 저장소 라벨을 뜻한다. GitHub의 별도 Issue Type 설정을 전제로 하지 않는다.

## 3. Milestone 구성 예시

| 이름 | 목표 | 완료 기준 예시 |
| --- | --- | --- |
| M1 설계 정합성 | Notion 설계와 구현 차이 해소 | 확인된 불일치 수정, 회귀 테스트 통과, 문서 갱신 |
| M2 테스트넷 검증 | 주요 흐름을 실제 거래로 검증 | 개시·상환·청산·재담보의 거래 및 상태 검증 기록 확보 |
| M3 파일럿 준비 | 실제 자산 연동 및 운영 준비 | 발행자 승인, 운영 키퍼·모니터링, 파일럿 절차 확인 |

위 이름은 구성 예시다. 실제 GitHub에 생성되었다는 의미는 아니다.
Milestone 종료 여부는 연결된 이슈의 완료 기준을 확인한 뒤 판단한다.

## 4. 이슈 작성 형식

제목은 유형과 결과를 짧게 적는다.

```text
feat: 열린 포지션 TTL 키퍼 구현
task: 3단계 재담보 테스트넷 실행 및 결과 기록
bug: 자격 철회 후 자유 LV 지분 반환 차단 수정
```

본문에는 다음 항목을 작성한다.

```md
## 목표
- 해결하려는 문제 또는 추가할 기능:

## 현재 상태와 기대 결과
- 현재:
- 기대:

## 작업 범위
- [ ] 구현 또는 수행할 작업
- [ ] 관련 테스트
- [ ] 필요한 문서 갱신

## 완료 기준
- [ ] 관찰 가능한 동작 또는 산출물
- [ ] 실패·권한·경계 조건 검증

## 검증 방법
- 실행 명령:
- 기대 결과:

## 관련 자료
- 설계, 코드 경로, 관련 이슈 또는 거래 링크:
```

`bug`에는 재현 순서와 실제 결과를 추가한다. 비밀키, 시드 문구, API 키는 이슈에 넣지 않는다.

## 5. 작업 진행 순서

1. 기존 이슈와 Milestone을 확인해 중복을 피한다.
2. 목표에 맞는 Milestone을 선택한다.
3. 이슈에 유형 라벨과 담당자를 지정한다.
4. 목표·범위·완료 기준을 작성하고 작업한다.
5. PR에 변경 내용과 검증 결과를 적고 관련 이슈를 연결한다.
6. 완료 기준을 충족하면 이슈를 닫는다. 남은 작업은 별도 이슈로 연결한다.

PR 본문에 `Closes #123`을 넣으면 PR이 기본 브랜치에 병합될 때 해당 이슈를 자동으로 닫을 수 있다.
일부 작업만 처리한 PR에는 `Refs #123`처럼 참조를 남기고 이슈를 계속 열어둔다.

## 6. GitHub CLI 명령

프로젝트 루트에서 실행한다. 아래 명령은 GitHub에 라벨·Milestone·이슈를 실제 생성하므로 필요한 항목만 실행한다.

### 설치와 로그인

macOS에서 Homebrew가 설치되어 있다면:

```sh
brew install gh
gh --version
gh auth login
gh auth status
gh repo view
```

### 라벨 확인 및 생성

```sh
gh label list
```

없는 라벨만 생성한다.

```sh
gh label create feat --color 0E8A16 --description "기능 추가"
gh label create task --color 1D76DB --description "검증·배포·문서·조사"
gh label create bug --color D73A4A --description "설계·요구사항과 다른 동작 수정"
```

### Milestone 조회 및 생성

```sh
gh api 'repos/{owner}/{repo}/milestones' \
  --jq '.[] | {number, title, state}'

gh api --method POST 'repos/{owner}/{repo}/milestones' \
  -f title='M1 설계 정합성' \
  -f description='Notion 설계와 구현 차이를 해소하고 회귀 테스트를 완료한다.'
```

`{owner}`와 `{repo}`는 현재 저장소에서 해석된다. 기본 조회는 열린 Milestone을 반환한다.

### 이슈 생성

본문을 파일로 준비하면 체크리스트와 줄바꿈을 유지하기 편하다. 아래 파일은 저장소 밖의 임시 파일이다.

```sh
cat > /tmp/radius-lv-return-issue.md <<'EOF'
## 목표
- WTGXX 자격 철회 후에도 상환·해제된 자유 LV 지분을 원소유자가 인출할 수 있도록 한다.

## 현재 상태와 기대 결과
- 현재: 상위 repo 상환·해제 후 지분 반환에서 수령 자격 검사가 실행되어 인출이 실패한다.
- 기대: 원소유자의 자유 지분 반환은 허용하고, 신규 지분 수령과 청산 수령의 자격 검사는 유지한다.

## 완료 기준
- [ ] 자격 철회·신규 개시 pause 중에도 전액 상환 후 원소유자 반환 성공
- [ ] 잠긴 할당의 무단 인출 거부
- [ ] 제3자 무자격 수령 거부
- [ ] 실패 시 잔고와 할당 롤백 확인
- [ ] 승인 문서와 HTML 흐름도 갱신

## 검증 방법
- cargo test --manifest-path integration_tests/Cargo.toml --locked --offline
- 계약을 수정했다면 테스트 전에 make protocol-build로 WASM을 다시 빌드한다.
EOF

gh issue create \
  --title 'bug: 자격 철회 후 자유 LV 지분 반환 차단 수정' \
  --label bug \
  --milestone 'M1 설계 정합성' \
  --assignee '@me' \
  --body-file /tmp/radius-lv-return-issue.md
```

### 기존 이슈 변경 및 조회

`123`은 실제 이슈 번호로 바꾼다.

```sh
gh issue edit 123 --milestone 'M1 설계 정합성'
gh issue edit 123 --add-label bug
gh issue edit 123 --add-assignee '@me'

gh issue list --milestone 'M1 설계 정합성'
gh issue list --label bug
gh issue view 123
```

## 7. 작성 전 체크리스트

- [ ] 같은 문제나 기능을 다루는 기존 이슈가 없는가?
- [ ] feat·task·bug 중 주된 성격을 선택했는가?
- [ ] 적절한 Milestone에 연결했는가?
- [ ] 작업 범위와 제외 범위가 명확한가?
- [ ] 어떤 결과가 나와야 완료인지 적었는가?
- [ ] 검증 명령 또는 결과 확인 방법을 적었는가?
- [ ] 실제 실행 결과와 앞으로 할 일을 구분했는가?
