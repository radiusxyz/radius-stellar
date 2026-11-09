## 용어 기준: 담보 잔고·청구권·승인

문서에서는 한국어 이름 뒤에 영문 용어와 실제 코드 이름을 병기한다. 아래는 현재 코드 기준이며 함수명이나 ABI를 변경하는 작업은 아니다.

| 문서 표기 | 코드·조회 | 정확한 의미 |
| --- | --- | --- |
| 자유 담보 잔고 (Unencumbered Balance) | CollateralVault.unencumbered(), 내부 free | 특정 시장에 할당되지 않은 장부상 담보 수량 |
| 시장별 담보 할당 (Allocation) | allocation(market), Allocation.amount | 특정 시장을 위해 잠근 담보 수량 |
| 전체 담보 할당 목록 (Allocations) | allocations() | 시장 주소와 할당 수량의 목록 |
| 잠긴 담보 (Encumbered Collateral) | 모든 Allocation.amount의 합 | 할당된 담보를 가리키는 개념. 별도 encumbered() 함수는 없음 |
| 장부상 총 담보 (Recorded Total) | recorded_total(), 내부 total | 자유 담보 잔고 + 모든 시장별 담보 할당 |
| 실제 토큰 잔고 (Actual Token Balance) | CollateralVault.total_assets() | 담보 토큰의 balance(vault)를 직접 읽은 수량. 회수·직접 전송 후 장부와 다를 수 있음 |
| 잔고 동기화 (Balance Synchronization) | sync_balance() → (surplus, shortfall) | 실제 잔고에 장부를 맞춤. 잉여는 자유 잔고에, 부족은 자유 잔고 우선 차감 후 할당에 비례 배분 |
| 유휴 현금 (Available Cash) | DebtVault.available_cash() | DebtVault가 보유한 실제 현금. CollateralVault의 자유 담보와 구분 |
| 미상환 채권 장부액 (Outstanding Debt) | DebtVault.outstanding() | 아직 현금으로 회수되지 않은 채권 장부액 |
| 볼트 지분 (Vault Shares) | DebtVault의 토큰 balance(address) | SEP-41 인터페이스로 표현한 Vault 청구권. WTGXX 원토큰이나 자유 담보 잔고와 다름 |
| 원금·매입가격 P1 (Principal / Purchase Price) | Position.principal | Repo 개시 때 차입자에게 지급한 현금 |
| 약정 환매가격 P2 (Repurchase Price) | 개시 시 계산한 상환액 | 원금 + 약정 기간의 가격차액. 개시 직후 due의 초기값 |
| 잔여 상환액 (Amount Due) | amount_due(holder), Position.due | 현재 남은 채무. 청산·정산·조기 부도 처리에 따라 초기 P2와 달라질 수 있음 |
| 시장 (Market) | RepoMarket, MarketParams | 대여자·자산·금리·만기 등의 고정 조건 묶음 |
| 포지션 (Position) | position(holder) | 해당 시장에서 특정 보유자의 대출 상태 |
| 담보 보유자·차입자 (Holder / Borrower) | holder, CollateralVault.owner() | 자기 담보를 제공하고 현금을 빌리는 당사자 |
| 고정 대여자 (Lender) | params.lender | 시장 생성 시 정한 대여자 |
| 현재 청구권 보유자 (Claimant) | is_claimant(address) | 지분 보유 상태로 판정하는 청구권자. 승계 후 고정 대여자와 달라질 수 있음 |
| 치유 기간 / 기한 (Cure Period / Deadline) | params.cure / Position.cure_until | 담보 부족을 해소할 기간 / 기록된 만료 시각 |
| 부도 선언 시각 (Default Time) | Position.default_at | 부도 선언이 처리된 시각. 만기 도달 자체와 다름 |
| 부도 통지 기간 (Notice Period) | params.notice | 부도 선언 권한을 청구권자·대리인에 우선 허용하는 기간 |
| 청산 우선 기간 (Priority Period) | params.priority | 부도 선언 이후 청구권자 측에 청산 우선권을 주는 기간 |
| 청산 사다리 (Liquidation Ladder) | params.ladder, liquidation_threshold() | 부도 후 차입 LTV에서 0까지 내려가는 청산 임계값의 시간 경로 |

### 조회와 상태 변경 구분

- unencumbered(), allocation(market), allocations()는 **조회 함수**다. 예치 목적지를 선택하는 함수가 아니다.
- deposit(amount)는 토큰을 받아 **자유 담보 잔고**에 더한다.
- lock(market, amount)는 자유 잔고를 **시장별 할당**으로 옮긴다. 이때 토큰은 Vault 안에 그대로 있다.
- release(market)는 해당 시장이 할당을 자유 잔고로 되돌린다. 보유자 계정으로 송금하지 않는다.
- withdraw(amount)는 자유 잔고 범위에서 실제 토큰을 보유자에게 보낸다.
- seize(market, recipient, amount)는 권한 있는 시장이 자기 할당에서 토큰을 수령자에게 이전한다.
- top_up은 기존 포지션의 담보 보충이며 추가 현금 대출이 아니다.

### 담보 100 중 70을 할당하는 예

| 단계 | 자유 담보 잔고 | 시장 A 할당 | 장부상 총 담보 |
| --- | --- | --- | --- |
| deposit(100) | 100 | 0 | 100 |
| lock(A, 70) | 30 | 70 | 100 |
| A 전액 상환 후 release(A) | 100 | 0 | 100 |
| withdraw(100) | 0 | 0 | 0 |

자유 담보는 시장 잠금 없이 인출 가능한 잔고라는 뜻이다. 실제 인출에는 잔고 동기화와 SAC 전송 조건이 적용되므로, 발행자 동결 중에도 항상 인출된다는 뜻은 아니다.

### 세 종류의 승인 구분

| 표기 | 의미 |
| --- | --- |
| 사용자 호출 승인 (Transaction Authorization) | require_auth(): 사용자가 해당 호출과 인자에 동의했는지 확인 |
| 자산 보유 승인 (SAC Authorization) | authorized(address): 발행자가 해당 자산 보유·전송을 허용하는 상태 |
| Connect 지갑 승인 (Wallet Approval) | WisdomTree Connect에서 지갑을 주문·정산 흐름에 사용하도록 승인한 상태 |

ParticipantRegistry.is_eligible()는 프로토콜 진입 자격 조회다. 이 조회가 사용자 서명을 대신하거나 토큰을 지급하지 않는다. Connect 지갑 승인만으로 SAC 보유 승인까지 완료되었다고 간주하지 않는다.

