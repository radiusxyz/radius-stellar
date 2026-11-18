### SAC 보유 승인은 어떻게 생기는가 — 4·7번 단계 상세

현재 Sandbox WTGXX의 저장된 조회 기록은 AUTH_REQUIRED=true다. 따라서 주소를 등록하거나 trustline을 만들었다는 사실만으로 보유·전송이 허용되지 않는다. 아래는 Stellar의 기술 경로이며, WisdomTree가 이를 수행하는 내부 서비스/API는 아직 확인되지 않았다.

| 대상 | 우리가 준비하는 것 | 승인 권한과 실제 온체인 동작 | 승인 확인 |
| --- | --- | --- | --- |
| G 주소 지갑 | 정확한 WTGXX code+issuer로 본인 서명의 changeTrust 실행 | 발행자 권한으로 SetTrustLineFlags의 authorized=true 설정. 또는 현재 SAC 관리자의 승인으로 SAC.set_authorized(G, true) 호출 | 해당 trustline의 is_authorized=true 및 SAC.authorized(G)=true |
| C 주소 CollateralVault | 정식 CVFactory로 주소 조회/예측·배포, 소유자와 사용 목적 제출 | 현재 SAC 관리자의 승인으로 WTGXX SAC.set_authorized(CV, true) 호출 | SAC.authorized(CV)=true |
| 청산 수령자 | 자산을 받을 실제 G/C 주소 준비 | 주소 유형에 맞는 같은 승인 절차 | 해당 주소의 authorized 및 수령 가능 상태 |
| RCASH를 받을 DV | DV 주소 준비 | RCASH SAC 관리자가 해당 자산의 정책에 따라 승인 | RCASH SAC.authorized(DV) 확인 |

C 주소는 classic trustline을 만드는 방식이 아니다. SAC가 계약 주소의 잔고·승인 상태를 저장한다. G 주소 승인은 같은 자산의 기존 trustline에 반영된다. SAC의 최초 관리자는 발행자지만 set_admin으로 변경될 수 있으므로 현재 관리자를 조회해야 한다. WisdomTree 자산에 대한 관리 권한을 Radius가 가진다고 가정하지 않는다.

```text
우리: G 지갑 trustline / C Vault 주소 준비
  ↓ 조직·지갑·Vault 사용 목적과 승인 대상 전달
WisdomTree: 자체 정책에 따른 심사·승인 결정
  ↓ 발행자 또는 현재 SAC 관리 권한으로 온체인 거래 승인
원장: G trustline 또는 C 주소의 authorized=true 확정
  ↓ 실제 상태 재조회
우리: 토큰 수령·CV 예치·Repo 실행
```

OAuth가 쓰이는 지점은 위 요청·상태 조회를 Connect API로 처리하는 경우다. OAuth 토큰 자체는 발행자 서명이나 SAC 관리자 인증이 아니다. Connect의 Wallet Approved 처리와 온체인 승인이 자동 연동되는지, 별도 요청이 필요한지, C 주소를 지원하는지 WisdomTree에 확인한다. 지원 API가 확인되기 전에는 임의의 승인 endpoint를 만들지 않는다.

요청에 포함할 항목: Stellar Testnet, WTGXX 코드·발행자·SAC, 승인받을 G/C 주소, 소유 조직, CV 소유자·용도, 반환·청산 수령 대상. 답변으로 실제 승인 처리 방법, 현재 권한 담당자, 처리 결과와 가능하면 거래 해시를 요청한다. 발행자 비밀키를 요청하는 절차가 아니다.

완료 기준:
- 온체인 승인 거래가 확정되고 정확한 자산에서 authorized=true가 조회된다.
- 승인과 토큰 지급은 별도다. 승인만으로 잔고가 늘어나지 않으므로 실제 잔고·입금 결과도 확인한다.
- 소액 예치·반환으로 송신/수신 양쪽 승인과 계약 실행을 검증한다. 보유 승인만으로 모든 전송 성공이 보장되지는 않는다.
- 승인 취소가 가능한 자산이므로 실행 직전에 재조회하고 승인 취소·복원 시나리오도 검증한다.
- token.approve의 allowance는 대리 지출 허용이다. 여기서 설명한 SAC.set_authorized의 발행자 보유 승인과 다르다.

기술 근거: [Stellar SAC — 계정·계약 잔고와 승인](https://developers.stellar.org/docs/tokens/stellar-asset-contract), [SAC 프로토콜 — set_authorized](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0046-06.md). WisdomTree의 실제 승인 신청·처리 방식은 외부 확인 필요.

### 연결 순서 — 단계별 OAuth 필요 여부

여기서 OAuth는 WisdomTree Connect API 인증을 말한다. Stellar 거래 서명, 발행자의 SAC 보유 승인, Fund Data Key와는 별개다. 핵심 사용 구간은 3번 조직 확인과 4번 지갑·주문 업무다. 7·11번은 공급자가 지원하는 Connect 관리 API를 호출할 때만 조건부로 사용한다.

1. Stellar Testnet·WTGXX 자산과 SAC 식별 — **OAuth 불필요**. 공개 문서·RPC/Horizon 조회.
2. Sandbox 계정·OAuth 접근 신청 — **OAuth 발급 준비**. 이후 Connect API를 사용하기 위한 자격증명 신청 단계이며, 기존 토큰이 필요한 Repo 테스트가 아니다.
3. 서버 인증과 허용 조직 GUID 확인 — **OAuth 필요**. 발급된 자격증명으로 토큰을 얻고 Bearer로 조직 API 조회.
4. 테스트 지갑 등록·승인과 WTGXX 수령 — **Connect API 사용 시 OAuth 필요**. 지갑 등록·승인, 지원되는 주문 제출·상태/정산 추적에 사용. 온체인 토큰 수령 자체에는 OAuth가 없으며 보유 승인·잔고를 별도로 확인. UI/담당자 지원 경로의 가능 여부는 공급자 확인.
5. RCASH(USDM1 대체)·Fixed Adapter·Factory 등 별도 Radius 환경 준비 — **OAuth 불필요**. 배포 계정·계약 승인 필요.
6. MarketFactory.create_market로 시장·LendingVault 생성 — **OAuth 불필요**. 고정 대여자의 온체인 승인 필요.
7. CollateralVault 주소 조회/예측·배포와 발행자 보유 승인 — **조회·배포는 OAuth 불필요 / 승인 관리 API 사용 시에만 조건부 필요**. C 주소 승인 API 지원은 미확정. OAuth만으로 SAC 보유 승인이 생기지 않음.
8. 대여자 현금·차입자 담보 예치 — **OAuth 불필요**. 당사자 온체인 승인·토큰 잔고·SAC 보유 승인 필요.
9. Repo 개시와 P2 기준 LTV·현금 지급 확인 — **OAuth 불필요**. 차입자 승인·계약 조건 검사.
10. 상환 → 담보 release → withdraw, 이후 대여자 환매 — **OAuth 불필요**. 여기서 환매는 Radius LendingVault.redeem/withdraw이며 WisdomTree 펀드 환매 주문과 다름. 이후 WisdomTree 환매 주문을 API로 추가한다면 그 별도 단계에는 OAuth 필요.
11. 미승인·동결·복원·부도·청산의 실패 및 성공 경로 검증 — **Repo 실행·조회는 OAuth 불필요 / Connect 관리 API를 이용한 시험 준비는 조건부 필요**. 동결·복원은 발행자 권한이며 해당 API 제공 여부 확인 필요. API 자체의 인증 만료·403·지갑 승인 실패 테스트에는 OAuth 연동이 필요.
12. 후속 확장: 별도 Fund Data Key → 서버 수집 → 온체인 피드 → 새 시장 검증 — **Connect OAuth 불필요 / 별도 Fund Data API Key 필요**. 피드 게시에는 별도 온체인 게시자 서명 필요.

따라서 현재 12단계에서 OAuth를 받는 주된 이유는 **조직·지갑·주문/정산 업무를 자동화하고 검증하기 위해서**다. 토큰과 필요한 발행자 승인을 다른 지원 경로로 확보할 수 있다면 5~10번 Repo 테스트는 Connect OAuth 없이 실행할 수 있다. 그 지원 경로가 실제 제공되는지는 별도 확인해야 한다.

공식 근거: [Connect 시작·인증](https://docs.wisdomtreeconnect.com/), [Wallet API](https://docs.wisdomtreeconnect.com/connect/wallets), [Fund Data 인증](https://docs.wisdomtreeconnect.com/dataspan/auth).

