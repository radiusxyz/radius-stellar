// Inlined by render_protocol_html.py: works offline, including file:// URLs.
// These are source-based walkthroughs, not RPC traces. Amounts are symbolic.
const step=(from,to,fn,args,auth,effect,tx=1)=>({from,to,fn,args,auth,effect,tx});
const walkthroughs=[
 {title:'현금 공급',note:'고정 대여자가 직접 예치하는 경로입니다. from = operator이면 사전 approve가 필요 없습니다.',steps:[
 step('user','lending_vault','deposit','amount: A (예치할 현금 수량), receiver: lender (LV 지분을 받을 대여자 주소), from: lender (현금이 나오는 대여자 주소), operator: lender (예치를 수행하는 주소 · 직접 예치에서는 대여자 자신)','lender.require_auth() — 함수·인자와 하위 transfer 승인','from과 receiver가 모두 고정 대여자인지 확인하고 지분 수령 자격을 검사합니다.'),
 step('lending_vault','cash','transfer','from: lender, to: LendingVault, amount: A','대여자가 deposit과 하위 transfer의 주소·수량을 함께 승인','현금을 받은 LendingVault가 receiver(고정 대여자)에게 해당 Vault의 지분 토큰(LV SHARE)을 발행합니다. 이 지분은 해당 시장의 LendingVault 총자산, 즉 내부 현금 + 현재 발생 총채무 - 발생 이자 수수료에 대한 비례 청구권을 나타냅니다. Radius 회사의 주식이나 담보 토큰 자체가 아닙니다. 발행 수량은 예치액과 기존 총자산·지분 공급량으로 계산하므로 현금과 항상 1:1은 아닙니다. 실제 현금 잔고 증가량도 검사합니다. 지분을 현금으로 환매할 때는 Vault의 사용 가능한 현금 한도가 적용됩니다.') ]},
 {title:'대리 예치 · approve',note:'approve와 예치는 별도 거래입니다. allowance만 있어도 예치할 수 있는 것은 아니며, 이 구현은 대여자와 operator의 승인도 요구합니다.',steps:[
 step('user','cash','approve','from: lender, spender: operator, amount: A, expiration_ledger: L','대여자 승인 — 토큰 사용 한도 설정','거래 1: operator에게 현금 토큰 allowance를 부여합니다. 만료 원장 L을 지정합니다.'),
 step('user','lending_vault','deposit','amount: A (예치할 현금 수량), receiver: lender (LV 지분을 받을 대여자 주소), from: lender (현금이 나오는 대여자 주소), operator: operator (대여자에게 허용받은 자금으로 예치를 수행하는 대리인 주소)','lender.require_auth() + operator.require_auth()','거래 2: 서로 다른 from과 operator를 검사합니다.',2),
 step('lending_vault','cash','transfer_from','spender: operator, from: lender, to: LendingVault, amount: A','operator 승인 + 유효한 현금 allowance','한도를 차감하고 현금을 수취한 뒤 receiver에게 해당 LendingVault의 지분 토큰(LV SHARE)을 발행합니다. 이는 Vault의 내부 현금 + 현재 발생 총채무 - 발생 이자 수수료에 대한 비례 청구권이며, operator에게 주는 보상이 아닙니다. 발행 수량은 예치액과 기존 총자산·지분 공급량으로 계산합니다. 실패해도 거래 1의 approve는 되돌아가지 않습니다.',2) ]},
 {title:'Repo 개시',note:'시장·담보 Vault가 이미 생성되고 현금이 공급된 경우입니다. 하나의 원자적 거래이며 조회·검사 중 대표 호출을 표시합니다.',steps:[
 step('user','repo_router','open','holder: H, market: M, deposit_amount: D, collateral: C, principal: P1, maturity: T','holder.require_auth() — 전체 승인 트리','C는 추가 잠금량입니다. 추가 차입은 D=0, C=0으로 기존 담보를 사용할 수 있습니다.'),
 step('repo_router','market_factory','market_info','market: M','공개 조회','해당 Factory가 생성·등록한 시장인지 조회합니다. 이어서 시장의 config()를 읽어 Factory 주소와 담보 자산이 등록 정보와 일치하는지 확인합니다. 차입 자격은 이후 can_borrow()에서 확인합니다.'),
 step('repo_router','participant_registry','can_borrow','can_borrow(participant: H, asset: collateral)','공개 조회 · 담보 SAC와 KYC/KYB','can_borrow 내부에서 pause이면 Paused, 자격 부족이면 Ineligible을 반환합니다. 토큰 approve와 별개입니다.'),
 step('repo_router','collateral_vault_factory','vault_of','owner: H, asset: collateral','공개 조회','담보 Vault를 찾고 서명한 T가 시장 만기와 같은지 검사합니다.'),
 step('repo_router','collateral_vault','deposit','amount: D','owner.require_auth() — holder 승인 트리','D > 0일 때만 예치합니다. 이미 예치했다면 D = 0으로 이 호출을 건너뜁니다.'),
 step('collateral_vault','collateral','transfer','from: H, to: CollateralVault, amount: D','holder 승인 + 토큰의 전송 정책','담보 토큰을 수취하고 자유 담보를 늘립니다.'),
 step('repo_router','collateral_vault','lock','market: M, amount: C','고정 Router 직접 호출 권한 + owner.require_auth()','C > 0이면 담보를 추가 배정합니다. C=0이면 lock 대신 sync_balance로 실제 잔고를 동기화합니다.'),
 step('repo_router','repo_market','open_position','holder: H, collateral: 기존+신규 총 배정량, principal: 이번 원금','고정 Router 직접 호출 권한 + holder.require_auth()','첫 차입 원금에만 min_debt·첫 차입 비율을 적용합니다. 추가 차입은 기존 담보를 사용하고 원금×실행 시각을 누적하여 360/365 기준 전체 이자를 한 번만 올림합니다.'),
 step('repo_market','lending_vault','pay_out','holder: H, principal: 이번 원금, due: 약정 채무 증가분','고정 Market 직접 호출 권한','신규·추가 차입 원금을 지급해 내부 현금을 줄이고 원금·원금×실행 시각을 누적합니다. 만기 P2 증가분은 정산 증빙으로 별도 기록합니다.'),
 step('lending_vault','cash','transfer','from: LendingVault, to: H, amount: P1','LendingVault 직접 호출 권한','차입자에게 원금을 지급합니다.'),
 step('repo_router','repo_market','check_account_status','holder: H','공개 조회','기록된 마켓 할당과 P2의 차입 LTV를 확인하는 최종 검사입니다. 실제 잔고는 deposit/lock 또는 추가 담보 없는 경로의 sync_balance에서 동기화합니다.'),
 step('repo_market','fixed_price_adapter','quote','asset: collateral, cash: cash, amount: allocation','공개 조회','P2 × 10000 < 담보 가치 × borrow_ltv를 확인합니다. 동률은 거부하며 LTV 적용 전 교차 곱으로 소수 인정액을 보존합니다. 실패하면 이 거래의 예치·잠금·지급이 모두 롤백됩니다.') ]},
 {title:'상환과 퇴장',note:'만기 이후 repay(account, payer)로 납부자가 차입자 채무 전액을 상환합니다. Ethereum은 _msgSender()를 쓰지만 Stellar는 payer를 명시하고 승인합니다. 금액 인자와 부분 상환은 없으며, 수납·수수료 전송 후 담보 배정을 해제합니다. debtOf는 현재 발생액(만기 상한)을 조회하고 position.due는 만기 약정액을 유지합니다. 조기 상환은 Future TODO입니다.',steps:[
 step('user','repo_market','repay','account: H (차입자), payer: P (납부자)','payer.require_auth()','압류 중 아님·현재 시각 ≥ 만기·채무 존재를 검사합니다. 납부자 자금 전액 수납 후 포지션을 삭제합니다. 자격·가격 검사는 없고 토큰 송금 제한은 적용됩니다.'),
 step('repo_market','lending_vault','settle','holder: H, payer: P, paid: 실제 수납액, remaining: 0','고정 Market 직접 호출 권한 + payer.require_auth()','상환금을 내부 현금에 더하고 만기 P2·원금·가중 시각 기록을 정리합니다.'),
 step('lending_vault','cash','transfer','from: payer, to: LendingVault, amount: 실제 수납액','payer 승인 트리','현금을 수취합니다. 전송 실패 시 상환 거래를 롤백합니다.'),
 step('repo_market','lending_vault','pay_fee','recipient: 생성 시 fee_recipient, amount: floor(이자 × fee_bps / 10000)','고정 Market 직접 호출 권한','수수료가 양수일 때만 호출합니다. LV 내부 현금과 실제 현금을 수수료만큼 줄입니다.'),
 step('lending_vault','cash','transfer','from: LendingVault, to: fee_recipient, amount: fee','LendingVault 직접 호출 권한','수수료를 즉시 지급합니다. 수령자 동결 등으로 전송이 실패하면 LV에 보류하고 상환은 완료합니다.'),
 step('repo_market','collateral_vault','unlock','market: M','등록된 해당 Market 직접 호출 권한','전액 수납 후 해당 마켓의 담보 배정을 해제합니다. 반환 후 Market은 Repaid → PositionClosed(account) → FeePaid(양수 수수료)를 순서대로 발행합니다. 담보 토큰 인출 완료를 뜻하지 않으며 후속 배치 실패 시 이벤트도 확정되지 않습니다.'),
 step('user','repo_router','withdraw','holder: H, market: M, amount: W','holder.require_auth() — 전체 승인 트리','거래 2: Router를 통해 출금합니다. repay와 Withdraw를 하나의 batch로 묶을 수도 있습니다.',2),
 step('repo_router','collateral_vault','withdraw','amount: W (자유 담보 이하)','고정 Router + owner 승인','자유 담보만 전송합니다. CV 직접 호출은 Router 승인 없이는 거부합니다.',2),
 step('collateral_vault','collateral','transfer','from: CollateralVault, to: owner, amount: W','CollateralVault 직접 호출 권한 · 토큰 전송 정책','기초 SAC 동결 시 인출 거래는 실패하지만 앞서 확정한 상환 거래는 유지됩니다. 자기 시장의 고정 대여자에 대한 LV 지분 반환은 현금 SAC 자격으로 허용합니다. 다른 수령자는 기존 자격 정책을 따릅니다.',2),
 step('repo_router','repo_market','check_account_status','변경 전후 공유 CV의 관련 마켓, holder: H','공개 조회 · Router가 성공 강제','CV 호출 종료 후 검사합니다. 채무 없음은 가격 조회 없이 통과. 남은 채무의 담보 부족·가격 오류는 전체 거래를 취소합니다.',2) ]},
 {title:'만기 확인',note:'RepoMarket.isMatured()는 현재 원장 시각과 저장된 maturity를 비교하는 공개 조회입니다. 별도 상태 변경 없이 정확한 만기부터 예치·차입을 금지하고 전액 상환을 허용합니다.',steps:[
 step('user','repo_market','isMatured','인자 없음','공개 조회 · 별도 승인 없음','ledger.timestamp() >= maturity이면 true입니다. 이자는 만기까지만 계산하며 조회 자체는 자산·채무를 변경하지 않습니다.') ]}
 ,{title:'담보 예치 · CollateralVault',note:'이미 생성된 보유자·자산별 CollateralVault에 직접 예치합니다. Router와 RepoMarket을 거치지 않으며, 담보는 자유 잔액으로 기록됩니다. 사전 approve는 필요 없습니다.',steps:[
 step('user','collateral_vault','deposit','amount: D (> 0)','owner.require_auth() — deposit과 하위 transfer를 포함한 승인 트리','Vault에 저장된 owner의 승인을 요구합니다. 실제 잔고와 장부를 먼저 동기화합니다. 이 함수에는 from·operator 인자가 없습니다.'),
 step('collateral_vault','collateral','transfer','from: owner, to: CollateralVault, amount: D','owner 승인 트리 · 토큰 전송 정책','담보 SAC 또는 하위 LendingVault 지분을 owner에게서 받습니다. 전송 주체는 owner이므로 Vault의 직접 호출 권한만으로 owner 승인을 대체할 수 없습니다.'),
 step('collateral_vault','collateral','balance','id: CollateralVault','공개 조회','수취 후 실제 잔고가 동기화한 total + D인지 검사합니다. 일치하면 Vault 내부에서 total과 free에 D를 더하고 deposited 이벤트를 발행합니다. 실패하면 예치 거래 전체가 롤백됩니다. 시장 배정은 이후 Router의 lock 호출에서 이루어집니다.') ]}
];
// Share issuance is an internal part of deposit, not another transaction or public mint call.
for(const index of [0,1]){
 const issuance=step('lending_vault','lending_vault','SEP-41 지분 발행 · 내부 처리','asset: 해당 Vault에 고정된 현금 SAC (Testnet RCASH / 파일럿 USDM1 예정), receiver: lender (고정 대여자만 허용), shares: S (13자리; 예치 전 순자산·지분 공급량으로 계산), symbol: rlVault (화면에서는 LV SHARE로 설명)','deposit에서 확인한 승인·수령 자격을 사용 · 별도 서명 없음','현금 전송 후 OpenZeppelin deposit_internal이 지분 총공급량을 S만큼 늘리고 receiver의 지분 잔액에 S를 더합니다. LendingVault 자체가 SEP-41 토큰 인터페이스를 제공하므로 지분 토큰 주소는 해당 LendingVault 주소입니다. 이후 실제 현금 증가량을 확인하고 내부 회계 현금에 예치액을 더해 Deposit 이벤트를 기록합니다. 직접 토큰 전송 기부는 이 회계에 더하지 않습니다. 검사 실패 시 현금 전송과 지분 발행이 함께 롤백됩니다.',index===0?1:2);
 issuance.internal=true;
 walkthroughs[index].steps.push(issuance);
 walkthroughs[index].note+=' 현금 수량은 7자리, 지분 수량은 13자리 최소 단위입니다. 빈 볼트에서 현금 1토큰(10^7)은 지분 1토큰(10^13)에 대응합니다. 예치 자산은 이 Vault의 query_asset()에 고정된 현금 SAC입니다. 테스트 콘솔은 USDM1 대용 RCASH를 사용합니다. 받는 것은 현금 SAC 토큰이 아니라 해당 Vault의 SEP-41 지분 토큰(실제 symbol: rlVault)입니다.';
}
// Explain the purpose of each call independently from its arguments and effects.
const callPurposes={
 'user:repo_router:withdraw':'출금과 관련 마켓의 최종 건전성 검사를 한 거래로 묶고 실패 시 토큰 전송까지 취소합니다.',
 'repo_router:collateral_vault:withdraw':'Router와 소유자의 승인으로 자유 담보를 전송합니다. CV 호출 종료 후 Router가 최종 검사를 수행합니다.',
 'lending_vault:lending_vault:SEP-41 지분 발행 · 내부 처리':'예치자가 Vault 총자산에 대해 갖는 비례 청구권을 토큰 잔액으로 기록하기 위해 발행합니다. SEP-41은 받는 자산의 이름이 아니라 balance·transfer·approve 등의 인터페이스 표준입니다. 현금 SAC와 지분은 서로 다른 자산입니다. 각 시장의 지분은 이름이 같아도 LendingVault 주소로 구분합니다. 담보를 직접 소유하는 토큰이나 회사 주식은 아닙니다.',
 'user:lending_vault:deposit':'대출에 사용할 현금을 Vault에 공급하고, 공급한 자금에 대한 대여자의 청구권을 지분으로 기록하기 위해 호출합니다. 고정 대여자와 승인 주체를 확인해 허용되지 않은 자금 출처의 예치를 막습니다.',
 'lending_vault:cash:transfer':'Vault 장부만 갱신하는 것이 아니라 실제 현금을 이동시키기 위해 호출합니다. 예치·상환·청산에서는 Vault가 현금을 받고, 대출 지급에서는 차입자가 원금을 받습니다. 누가 자금을 내는지에 따라 필요한 승인도 달라집니다.',
 'user:cash:approve':'대리인이 소유자의 현금을 정해진 수량과 만료 원장 범위에서 전송할 수 있도록 사용 한도를 부여합니다. 이 호출 자체는 현금을 이동하거나 예치를 완료하지 않습니다.',
 'lending_vault:cash:transfer_from':'대리인에게 부여된 allowance 범위 안에서 소유자의 현금을 실제로 Vault에 가져오기 위해 호출합니다. 사용한 한도를 차감하며, 한도 설정만으로 지분이 발행되는 것을 방지합니다.',
 'user:repo_router:open':'이미 생성된 시장에서 담보 예치·잠금·대출 지급·최종 검사를 하나의 거래로 묶기 위해 호출합니다. 마지막 검사가 실패하면 앞선 자금 이동도 되돌려, 담보 조건을 충족하지 못한 대출이 남지 않게 합니다.',
 'repo_router:market_factory:market_info':'사용자가 전달한 시장 주소가 이 Factory가 생성·등록한 시장인지 확인하여 임의의 컨트랙트를 시장으로 사용하는 것을 막습니다. 참여자의 자격을 확인하는 조회는 아닙니다.',
 'repo_router:participant_registry:can_borrow':'신규 개시가 허용된 상태인지와 보유자에게 해당 자산의 참여 자격이 있는지를 각각 확인합니다. openings_paused가 true이거나 is_eligible이 false이면 개시를 거절합니다. 자격은 기초 담보 SAC의 authorized와 KYC/KYB 기록으로 판단하며, 이번 거래에 대한 require_auth 승인과는 별개입니다.',
 'repo_router:collateral_vault_factory:vault_of':'이번 보유자와 담보 자산에 대응하는 정식 Vault를 찾아, 다른 사람이나 다른 자산의 Vault에 담보를 배정하지 않도록 합니다. Vault가 없으면 자동 생성하지 않고 개시를 거절합니다.',
 'repo_router:collateral_vault:deposit':'이번 대출에 필요한 담보를 아직 예치하지 않았다면 같은 개시 거래 안에서 준비하기 위해 호출합니다. 이미 충분한 자유 담보가 있으면 deposit_amount를 0으로 두고 건너뛸 수 있습니다.',
 'collateral_vault:collateral:transfer':'담보의 실제 보관 위치를 변경하기 위해 호출합니다. 예치할 때는 소유자에서 Vault로, 인출할 때는 Vault에서 소유자로, 청산할 때는 Vault에서 지정 수령자로 이동합니다. 전송에는 해당 토큰의 동결·수령 정책도 적용됩니다.',
 'repo_router:collateral_vault:lock':'예치된 담보 중 얼마를 이번 Repo 대출의 담보로 사용할지 확정하고, 임의로 인출하거나 다른 대출에 중복 사용하는 것을 막기 위해 호출합니다. 예를 들어 자유 담보 100 중 80을 잠그면 총액은 100 그대로이고, 자유 담보는 20, 해당 시장 배정분은 80이 됩니다.',
 'repo_router:repo_market:open_position':'누가 얼마를 빌렸고 얼마를 갚아야 하는지를 시장의 포지션으로 확정하기 위해 호출합니다. Router 권한·보유자 승인과 담보 배정을 확인하고 약정 상환액을 기록한 뒤 원금 지급을 요청합니다.',
 'repo_market:lending_vault:pay_out':'시장이 검증한 대출에 대해서만 Vault의 현금을 지급하고 그에 대응하는 채권을 기록하기 위해 호출합니다. 고정 Market 권한을 요구하므로 사용자가 이 함수를 직접 호출해 원금을 꺼낼 수 없습니다.',
 'repo_router:repo_market:check_account_status':'대출 지급까지 반영된 상태에서 담보가 약정 상환액을 충분히 뒷받침하는지 최종 확인하기 위해 호출합니다. 단순히 담보가 예치되어 있다는 사실만으로는 대출의 담보비율 충족을 보장할 수 없습니다.',
 'repo_market:fixed_price_adapter:quote':'담보 수량을 대출 현금과 비교할 수 있는 가치로 환산하기 위해 호출합니다. Market은 반환된 가치에 차입 LTV를 적용해 약정 상환액을 감당하는지 판단합니다.',
 'user:repo_market:repay':'시장이 정한 잔여 상환액을 지급하고 해당 대출을 종료하기 위해 호출합니다. 실제 수납과 채권 정산을 거친 뒤 담보를 해제하여, 현금을 갚지 않고 잠금만 풀 수 없게 합니다.',
 'repo_market:lending_vault:pay_fee':'생성 시 고정한 수수료 정책으로 상환 이자 수수료를 즉시 지급합니다. 전송 실패 시 LV에 보류하고 collect_fees로 나중에 지급합니다.',
 'repo_market:lending_vault:settle':'만기 전액 상환을 내부 현금에 반영하고 해당 포지션의 만기 P2·원금·가중 시각을 정리합니다. 부분 상환·청산 실행은 현재 지원하지 않습니다.',
 'repo_market:collateral_vault:unlock':'상환 등으로 더 이상 해당 시장의 담보로 묶어둘 필요가 없는 배정분을 자유 담보로 돌려주기 위해 호출합니다. 다른 시장의 배정분은 유지하며, 소유자는 해제된 담보를 다시 배정하거나 별도로 인출할 수 있습니다.',
 'user:collateral_vault:withdraw':'소유자가 자유 담보를 자신의 지갑으로 회수하기 위해 호출합니다. 소유자 승인과 자유 잔액 한도를 검사하여 대출에 잠긴 담보가 빠져나가지 않게 합니다.',
 'user:repo_market:isMatured':'현재 원장 시각이 만기 이상인지 읽습니다. 상환을 위해 별도 부도 선언 거래를 먼저 실행할 필요가 없습니다.',
 'user:repo_market:liquidate':'현재 담보 청산은 LiquidationNotSupported로 거절하며 자산을 이동하지 않습니다.',
 'repo_market:fixed_price_adapter:quote / amount_for_value':'청산 가능한 상태인지 평가하고, 지급 가치에 대응하는 담보 수량을 계산하기 위해 호출합니다. 담보 가치·할인 조건과 수량 환산을 통해 지급액보다 과도한 담보를 가져가지 않도록 합니다.',
 'repo_market:collateral_vault:seize':'청산 대가로 이전할 담보를 해당 시장의 배정분에서만 꺼내기 위해 호출합니다. 등록 Market의 권한과 배정 한도를 검사하여 다른 시장의 담보까지 압류되는 것을 막습니다.',
 'user:collateral_vault:deposit':'소유자의 담보를 Vault에 보관하고 비양도성 CV 지분을 발행함. 발행한 자유 지분을 이후 Repo 담보로 배정함 예치만으로 특정 시장에 잠기거나 대출이 실행되지는 않습니다.',
 'collateral_vault:collateral:balance':'예치 후 실제 토큰 잔고가 예상한 만큼 증가했는지 확인하여 실제 보유량과 담보 장부가 어긋나는 것을 막습니다. 이 하위 조회는 공개 호출이지만 이를 감싼 deposit에는 소유자 승인이 필요합니다.'
};
for(const flow of walkthroughs)for(const s of flow.steps){
 s.purpose=callPurposes[`${s.from}:${s.to}:${s.fn}`];
 if(!s.purpose)throw new Error(`Missing call purpose: ${s.fn}`);
}
// Direct cash deposit: distinguish user consent from issuer/token constraints.
for(const s of walkthroughs[0].steps){
 s.approvalTree='대여자가 승인하는 호출 구조\nLendingVault.deposit(amount: A, receiver: lender, from: lender, operator: lender)\n└─ CashSAC.transfer(from: lender, to: LendingVault, amount: A)';
 s.approvalMeaning='호출 트리는 한 함수가 실행 중 다른 함수를 부르는 부모·자식 관계입니다. 여기서는 deposit이 부모, 그 안에서 실행하는 transfer가 자식입니다. 대여자는 지정한 Vault에 A를 예치하고, 그 과정에서 자신의 현금 A를 해당 Vault로 보내는 두 호출을 함께 승인합니다. 컨트랙트 주소·함수·인자가 승인 범위에 포함되므로 다른 수령자나 수량으로 바꾸면 그 승인을 그대로 사용할 수 없습니다. 모든 미래 전송을 허용하는 포괄 승인이 아니며, 이 직접 예치에는 별도 approve가 필요 없습니다.';
 s.lenderApproval='여기서 lender 승인은 돈의 소유자인 대여자가 “내 현금 A를 이 LendingVault 주소로 보내도 된다”고 서명으로 동의했다는 뜻입니다. 예를 들어 transfer(from: 대여자, to: Vault, amount: 100)이면 승인 대상은 이 현금 토큰 컨트랙트에서 대여자의 100을 지정 Vault로 보내는 호출입니다. SAC 내부는 from.require_auth()를 호출하고, Stellar 실행 환경이 대여자의 유효한 승인으로 이 호출이 허용되는지 확인합니다. 승인 정보가 없거나 주소·수량이 승인 내용과 다르면 전송이 거절됩니다.';
 s.lenderApprovalExtra='대여자는 deposit과 그 안의 transfer를 포함한 승인 범위를 서명하므로 함수마다 별도 승인 버튼을 누른다는 뜻은 아닙니다. 일반 계정이 거래의 소스 계정인 경우에는 거래 서명으로, 별도 주소 승인인 경우에는 해당 호출에 대한 승인 서명으로 인증합니다. 현재 검증 콘솔은 지갑 팝업 대신 로컬 대여자 키로 서명합니다. Vault가 SAC를 직접 호출했다는 사실만으로 대여자 돈을 보낼 권한이 생기지는 않습니다. 또한 이것은 발행자의 authorized(자산 사용 허용)나 approve(대리인 사용 한도)와 다른 승인입니다.';
 s.tokenChecks=[
 '사용자 승인: SAC.transfer가 요구하는 lender 승인이 위 호출 구조에 포함되어 있는지 검사합니다.',
 '발행자 승인·동결: 현금을 보내는 lender와 받는 LendingVault의 자산 사용 승인 상태가 전송을 허용해야 합니다. 사용자 서명이 유효해도 발행자가 승인을 철회했다면 전송이 실패할 수 있습니다.',
 '사용 가능한 잔액: lender가 A를 보낼 수 있는 현금 잔액을 가지고 있어야 합니다. 일반 계정에서는 기존 거래 주문 등에 묶인 금액도 영향을 줍니다.',
 '주소별 잔고 규칙: 발행 자산을 보유하는 일반 계정(G 주소)은 해당 자산의 trustline이 필요합니다. 일반 계정이 수신자라면 trustline의 수신 한도도 적용됩니다. 이 예시의 수신자인 LendingVault(C 주소)는 trustline 대신 SAC의 컨트랙트 잔고와 승인 상태를 사용합니다.',
 '수량·잔고 범위: 음수 전송량이나 허용 범위를 벗어나는 잔고 계산은 거절합니다. allowance 검사는 transfer_from 경로에서 적용되며, 이 직접 transfer에는 필요하지 않습니다.'
 ];
}
const lenderAuthExplanation=`<details class="approval-detail" open><summary>lender.require_auth() · 누가 무엇을 승인하나요?</summary>
<p><strong>msg.sender == lender 검사와는 다릅니다.</strong> msg.sender 비교가 “지금 이 함수를 직접 부른 주소가 누구인가?”를 검사한다면, lender.require_auth()는 “lender 주소가 이 컨트랙트의 현재 함수와 인자를 승인했는가?”를 요구합니다. 거래를 제출하거나 중간에서 함수를 호출하는 주소가 lender와 달라도, 필요한 lender 승인 정보가 유효하면 통과할 수 있습니다.</p>
<p><strong>operator란?</strong> 자기 자금 또는 허용받은 타인 자금으로 예치를 수행하는 주소입니다. 직접 예치에서는 lender와 같고, 대리 예치에서는 lender와 다른 대리인 주소입니다. 자동으로 RepoRouter나 Radius 관리자를 의미하지 않습니다.</p><p><strong>대리 예치 예시:</strong> 대여자 A와 대리인 B라면 from = A, operator = B입니다. receiver = A로 지정하면 지분도 A가 받습니다. A가 현금 SAC에서 B에게 사용 한도(approve)를 주어야 하며, 현재 deposit 구현은 A와 B 양쪽의 승인도 요구합니다. operator라는 이유만으로 지분을 받는 것은 아닙니다.</p><p><strong>현재 deposit 코드:</strong> from이 고정 lender인지 먼저 비교한 뒤 <code>from.require_auth()</code>를 실행합니다. 따라서 화면의 lender.require_auth()는 이 예치 경로에서 필요한 대여자 승인을 뜻합니다. from과 operator가 다르면 <code>operator.require_auth()</code>도 별도로 요구합니다.</p>
<ul>
<li><strong>승인하는 주체 — 대여자:</strong> lender가 일반 계정(G 주소)이면 그 계정의 서명 권한을 가진 키 소유자가 서명합니다. 다중 서명 계정은 해당 인증에 필요한 서명자·임계값을 충족해야 합니다. 현재 검증 콘솔에서는 서버가 보관한 테스트 대여자 키로 서명합니다.</li>
<li><strong>승인을 요구하는 주체 — LendingVault / SAC:</strong> LendingVault는 deposit에서 대여자 동의를 요구하고, SAC는 transfer에서 돈의 출처인 from의 동의를 요구합니다. 이 컨트랙트들이 대여자를 대신해 승인해 주는 것은 아닙니다.</li>
<li><strong>검증하는 주체 — Stellar 실행 환경(호스트):</strong> 제출된 거래·승인 정보가 해당 주소의 인증 조건과 승인된 함수·인자·호출 관계를 충족하는지 검사합니다. require_auth는 서명 요청 팝업이나 승인 생성 함수가 아니라, 승인이 없거나 맞지 않으면 실행을 실패시키는 함수입니다.</li>
<li><strong>승인 대상 — 이번 동작:</strong> 예를 들어 deposit(100, lender, lender, lender)와 그 하위 transfer(lender, Vault, 100)입니다. Vault 주소나 수량을 바꾼 호출, 별개의 미래 인출까지 포괄 허용하는 승인은 아닙니다. 매 함수마다 지갑 버튼을 한 번씩 눌러야 한다는 의미도 아닙니다.</li>
<li><strong>컨트랙트 주소(C 주소)의 경우:</strong> 그 주소가 현재 함수의 직접 호출자라면 자신의 권한은 호스트가 자동 충족합니다. 더 깊은 호출에는 authorize_as_current_contract로 명시한 승인이 필요할 수 있고, 계정 컨트랙트는 __check_auth로 자체 승인 규칙을 검증할 수도 있습니다. 단순히 컨트랙트 주소라고 해서 항상 승인되는 것은 아닙니다.</li>
</ul>
<pre>LendingVault → CashSAC.transfer(from: lender, to: Vault, amount: 100)
직접 호출자: LendingVault
승인이 필요한 주소: lender (현금 소유자)
⇒ Vault의 직접 호출 권한은 lender의 승인을 대신하지 못합니다.</pre>
<p><strong>다른 승인과 구분:</strong> require_auth는 이번 함수 실행에 대한 동의, approve는 대리인에게 주는 토큰 사용 한도, authorized는 발행자가 설정한 자산 사용 허용 상태입니다. 서로 대신할 수 없습니다.</p>
</details>`;
// VaultConnector is a conceptual role shared by the existing contracts.
const connectorRoles={
 'user:repo_router:open':'RepoRouter가 개시 전체를 한 거래로 묶는 연결 역할을 합니다. 담보 예치·잠금, Market을 통한 원금 지급, 최종 담보 검사를 순서대로 실행합니다. 사전에 완료한 시장 생성·현금 예치는 별도 거래입니다.',
 'repo_router:collateral_vault:lock':'Router가 잠금을 요청하고 CollateralVault가 시장별 배정분을 보관합니다. 고정 Router 권한과 소유자 승인을 요구해 자유 담보를 해당 시장에만 배정합니다.',
 'repo_router:repo_market:open_position':'RepoMarket이 담보 배정을 확인한 뒤 LendingVault에 지급을 요청하여 담보 측과 현금 측을 연결합니다. 단일 VaultConnector를 경유하는 대신 Market이 Vault를 직접 호출합니다.',
 'repo_market:lending_vault:pay_out':'LendingVault가 고정 Market 권한을 확인하고 원금을 지급합니다. 개시 거래 안에서 담보 잠금과 현금 지급이 연결되며, 뒤의 최종 검사가 실패하면 지급도 롤백됩니다.',
 'repo_router:repo_market:check_account_status':'RepoRouter가 마지막 검사 결과를 요구합니다. 담보비율이 부족하면 이번 개시 거래의 예치·잠금·지급·포지션 기록을 모두 롤백하는 연결 역할입니다.',
 'repo_market:fixed_price_adapter:quote':'Market의 최종 담보 평가에 사용할 가치를 계산합니다. Router는 check_account_status 결과가 실패하면 전체 개시 거래를 거절합니다.',
 'repo_market:lending_vault:pay_fee':'생성 시 고정한 수수료 정책으로 상환 이자 수수료를 즉시 지급합니다. 전송 실패 시 LV에 보류하고 collect_fees로 나중에 지급합니다.',
 'repo_market:lending_vault:settle':'RepoMarket이 현금 수납·잔여 채권 정산을 담보 해제 또는 압류와 같은 거래에서 연결합니다. 후속 담보 이전이 실패하면 같은 거래의 현금 정산도 롤백됩니다.',
 'repo_market:collateral_vault:unlock':'CollateralVault가 해당 등록 Market의 승인을 확인하고 그 시장 배정분만 해제합니다. 다른 시장에 잠긴 담보는 그대로 유지됩니다.',
 'repo_market:collateral_vault:seize':'CollateralVault가 해당 등록 Market의 승인과 그 시장 배정 한도를 검사합니다. Market A가 Market B의 주소를 넣어도 B의 승인 없이 담보를 압류할 수 없습니다. 청산인은 Market.liquidate를 호출하며, 검증을 마친 Market이 자신의 권한으로 seize를 호출합니다.'
};
const connectorExplanation=s=>{const role=connectorRoles[`${s.from}:${s.to}:${s.fn}`];return role?`<div class="connector-role"><h3>이 단계의 VaultConnector 역할</h3><p>${esc(role)}</p><a class="small" href="#connector-overview">역할 분담 전체 보기 ↓</a></div>`:'';};
// Stable flow IDs keep shortcuts independent of the displayed lifecycle order.
const flowIds=['cash-deposit','delegated-deposit','open','repay','maturity','collateral-deposit'];
walkthroughs.forEach((f,i)=>f.id=flowIds[i]);
const prepStep=(from,to,fn,args,auth,effect,purpose,tx=1)=>({...step(from,to,fn,args,auth,effect,tx),purpose});
const marketSetup={id:'create-market',title:'1. 시장 생성 · Config → Factory',note:'사전에 관리자가 ProtocolConfig에 대출 자산·담보 프로필·단계별 LTV를 등록합니다. 대여자는 현금 SAC 자격과 시장 생성 서명을 제공하며, 기초 담보 SAC 자격은 요구하지 않습니다.',steps:[
 prepStep('user','market_factory','create_market','request: MarketParams { lender, collateral, asset, maturity, apr, collateral_market, designated_borrower, borrow_ltv, liquidation_ltv, min_first_draw_bps, grace_period }','lender.require_auth()','생성 요청을 승인하고 등록 담보의 기초 자산과 재담보 깊이를 확인합니다. collateral_market은 LV 지분의 실제 하위 마켓과 일치해야 하며 기초 SAC이면 None입니다. designated_borrower가 있으면 해당 주소만 개시할 수 있습니다. borrow_ltv는 Config 상한 이하, min_first_draw_bps는 1~10,000입니다. adapter·year_basis_days·대여자 우선 기간·청산 할인은 Config에서 공급합니다. 기초 마켓은 liquidation_ltv를 차입 LTV보다 크고 할인과의 합이 10,000bps 이하인 값으로, grace_period를 Config 유예 범위 안에서 고릅니다. 재담보 마켓은 두 값을 0으로 넘겨 하위 마켓 값을 물려받습니다.','사용자가 선택하는 거래 조건과 프로토콜 정책을 구분합니다.'),
 prepStep('market_factory','protocol_config','policy','인자 없음','공개 조회','수수료 설정, 최대 재담보 깊이, revision을 읽습니다. 수수료 요율·수령자를 생성 마켓에 고정하며 상환 시 이자 수수료를 즉시 전송합니다.','최대 깊이는 현재 1~3이며 새 마켓 깊이가 이를 넘으면 거부합니다.'),
 prepStep('market_factory','protocol_config','lending_policy','asset: request.asset','공개 조회','현금 자산별 min_debt와 day_count_basis(360 또는 365)를 읽습니다. 미등록 현금 자산은 거부합니다.','min_debt는 토큰 최소 단위의 첫 차입 원금 하한입니다. 추가 차입에는 재적용하지 않습니다. 365는 ACT/365 Fixed입니다.'),
 prepStep('market_factory','protocol_config','collateral_profile','asset: 기초 담보 SAC','공개 조회','CollateralProfile { collateral_vault_factory, price_adapter, participants }를 읽습니다. LV 지분 담보도 기초 담보의 프로필을 사용합니다.','현재 프로필의 Registry·VaultFactory는 Factory 연결과 같아야 합니다. NAV 어댑터·floor는 별도 nav_policy에서 읽고 예치·mint와 매 차입 때 검사합니다.'),
 prepStep('market_factory','protocol_config','borrow_ltv','asset: 기초 담보 SAC, depth: 담보 깊이 + 1','공개 조회','기초 담보·단계별 차입 LTV 상한을 별도 저장 키에서 읽습니다.','같은 담보의 프로필과 LTV 정책을 조합합니다. 어댑터 quote는 Factory 재진입을 피하기 위해 이 단계에서 호출하지 않습니다.'),
 prepStep('market_factory','participant_registry','can_lend','can_lend(lender: lender, cash: request.asset)','공개 조회','can_lend 내부에서 신규 개시 pause와 대여자의 현금 SAC 보유 자격을 검사합니다. 담보 SAC 자격이나 현금 잔액 검사는 아닙니다.','생성 이후 실제 현금 예치는 별도 거래입니다. 지정 차입자가 있으면 다음 단계에서 담보 자격을 미리 검사하고 대출 개시 때도 재검사합니다.'),
 prepStep('market_factory','repo_market','배포 · __constructor','MarketConfig { params: 최종 MarketTerms, protocol_policy, min_debt, depth, 연결 주소 }','Factory 배포 호출','요청과 Config 정책을 결합한 조건을 저장합니다. 설정을 바꿔도 기존 시장의 저장된 조건은 바뀌지 않습니다.','조건·정책 revision·최소 채무를 주소 계산에 반영합니다. 이전 조건의 시장을 수정하는 API는 없습니다.'),
 prepStep('market_factory','lending_vault','배포 · __constructor','lender, asset: request.asset, market, registry: MarketFactory, maturity, nav_policy, terms: LendingTerms { apr, year_basis_days, fee_bps }','lender 승인','시장 전용 LendingVault를 만들고 시장·지분 출처를 등록합니다.','아직 현금 예치·대출 포지션은 없습니다.'),
 prepStep('user','cash','set_authorized','id: 새 LendingVault, authorize: true','현금 SAC 관리자','필요한 자산에서는 별도 거래로 Vault의 현금 수령을 승인합니다.','Factory 배포가 발행자 승인을 대신하지 않습니다.',2)
]};
const collateralSetup={id:'create-collateral',title:'3. 담보 Vault 준비 · 생성·승인',note:'보유자·담보 자산별 Vault를 준비합니다. 이미 존재하면 재사용합니다. 현금 공급과 담보 준비의 선후는 바뀔 수 있지만 둘 다 대출 개시 전에 필요합니다. 아래는 승인이 필요한 기초 담보 SAC 예시이며 LV 지분은 별도 수령 정책을 따릅니다.',steps:[
 prepStep('user','collateral_vault_factory','vault_address','owner: H (담보 보유자), asset: 담보 SAC','공개 조회','배포 전 Vault 주소를 계산합니다.','발행자가 실제로 담보를 보관할 주소를 미리 승인할 수 있도록 합니다.'),
 prepStep('user','collateral','set_authorized','id: 예측한 CollateralVault, authorize: true','담보 SAC 관리자 (테스트에서는 발행자)','별도 거래로 담보 보유 승인을 설정합니다. 보유자 주소에도 필요한 자산 승인이 있어야 합니다.','Vault를 배포하더라도 SAC 보유 승인은 자동 부여되지 않습니다. 승인은 배포 전 또는 예치 전까지 준비할 수 있습니다.',2),
 prepStep('user','collateral_vault_factory','deploy','owner: H, asset: 담보 자산','owner.require_auth()','기존 Vault가 없을 때 배포를 요청합니다. 이미 배포되어 있다면 vault_of로 조회해 재사용합니다.','한 보유자·자산의 담보 보관 위치를 확정합니다.',3),
 prepStep('collateral_vault_factory','collateral_vault','배포 · __constructor','owner: H, asset: 담보 자산, router: 고정 RepoRouter, market_factory: 고정 Factory','owner 승인 · 생성자에서 require_auth','Vault를 초기화하고 Factory에 주소와 출처를 등록합니다.','자유 담보와 시장별 배정을 기록할 장소를 만듭니다. 담보 예치·잠금은 이후 호출입니다.',3)
]};
const oldFlows=Object.fromEntries(walkthroughs.map(f=>[f.id,f]));
Object.assign(oldFlows['cash-deposit'],{title:'2. 현금 공급 · LendingVault.deposit'});
Object.assign(oldFlows['delegated-deposit'],{title:'2-A. 대리 현금 예치 · 선택 경로'});
Object.assign(oldFlows['collateral-deposit'],{title:'3-A. 담보 사전 예치 · 선택 경로'});
oldFlows['collateral-deposit'].note+=' 이 단계에서 충분히 예치했다면 이후 RepoRouter.open의 deposit_amount는 0으로 지정합니다. 사전 예치를 생략하면 open에서 담보 예치를 함께 실행할 수 있습니다.';
oldFlows.open.title='4. Repo 대출 개시 · 담보 잠금·지급';
oldFlows.repay.title='5. 상환과 퇴장';
oldFlows.maturity.title='6. 만기 확인 · isMatured';
walkthroughs.splice(0,walkthroughs.length,marketSetup,oldFlows['cash-deposit'],oldFlows['delegated-deposit'],collateralSetup,oldFlows['collateral-deposit'],oldFlows.open,oldFlows.repay,oldFlows.maturity);
// Architecture sections 4.1–4.6: source walkthroughs, not live transaction traces.
oldFlows.open.note+=' 설계 §4.1 · 구현·로컬 테스트 있음. Testnet 대체 자산 개시 실거래 기록 있음.';
oldFlows.repay.note+=' 현재 만기 이후 전액 상환은 Soroban 테스트 환경에서 검증했습니다. 과거 만기 전 상환 기록은 이전 버전 증빙이며 현재 동작의 증빙이 아닙니다.';
oldFlows.repay.steps.push(
 prepStep('user','lending_vault','redeem','amount: S (13자리 지분 최소 단위), receiver: lender, owner: lender, operator: lender','지분 소유자 승인','거래 3: 유휴 현금 한도 내에서 지분을 소각하고 현금을 반환합니다. 담보 인출과는 별도 거래입니다.','상환으로 회수된 현금을 현재 지분 보유자가 회수하는 출구입니다.',3),
 prepStep('lending_vault','cash','transfer','from: LendingVault, to: lender, amount: 환매 자산 수량','LendingVault 직접 호출 권한 · SAC 전송 조건','현금 전송과 지분 소각은 같은 환매 거래에서 성공하거나 되돌려집니다.','지분에 대응하는 실제 현금을 지급합니다.',3)
);
const rehypothecationFlow={id:'rehypothecation',title:'7. 재담보와 승계 · §4.4',note:'구현·로컬 통합 테스트 있음. Testnet 실거래 검증은 별도. M1: A 차입/B 대여, M2: B 차입/C 대여. 같은 그림 노드는 각 단계 인자에 명시된 시장·Vault를 나타냅니다. 사전에 M1 개시와 B의 지분 보유, M2 현금 공급을 준비합니다. 하나의 거대한 거래가 아니라 TX별 독립 거래입니다.',steps:[
 prepStep('user','market_factory','create_market','lender: C, collateral: M1 LendingVault 지분, asset: USDM1, maturity: M1과 동일','C.require_auth()','M2와 LendingVault2를 배포합니다. 등록된 지분 출처·같은 Router/대출 자산/만기·더 낮은 LTV·깊이 상한을 검사합니다.','원본 WTGXX 대신 M1 지분을 담보로 인정하는 시장을 준비합니다.'),
 prepStep('user','collateral_vault_factory','deploy','owner: B, asset: M1 LendingVault 지분','B.require_auth()','B의 지분 전용 CollateralVault를 준비합니다. 기존 Vault는 재사용합니다.','지분은 SAC 보유 승인이 아니라 등록 출처·지분 수령 정책을 따릅니다.',2),
 prepStep('user','repo_router','open','holder: B, market: M2, deposit_amount: S (지분 13자리), collateral: S (지분 13자리), principal: P1 (현금 7자리), maturity: M2 만기','B.require_auth()','거래 3: 지분 예치·M2 잠금·대출·최종 검사를 묶습니다.','B가 M1 지분을 담보로 C에게 대출받습니다.',3),
 prepStep('repo_router','collateral_vault','deposit','B의 지분 Vault, amount: S','B 승인 트리','M1 LV 지분을 B의 CV에 수취하고 이를 나타내는 CV 지분을 발행함. 원본 WTGXX는 A의 Vault에 유지됨','실제로 보유한 지분을 담보로 사용합니다.',3),
 prepStep('repo_router','collateral_vault','lock','market: M2, amount: S','고정 Router + B 승인','M2에 지분 담보를 배정합니다.','지분 담보의 중복 사용을 막습니다.',3),
 prepStep('repo_router','repo_market','open_position','market: M2, holder: B, collateral: S, principal: P1','Router 직접 호출 권한 + B 승인','M2 채무 기록 후 LendingVault2가 B에게 현금을 지급합니다.','재담보 대출의 현금 측을 실행합니다.',3),
 prepStep('repo_router','repo_market','check_account_status','market: M2, holder: B','공개 조회','M1 LendingVault의 내부 현금·현재 발생 총채무·발생 이자 수수료와 13자리 지분을 기반으로 평가합니다. 실패하면 TX 3 전체 롤백입니다.','하위 Vault만 읽어 재담보 건전성을 확인합니다.',3),
]};
const multiRepoFlow={id:'multi-repo',title:'8. 하나의 볼트로 여러 Repo · §4.5',note:'구현·로컬 격리 테스트 있음. Testnet 다중 배정 실거래 검증은 별도. A/WTGXX Vault 하나를 M1과 M5가 공유하며 각 시장·LendingVault·현금 공급은 사전 준비합니다. 숫자는 설명용 표시 단위입니다.',steps:[
 prepStep('user','collateral_vault','deposit','owner: A, amount: 300','A.require_auth()','자유 300 / M1 0 / M5 0.','한 보유자의 담보를 여러 거래에 나누어 사용할 준비입니다.'),
 prepStep('user','repo_router','open','holder: A, market: M1, deposit_amount: 0, collateral: 100, principal: P1, maturity: M1 만기','A.require_auth()','Router가 같은 Vault에 lock(M1,100)을 호출하고 대출·최종 검사를 수행합니다. 자유 200 / M1 100 / M5 0.','첫 시장의 담보를 명시적으로 배정합니다.',2),
 prepStep('user','repo_router','open','holder: A, market: M5, deposit_amount: 0, collateral: 150, principal: P1, maturity: M5 만기','A.require_auth()','같은 Vault에 lock(M5,150). 자유 50 / M1 100 / M5 150.','다른 대여자의 대출은 별도 시장·별도 배정으로 분리합니다.',3),
 prepStep('user','repo_market','repay','market: M1, account: A, payer: A','A.require_auth()','M1의 현금·채권 정산 뒤 해당 배정만 해제합니다.','한 거래 종료가 다른 거래를 해제하지 않도록 합니다.',4),
 prepStep('repo_market','collateral_vault','unlock','market: M1','M1 직접 호출 권한','자유 150 / M1 0 / M5 150. M5 채무는 유지됩니다.','시장별 배정 격리를 확인합니다.',4),
 prepStep('user','collateral_vault','allocations','A의 WTGXX Vault','공개 조회','M5의 배정 150이 남아 있는지 조회합니다. 청산도 자기 시장 배정만 압류합니다. 단, 발행자의 Vault 동결·회수는 공유 담보 전체에 영향을 줄 수 있습니다.','시장별 배정 격리와 발행자 조치의 공통 영향을 구분합니다.',5)
]};
const freezeFlow={id:'issuer-freeze',title:'9. 발행자 동결·복구 · §4.6',note:'구현·로컬 테스트 및 Testnet 동결 중 상환 → 인출 차단 → 승인 복구 → 담보 반환 기록 있음. 담보 SAC만 동결하고 현금 전송은 가능한 예시입니다. 각 TX는 독립 거래입니다.',steps:[
 prepStep('user','collateral','set_authorized','id: A의 CollateralVault, authorize: false','담보 SAC 관리자 승인','Vault의 담보 수신·송신을 차단합니다. 시장별 배정과 채무를 자동 삭제하지 않습니다.','발행자의 자산 통제를 반영합니다.'),
 prepStep('user','repo_market','repay','account: A, payer: A','A.require_auth()','현금 전송 조건이 충족되면 동결 중에도 상환·채권 정산이 가능합니다.','담보 이동과 현금 상환을 분리합니다.',2),
 prepStep('repo_market','collateral_vault','unlock','market: M1','M1 직접 호출 권한','토큰 전송 없이 해당 배정을 자유 잔고로 돌립니다.','상환은 완료하되 실제 담보 반환은 SAC 전송 가능 여부에 따릅니다.',2),
 prepStep('user','repo_router','withdraw','holder: A, market: M1, amount: 해제된 자유 담보','A.require_auth()','예상 실패: 하위 SAC.transfer가 동결 때문에 거부됩니다. TX 3은 롤백되지만 TX 2의 상환은 유지됩니다.','프로토콜의 출구 허용과 발행자의 전송 제한이 별개임을 보여줍니다.',3),
 prepStep('user','collateral','set_authorized','id: A의 CollateralVault, authorize: true','담보 SAC 관리자 승인','담보 전송 승인을 복구합니다.','실제 담보 반환이 가능한 상태를 준비합니다.',4),
 prepStep('user','repo_router','withdraw','amount: 자유 담보','A.require_auth()','Vault가 A에게 담보를 전송합니다. A도 필요한 수령 승인을 갖춰야 합니다.','보유자에게 담보를 반환합니다.',5)
]};
const clawbackFlow={id:'issuer-clawback',title:'10. 발행자 회수·담보 보충 · §4.6',note:'구현·로컬 통합 테스트 있음. Testnet clawback·보충 실거래 검증은 별도. 이 흐름은 미상환 포지션에서 시작합니다. 회수는 자동 콜백을 일으키지 않으며 운영 키퍼 자동화 완료를 뜻하지 않습니다.',steps:[
 prepStep('user','collateral','clawback','from: CollateralVault, amount: 회수 수량','담보 SAC 관리자 승인 · 회수 가능 자산','실제 담보 수량이 감소합니다. Radius 장부는 아직 동기화되지 않았습니다.','발행자의 회수 조치를 모델링합니다.'),
 prepStep('user','repo_market','check_margin','holder: A','누구나 호출 가능 · 보유자 별도 승인 없음','거래 2: 미상환 포지션의 담보 동기화와 재평가를 시작합니다.','회수로 인한 담보 부족을 발견합니다.',2),
 prepStep('repo_market','collateral_vault','sync_balance','A의 담보 Vault','누구나 호출 가능 · 장부 변경','실제 잔고를 기록함. 부족액만큼 자유 지분을 먼저 소각하고 초과 손실은 잠금 지분 비율로 반영함','실제 잔고에 맞춰 장부를 수정합니다.',2),
 prepStep('repo_market','repo_market','check_account_status','holder: A','Market 내부 판단 · 별도 서명 없음','담보가 부족한지 판정합니다. 보충 기한이나 부도 상태는 기록하지 않습니다.','담보 가치 × borrow_ltv와 잔여 채무를 비교합니다.',2),
 prepStep('user','repo_router','top_up','holder: A, market: M1, deposit_amount: D, amount: 추가 잠금량','A.require_auth()','거래 3: 미상환 포지션에 추가 담보를 넣습니다. 기존 자유 잔고만 사용하면 D=0입니다.','같은 자산으로 담보를 보충합니다. 다른 자산 대체는 제공하지 않습니다.',3),
 prepStep('repo_router','collateral_vault','deposit','amount: D (0이면 생략)','A 승인 트리','SAC 전송 후 자유 잔고를 늘립니다. 동결되어 있으면 실패합니다.','새 담보를 준비합니다.',3),
 prepStep('repo_router','collateral_vault','lock','market: M1, amount: 추가 잠금량','Router + A 승인','자유 담보를 M1 배정에 더합니다.','보충 자산을 해당 대출에 배정합니다.',3),
 prepStep('repo_router','repo_market','check_margin','holder: A','누구나 호출 가능 · 장부 변경','동기화한 잔고를 기준으로 담보 상태를 갱신합니다. 보충만 하는 거래는 부족이 일부 남아도 허용합니다.','보충 후 상태를 갱신합니다.',3),
]};
clawbackFlow.steps.find(s=>s.from==='repo_market'&&s.to==='repo_market').internal=true;
walkthroughs.push(rehypothecationFlow,multiRepoFlow,freezeFlow,clawbackFlow);

walkthroughs.push({id:'configure-protocol',title:'11. ProtocolConfig 설정·유지',note:'관리자 설정은 시장 생성 전에 수행합니다. 설정 변경은 새 마켓에 적용되며 기존 마켓에는 소급되지 않습니다. TTL 보존과 정책 변경은 별도입니다.',steps:[
 prepStep('user','protocol_config','set_lending_asset','asset: 현금 SAC, policy: { min_debt, day_count_basis: 360 | 365 }','admin.require_auth()','대출 자산별 기준을 저장하고 revision을 증가시킵니다.','시장의 이자 기준을 관리합니다.'),
 prepStep('user','protocol_config','set_collateral','asset: 기초 담보 SAC, profile: { collateral_vault_factory, price_adapter, participants, liquidation_discount_bps }','admin.require_auth()','담보별 연결 계약을 저장합니다.','프로필과 단계별 LTV는 같은 기초 담보를 키로 사용하는 별도 데이터입니다.',2),
 prepStep('user','protocol_config','set_borrow_ltv','asset: 기초 담보 SAC, depth: 1~3, ltv_bps: 승인된 값','admin.require_auth()','등록된 담보의 단계별 차입 LTV 상한을 저장합니다. 운영값은 별도 결정합니다.','LTV를 시장 생성 때 조회할 수 있게 합니다.',3),
 prepStep('user','protocol_config','keep_alive','asset: 등록된 자산 SAC','관리자 승인 불필요 · 제출자가 거래 비용 지급','정책·LTV와 인스턴스 TTL을 연장합니다. 값과 revision은 바꾸지 않습니다.','계약은 스스로 주기 실행되지 않습니다. 외부 Keeper가 등록된 코드·인스턴스·키의 TTL을 점검하고 필요 시 복원·연장합니다. 실제 운영 연결은 #16에서 진행합니다.',4)
]});

// 만기 판정은 RepoMarket 조회로 통합하며 청산은 실행 경로로 표시하지 않는다.
oldFlows.maturity.title='6. 만기 확인 · isMatured';
oldFlows.maturity.note='Ethereum main 07dd265 기준: 별도 Controller·부도 선언 없이 RepoMarket.isMatured()가 현재 시각 >= maturity를 판정합니다. 만기부터 예치·신규/추가 차입 금지, 전액 상환 허용, 이자 계산 종료를 적용합니다. 청산 실행은 미지원이며 Ethereum의 현재 liquidation precheck도 빈 stub입니다.';
oldFlows.maturity.steps=[
 prepStep('user','repo_market','isMatured','인자 없음','공개 조회','현재 원장 시각이 저장된 maturity 이상인지 반환합니다. 별도 상태·타임스탬프를 기록하지 않습니다.','같은 만기를 대출·상환 판단에 사용합니다.'),
 prepStep('user','repo_market','debtOf','account: 차입자 주소','공개 조회','원금 + min(현재 시각, 만기)까지의 발생 이자를 반환합니다. 만기 이후 추가 이자는 없고 전액 상환 후 0입니다.','만기 조회와 현재 채무 조회를 구분합니다.')
];
rehypothecationFlow.title='7. 재담보 개시 · 청구권 승계 보류';
rehypothecationFlow.note='LV 지분을 담보로 다음 시장을 개시하는 경로는 유지합니다. collateral_market은 실제 하위 마켓과 일치해야 합니다. 청산을 통한 step-in/승계는 현재 지원하지 않습니다.';
clawbackFlow.note='잔고 동기화·담보 추가 예치는 유지합니다. 보충 기한이나 별도 부도 상태는 없습니다. 보충만 하는 거래는 담보 부족이 일부 남아도 허용합니다.';
for(const s of clawbackFlow.steps){
 if(s.fn==='check_account_status'){s.effect='현재 담보 가치와 채무를 비교합니다. 보충 기한이나 조기 부도 상태를 만들지 않습니다.';s.purpose='담보 부족을 확인합니다.';}
 if(s.fn==='check_margin'){s.effect='실제 잔고를 동기화하고 담보 부족 여부를 알립니다. 별도 보충 기한은 저장하지 않습니다.';s.purpose='담보 상태를 갱신합니다.';}
}

walkthroughs.push({id:'permission-preflight',title:'지정 차입자 자격 · 생성 전 검사',note:'Some인 지정 차입자만 생성 시 검사합니다. None은 생략합니다. 대출 개시 때도 재검사하며 WisdomTree KYC API 연동은 미구현입니다.',steps:[
 prepStep('market_factory','participant_registry','can_borrow','participant: designated_borrower, asset: 기초 담보 SAC','공개 조회','can_borrow에서 pause와 자격을 검사합니다. 지분 담보도 기초 SAC로 전달하여 Factory 재진입을 피합니다.','배포 전에 담보 자격을 확인합니다.'),
 prepStep('participant_registry','permission_adapter','is_eligible','participant: 차입자, asset: 기초 SAC','공개 조회','고정된 공급자에 조회하며 오류는 거절합니다.','현재 공급자는 SAC 승인 상태를 사용합니다.'),
 prepStep('permission_adapter','collateral','authorized','id: 차입자','공개 조회','현재 SAC 승인 여부를 반환합니다.','KYC API·지갑 연결은 후속 설계입니다.')
]});
// 생성 및 실제 개시 흐름에도 공급자 하위 호출을 펼쳐 표시한다.
const borrowerPreflight=walkthroughs.find(f=>f.id==='permission-preflight');
const deployIndex=marketSetup.steps.findIndex(s=>s.to==='repo_market'&&s.fn.includes('배포'));
marketSetup.steps.splice(deployIndex,0,...borrowerPreflight.steps.map(s=>({...s,args:s.args+' · designated_borrower = Some인 경우',effect:s.effect+' None이면 이 단계는 생략합니다.'})));
marketSetup.note+=' 지정 차입자 Some은 배포 전 담보 자격 검사, None은 생략합니다. WisdomTree KYC API 연동은 아직 없습니다.';
const entryIndex=oldFlows.open.steps.findIndex(s=>s.to==='participant_registry');
oldFlows.open.steps.splice(entryIndex+1,0,
 prepStep('participant_registry','permission_adapter','is_eligible','participant: holder, asset: 기초 담보 SAC','공개 조회','등록 지분이면 기초 SAC로 해석하여 현재 자격을 조회합니다.','생성 당시 승인을 캐시하지 않고 철회 여부를 다시 검사합니다.'),
 prepStep('permission_adapter','collateral','authorized','id: holder · 기초 담보 SAC 조회','공개 조회','승인되어 있지 않거나 조회가 실패하면 신규 대출을 거절합니다.','지정 차입자 유무와 관계없이 대출 개시 자격을 검사합니다.')
);
oldFlows.open.note+=' 생성 시 승인되었더라도 현재 자격을 다시 검사합니다. RepoMarket.open_position도 지정 주소 일치와 Registry 자격을 검사합니다.';
// Market의 직접 검사도 표시한다. Router 사전 검사와 별도로 실행된다.
const marketEntryIndex=oldFlows.open.steps.findIndex(s=>s.to==='repo_market'&&s.fn==='open_position');
oldFlows.open.steps.splice(marketEntryIndex+1,0,
 prepStep('repo_market','participant_registry','can_borrow','participant: holder, asset: collateral','공개 조회','지정 차입자가 있으면 holder 일치를 먼저 확인한 뒤 현재 진입 자격을 검사합니다.','Router 사전 검사 외에도 Market 자체에서 진입 정책을 적용합니다.'),
 prepStep('participant_registry','permission_adapter','is_eligible','participant: holder, asset: 기초 SAC','공개 조회','지분은 기초 SAC로 해석합니다. 공급자 주소는 배포 시 고정입니다.','생성 당시 자격으로 현재 검사를 대신하지 않습니다.'),
 prepStep('permission_adapter','collateral','authorized','id: holder · 기초 SAC','공개 조회','미승인·조회 실패이면 Ineligible로 대출 개시 전체를 취소합니다.','승인된 경우 기존 만기·담보 배정·최소 채무 검사로 이어집니다.')
);
// 마켓 생성과 차입 시 역할별 자격 검사 순서를 표시함
for(const f of walkthroughs){
 f.steps=f.steps.flatMap(s=>{
  if(s.to!=='participant_registry'||!['can_lend','can_borrow'].includes(s.fn))return [s];
  const pause={...prepStep('participant_registry','participant_registry','openings_paused','Registry 내부 저장 상태','공개 조회','if true → Paused 오류로 종료. 이후 자격 공급자는 호출하지 않습니다.','중지 여부를 자격 검사보다 먼저 확인합니다.',s.tx),internal:true};
  const eligible={...prepStep('participant_registry','participant_registry','is_eligible',s.args,'공개 조회','pause가 false이면 현재 자격을 검사합니다. 미등록 지분은 거절하고 등록 지분은 기초 SAC로 해석합니다.','PermissionAdapter 결과가 false이거나 조회 오류이면 Ineligible입니다.',s.tx),internal:true};
  if(s.fn==='can_lend')return [s,pause,
   {...eligible,fn:'is_lender_eligible',effect:'대여자의 현금 SAC 승인만 확인합니다.',purpose:'대여자에게 KYC/KYB 기록이나 담보 승인을 요구하지 않습니다.'},
   prepStep('participant_registry','cash','authorized','id: lender','공개 조회','현금 SAC의 현재 승인 상태를 반환합니다.','미승인·조회 실패이면 마켓 생성을 거절합니다.',s.tx)];
  return [s,pause,eligible];
 });
}
// 최신 구현: Registry의 SAC 조회와 어댑터의 KYC 기록 조회를 별도 단계로 표시한다.
for(const f of walkthroughs){
 const updated=[];
 for(let i=0;i<f.steps.length;i++){
  const s=f.steps[i],next=f.steps[i+1];
  if(s.from==='participant_registry'&&s.to==='permission_adapter'&&s.fn==='is_eligible'){
   if(next?.from==='permission_adapter'&&['cash','collateral'].includes(next.to)){
    updated.push({...next,from:'participant_registry',effect:'Registry가 SAC 보유 승인을 직접 조회합니다. false 또는 조회 실패이면 거절합니다.',purpose:'발행자의 자산 보유 승인과 외부 KYC는 별도 조건입니다.'});i++;
   }
   updated.push({...s,fn:'is_address_whitelisted',effect:'참여자·기초 SAC별 온체인 KYC 기록을 읽습니다. 미등록·철회·만료·조회 실패는 거절합니다.',purpose:'SAC 승인도 통과하고 KYC 기록도 유효해야 합니다. 실제 외부 API 동기화는 미구현입니다.'});
  }else updated.push(s);
 }
 f.steps=updated;
}
walkthroughs.push({id:'kyc-sync',title:'KYC whitelist 기록 · 만료·철회',note:'외부 KYC 공급자 → 오프체인 동기화 주체 → 온체인 기록. 실제 WisdomTree API·지갑 매핑·자동 동기화 서비스는 아직 없습니다. 아래는 기록 인터페이스입니다.',steps:[
 prepStep('user','permission_adapter','set_approval','participant, 기초 SAC, valid_until: 미래 Unix 초','고정 updater.require_auth()','참여자·자산별 KYC 승인과 만료 시각을 저장하고 이벤트를 남깁니다.','외부 공급자의 최신 결과를 확인하는 책임은 updater에 있습니다.'),
 prepStep('participant_registry','permission_adapter','is_address_whitelisted','participant, 기초 SAC','공개 조회','현재 시각 < valid_until인 승인 기록만 통과합니다.','TTL을 연장해도 KYC 만료 시각은 변하지 않습니다.',2),
 prepStep('user','permission_adapter','revoke','participant, 기초 SAC','고정 updater.require_auth()','승인 기록을 삭제하고 다음 조회부터 거절합니다.','동기화 장애 시 철회 반영이 지연될 수 있으므로 운영 유효기간·재시도 정책이 필요합니다.',3)
]});
// 현재 정책: 생성 기간, 첫 차입자 고정, 예치 만기 경계를 표시한다.
marketSetup.steps.find(s=>s.from==='user'&&s.to==='market_factory').effect+=' max_term이 0이면 생성 불가이며 미래 만기와 최대 기간을 검사합니다. 0 < apr ≤ max_apr를 검사하고 지정 차입자가 대여자와 동일 주소이면 거부합니다.';
for(const f of walkthroughs)for(const s of f.steps){
 if(s.to==='lending_vault'&&s.fn.includes('__constructor')){s.effect+=' RepoMarket과 같은 만기·금리·이자 기준·수수료율을 저장합니다.';}
 if(s.to==='lending_vault'&&['deposit','mint'].includes(s.fn))s.effect+=' 정확한 만기부터 Matured로 거절하며 max_deposit/max_mint는 0입니다. Market 역호출 없이 저장된 만기를 검사합니다.';
 if(s.to==='repo_market'&&s.fn==='open_position')s.effect+=' 첫 차입은 지급 직전 현금 × min_first_draw_bps / 10,000(올림) 이상이어야 합니다. 공개 마켓은 첫 성공 차입자로 고정합니다. 후속 최종 검사 실패 시 고정도 취소되며 상환 후에는 유지됩니다.';
}
walkthroughs.find(f=>f.id==='configure-protocol').steps.unshift(prepStep('user','protocol_config','set_max_term','max_term: 운영자가 정한 최대 기간(초)','admin.require_auth()','양수만 허용합니다. 미설정 0에서는 신규 시장을 만들 수 없습니다.','설정 변경은 새 시장에만 적용하며 기존 만기는 유지합니다.'));
walkthroughs.find(f=>f.id==='configure-protocol').steps.unshift(prepStep('user','protocol_config','set_max_apr','max_apr: 운영자가 정한 금리 상한(bps)','admin.require_auth()','양수만 허용하며 초기값 0에서는 신규 생성이 차단됩니다.','기존 시장의 금리는 유지합니다.'));
// 초기 운영 → 정책 설정 → 자격 준비 → 마켓 생성 순서로 표시한다.
const deploymentFlow={id:'deploy-protocol',title:'프로토콜 초기 배포 · Registry → Factory 승인',note:'최초 배포 순서입니다. 연결 주소는 미리 계산해 준비하고 실제 계약 배포는 MarketRegistry부터 시작합니다. 아래 배포·승인은 별도 거래이며 전체가 하나의 원자적 거래는 아닙니다. 기존 ABI·저장 구조와 호환되지 않으므로 이번 변경은 새 계약을 배포해야 합니다. 기존 콘솔 bootstrap의 전체 ABI 전환은 Task #10의 잔여 작업입니다.',steps:[
 prepStep('user','market_registry','배포 · __constructor','admin_address, factory_delay: 양수 초','admin_address.require_auth()','Factory 승인과 마켓 기록을 관리할 중앙 Registry를 먼저 배포합니다.','아직 승인된 Factory와 등록된 마켓은 없습니다.',1),
 prepStep('user','protocol_config','배포 · __constructor','admin_address, max_depth','관리자 승인','전역 정책 계약을 배포합니다. max_term·max_apr 초기값은 0입니다.','실제 정책값은 다음 흐름에서 설정합니다.',2),
 prepStep('user','permission_adapter','배포 · __constructor','updater, upgrade_admin','updater.require_auth()','KYC 기록 담당자와 코드 관리자를 지정함','실제 외부 KYC API 동기화 운영은 별도입니다.',3),
 prepStep('user','participant_registry','배포 · __constructor','admin, 예측한 Factory 주소, PermissionAdapter 주소','admin.require_auth()','신규 진입 pause·SAC 승인·KYC 조회 연결을 준비합니다.','MarketRegistry의 Factory 승인과 참여자 자격은 별개입니다.',4),
 prepStep('user','repo_router','배포 · __constructor','예측한 Factory 주소, ParticipantRegistry, 예측한 CVFactory 주소','배포 트랜잭션 서명','대출 개시를 묶어 실행할 Router를 배포합니다.','순환 연결 주소는 배포 전 예측하여 일치시킵니다.',5),
 prepStep('user','collateral_vault_factory','배포 · __constructor','CV WASM 해시, Router, 예측한 MarketFactory 주소','배포 트랜잭션 서명','담보 볼트 배포 계약을 준비합니다.','아직 보유자의 CollateralVault를 만드는 단계는 아닙니다.',6),
 prepStep('user','fixed_price_adapter','배포 · __constructor','예측한 Factory 주소, 허용 SAC 목록','배포 트랜잭션 서명','기초 SAC와 현금의 고정 평가 계약을 준비합니다.','현재는 NAV API가 아닌 고정 평가입니다.',8),
 prepStep('user','market_factory','배포 · __constructor','Router, ParticipantRegistry, CVFactory, ProtocolConfig, MarketRegistry, Market/LV WASM 해시, base_assets, code_admin','배포 트랜잭션 서명','앞서 배포한 Registry를 고정 연결하여 Factory를 배포합니다.','Factory를 배포한 것만으로 신규 마켓을 생성할 권한이 생기지 않습니다.',9),
 prepStep('user','market_registry','bootstrap_factory','factory: 실제 배포된 MarketFactory 주소','admin.require_auth()','최초 1회에 한해 대기 없이 Factory를 승인합니다.','이미 최초 승인을 사용했다면 별도의 Factory 승인 관리 흐름에서 propose → 대기 → accept를 사용합니다.',10)
]};
deploymentFlow.steps.forEach((s,i)=>s.tx=i+1);
const factoryGovernance={id:'factory-governance',title:'Factory 추가 승인·취소',note:'초기 bootstrap 이후의 운영 흐름입니다. 제안만으로는 승인되지 않습니다. 취소 후 재승인도 대기해야 하며 기존 마켓 기록·상환·환매는 유지됩니다.',steps:[
 prepStep('user','market_registry','propose_factory','factory: 배포된 새 Factory','admin.require_auth()','ready_at = 현재 시각 + factory_delay를 기록합니다.','대기 시간은 Registry 배포 시 지정한 불변 값입니다.',1),
 prepStep('user','market_registry','accept_factory','factory','admin.require_auth()','ready_at 이상일 때 승인합니다. 그 전에는 거부합니다.','시간 경과만으로 자동 승인되지는 않습니다. 관리자가 승인 거래를 제출합니다.',2),
 prepStep('user','market_registry','revoke_factory','factory: 승인된 Factory','admin.require_auth()','필요 시 승인을 즉시 취소하여 신규 생성·등록을 차단합니다.','이 단계는 정상 생성의 필수 단계가 아닌 운영상 선택입니다. 기존 등록은 삭제하지 않습니다.',3),
 prepStep('user','market_registry','cancel_factory_proposal','factory: 아직 승인하지 않은 별도 제안','admin.require_auth()','진행 중인 제안을 취소할 때 사용합니다.','승인 완료된 Factory 취소는 revoke_factory를 사용합니다. 별도 선택 경로입니다.',4)
]};
marketSetup.steps.splice(1,0,prepStep('market_factory','market_registry','is_factory','factory: 현재 Factory','공개 조회','미승인 Factory는 마켓 배포 전에 거부합니다.','신규 진입 pause와 별개의 배포 권한 검사입니다.'));
// 등록은 배포 트랜잭션 안에서 수행하며, SAC 관리자 승인(TX 2)보다 먼저다.
const cashApprovalIndex=marketSetup.steps.findIndex(s=>s.to==='cash'&&s.fn==='set_authorized');
marketSetup.steps.splice(cashApprovalIndex,0,prepStep('market_factory','market_registry','register','factory, market','Factory 직접 호출 권한','승인을 재확인하고 배포된 Market/LV 연결·하위 마켓·깊이를 검증한 뒤 등록합니다. 실패하면 Market/LV 배포도 취소됩니다.','배포와 등록은 TX 1로 묶입니다. 현금 SAC 발행자 승인은 이후 별도 TX 2입니다.'));
marketSetup.steps.find(s=>s.to==='lending_vault'&&s.fn.includes('__constructor')).effect='시장 전용 LendingVault를 배포하고 RepoMarket과 연결합니다. 공식 등록은 다음 Registry.register 단계에서 수행합니다.';
marketSetup.steps.find(s=>s.to==='protocol_config'&&s.fn==='policy').effect=[
 'max_term: 만기가 현재 원장 시각보다 미래이고, 남은 기간이 max_term 이내인지 검사합니다.',
 'max_apr: 신청 금리가 0 < apr ≤ max_apr인지 검사합니다.',
 '최대 재담보 깊이: 새 마켓의 단계가 max_rehypothecation_depth 이하이며 구현 상한 3단계 이내인지 검사합니다.',
 'revision: 조회한 정책 버전을 확인합니다. 버전 자체를 금리·만기의 통과 조건으로 사용하지 않습니다.',
 'fee_bps: 프로토콜 수수료율을 생성 시 고정하고, 상환 시 이자에 적용합니다.',
 'fee_recipient: 수수료 수령 주소를 생성 시 고정하고, 상환 시 수수료를 전송합니다.'
];
// 항목별 설명은 목록으로 표시하고 기존 단일 설명은 문단으로 유지한다.
function renderEffect(value){
 const items=(Array.isArray(value)?value:[value]).flatMap(text=>String(text??'').split(/(?<=[.!?])\s+(?=[가-힣A-Za-z0-9])/)).filter(Boolean);
 return `<ul class="explanation-list">${items.map(item=>{item=item.replace(/[.]$/, '');const i=item.indexOf(': ');return `<li>${i>0&&i<65?`<strong>${esc(item.slice(0,i))}</strong>: ${esc(item.slice(i+2))}`:esc(item)}</li>`;}).join('')}</ul>`;
}
marketSetup.steps.find(s=>s.to==='protocol_config'&&s.fn==='lending_policy').effect=[
 'asset: ProtocolConfig에 대출 자산 정책이 등록되어 있어야 함. 미등록이면 거부',
 'min_debt: 0보다 큰 현금 최소 단위 정수. 첫 차입 원금이 이 값 이상이어야 함. 추가 차입에는 재적용하지 않음',
 'day_count_basis: 360 또는 365만 허용. 이자 계산의 연간 일수로 사용하며 365는 ACT/365 Fixed',
 '정책 적용: 생성 시 Market 조건에 저장. 이후 관리자 변경은 기존 마켓에 소급하지 않음'
];
marketSetup.note='먼저 Registry·연결 계약·Factory 배포, Factory 승인, ProtocolConfig 정책과 참여자 자격을 준비합니다. 아래 TX 1에서 검사 → Market/LV 배포 → Registry 등록을 원자적으로 실행합니다. 이후 필요한 SAC 수령 승인은 발행자가 별도 처리합니다.';
const configFlow=walkthroughs.find(f=>f.id==='configure-protocol');
const kycFlow=walkthroughs.find(f=>f.id==='kyc-sync');
const remainingFlows=walkthroughs.filter(f=>!['configure-protocol','kyc-sync'].includes(f.id));
walkthroughs.splice(0,walkthroughs.length,deploymentFlow,configFlow,kycFlow,...remainingFlows,factoryGovernance);
walkthroughs.forEach((f,i)=>{f.title=`${i+1}. ${f.title.replace(/^\d+\.\s*/, '')}`;});
const lowerCheckIndex=marketSetup.steps.findIndex(s=>s.to==='repo_market'&&s.fn.includes('__constructor'));
marketSetup.steps.splice(lowerCheckIndex,0,prepStep('market_factory','repo_market','config() · 하위 RepoMarket 설정 조회','collateral_market = Some(마켓 A)일 때만 실행; None이면 건너뜀','공개 조회 · 사용자 추가 서명 없음','마켓 A의 LendingVault 지분을 담보로 새 마켓 B를 만들 때, 기존 A의 config()를 읽습니다. ProtocolConfig 정책 조회와 다른 호출이며 새 마켓을 배포하는 단계도 아닙니다.','Factory는 등록된 A의 실제 LV 지분인지, Router·대여 자산·만기·기초 담보 출처가 같은지 검사합니다. B의 borrow_ltv는 A보다 낮고 ProtocolConfig 단계별 상한 이하여야 합니다. 상위 collateral은 기초 SAC가 아닌 A의 LV 주소이며 깊이도 정책 한도(최대 3) 이하여야 합니다.'));
marketSetup.steps.find(s=>s.to==='market_registry'&&s.fn==='register').effect+=' Registry도 하위 마켓의 Router·대여 자산·만기 일치와 낮은 LTV를 재검사합니다.';
// NAV는 담보 가치 환산과 분리된 예치·차입 진입 검사다. 모든 단계에서 최하단 정책을 사용한다.
for(const id of ['cash-deposit','delegated-deposit']){
 const f=walkthroughs.find(f=>f.id===id),i=f.steps.findIndex(s=>s.to==='lending_vault'&&s.fn==='deposit');
 const tx=f.steps[i].tx;
 f.steps.splice(i+1,0,
  prepStep('lending_vault','market_factory','can_receive','asset: LendingVault, recipient: lender','공개 조회','마켓에 등록된 대여자와 현금 자산을 확인합니다.','지분 수령에 적용할 자격을 결정합니다.',tx),
  prepStep('market_factory','participant_registry','is_lender_eligible','lender, cash','공개 조회','고정 대여자는 현금 SAC 승인만 검사합니다.','담보나 KYC/KYB 승인으로 현금 미승인을 대체할 수 없습니다.',tx),
  prepStep('participant_registry','cash','authorized','id: lender','공개 조회','현금 SAC의 승인 여부를 읽습니다.','승인이 없으면 지분 발행을 거절합니다.',tx),
  prepStep('lending_vault','price_feed_adapter','get_price','최하단에서 상속한 NAV 어댑터','공개 조회','from == receiver == lender, 만기·수령 자격 검사 후 NAV를 조회합니다. NAV >= floor여야 현금을 받고 지분을 발행합니다.','NAV 장애는 예치·발행 및 첫/추가 차입을 차단하며 상환·환매·담보 보충은 유지합니다.',tx),
  prepStep('price_feed_adapter','nav_feed','base / decimals / lastprice','feed_asset: 배포 시 지정한 자산 식별자','온체인 조회 · HTTP 호출 없음','USD 기준·정밀도·네트워크를 확인하고 양수 가격·관측 시각·미래 시각 아님·max_age 이내를 검사합니다. 누락·실패·오래된 값은 거부합니다.','7자리 USD NAV로 정규화합니다. 피드 가격 정밀도와 SAC 토큰 정밀도는 별개입니다.',tx));
}
const navDeployIndex=deploymentFlow.steps.findIndex(s=>s.to==='market_factory');
deploymentFlow.steps.splice(navDeployIndex,0,prepStep('user','price_feed_adapter','배포 · __constructor','collateral, feed, feed_asset, network_id, decimals, max_age','배포 운영자','실제 온체인 피드 주소·식별자·USD 기준·허용 경과 시간 max_age(60~259,200초)를 고정합니다. 가격을 직접 입력하는 API는 없습니다.','현재 로컬 검증의 외부 피드는 대역입니다. 운영 피드 지원 여부는 별도 확인합니다.'));
deploymentFlow.steps.forEach((s,i)=>s.tx=i+1);
configFlow.steps.push(prepStep('user','protocol_config','set_nav_policy','asset: 기초 담보, policy: { adapter, floor: USD 7자리 }','admin.require_auth()','등록 담보와 동일 자산의 NAV 어댑터·양수 하한을 설정합니다. 미설정이면 새 기초 시장 생성을 거부합니다.','새 기초 시장에 고정합니다. 상위 시장은 최하단 정책을 상속하며 기존 시장에는 소급하지 않습니다.'));
configFlow.steps.find(s=>s.fn==='set_lending_asset').effect=[
 'asset: 실제 대출용 SAC 주소인지 검사',
 'min_debt: 0 초과. 토큰 최소 단위로 지정',
 'day_count_basis: 360 또는 365',
 '상태 변경: 자산 정책 저장 및 revision 증가'
];
const navLookupIndex=marketSetup.steps.findIndex(s=>s.to==='repo_market'&&s.fn.includes('__constructor'));
marketSetup.steps.splice(navLookupIndex,0,
 prepStep('market_factory','protocol_config','nav_policy(base_collateral) · 기초 시장만','collateral_market = None일 때 실행; Some이면 다음 상속 경로 사용','공개 조회','관리자가 등록한 기초 담보의 NAV 어댑터 주소와 floor를 읽습니다. 정책 미설정이면 생성을 거부합니다.','두 NAV 조회 경로는 선택 분기입니다. 여기서는 실제 NAV 가격을 읽지 않으며 새 LendingVault에 정책을 고정합니다.'),
 prepStep('market_factory','lending_vault','nav_policy() · 하위 LendingVault 정책 상속','collateral_market = Some(마켓 A)일 때만 실행; 조회 대상은 기존 A의 LV','공개 조회','기존 하위 LV에 저장된 NAV 어댑터·floor를 새 상위 LV에 복사합니다. 단계마다 상속하므로 최하단 정책이 유지됩니다.','예치할 때는 각 LV가 상속된 어댑터를 직접 호출합니다. 하위 마켓 체인을 매번 순회하지 않으며 ProtocolConfig 변경도 기존 정책에 소급하지 않습니다. 최신성·floor 검사는 deposit/mint와 매 차입에서 수행합니다.')
);
// 차입별 NAV 검사를 실제 지급 전 하위 호출로 표시한다. 추가 차입도 같은 경로다.
for(const f of walkthroughs){
 const expanded=[];
 for(const s of f.steps){
  expanded.push(s);
  if(s.to==='repo_market'&&s.fn==='open_position'){
   const tx=s.tx;
   expanded.push(
    {...prepStep('repo_market','repo_market','navAboveFloor · 내부 검사','현재 Market의 기초 NAV 정책','Market 내부 검사 · 추가 서명 없음','매 첫·추가 차입에서 NAV 조건을 확인합니다. false이면 NavUnavailable로 거래 전체를 취소합니다.','예치 이후 가격이 악화된 상태에서 차입하는 것을 막습니다.',tx),internal:true},
    prepStep('repo_market','lending_vault','nav_policy','현재 Market의 LendingVault','공개 조회','최하단에서 상속하여 이 LV에 고정한 NAV 어댑터·floor를 읽습니다.','하위 Market 체인을 재귀 조회하지 않습니다.',tx),
    prepStep('repo_market','price_feed_adapter','get_price','LV 정책의 adapter 주소','공개 조회','가격이 양수이고 floor 이상이어야 차입을 허용합니다. 가격 조회 오류도 차입 거부로 처리합니다.','건전성 검사·상환·보충·출금에는 이 NAV 게이트를 적용하지 않습니다.',tx),
    prepStep('price_feed_adapter','nav_feed','base / decimals / lastprice','feed_asset: 최하단 기초 담보 식별자','온체인 조회','USD 기준·정밀도·네트워크·양수 가격·관측 시각·최신성을 확인합니다.','고정 1:1 담보 환산과 별개인 진입 조건입니다.',tx)
   );
  }
 }
 f.steps=expanded;
}
walkthroughs.push({id:'share-valuation',title:'LV 지분 평가 · 현재 채무와 수수료',note:'조회 호출의 예시입니다. LV 지분 S는 13자리, 반환 현금 A는 7자리 최소 단위입니다. 현금+만기 P2가 아닌 내부 현금+현재 발생 총채무-발생 이자 수수료를 사용합니다. 원금·가중 시각은 LV가 보관하며 Market 역호출은 없습니다.',steps:[
 prepStep('user','fixed_price_adapter','quote','asset: 등록 LV 지분, cash: 허용 현금 SAC, amount: S (13자리)','공개 조회','직하위 LV 지분의 현금 가치를 조회합니다.','담보 가치 조회이며 NAV floor 검사·청산 실행이 아닙니다.'),
 prepStep('fixed_price_adapter','market_factory','asset_config','asset: LV 지분 주소','공개 조회','등록된 LendingShare인지 확인합니다. 미등록 지분은 UnsupportedAsset입니다.','임의 토큰을 정식 LV 지분으로 평가하지 않습니다.'),
 prepStep('fixed_price_adapter','lending_vault','query_asset / convert_to_assets','shares: S (13자리)','공개 조회','LV 현금 자산이 허용 목록에 있어야 합니다. 직하위 LV에서 내림한 현금 수량을 받습니다.','기초 SAC와 현금의 1:1 정책을 적용할 수 있는지 확인합니다.'),
 {...prepStep('lending_vault','lending_vault','totalBorrows / accruedFees · 내부 계산','원금, 원금×실행 시각, apr, year_basis_days, fee_bps, maturity','내부 계산 · 별도 서명 없음','만기까지만 발생한 전체 이자를 내림하고 이자 수수료도 내림합니다. 총자산은 내부 현금+현재 총채무-수수료입니다. 직접 기부는 제외합니다.','Market.debtOf 개별 올림과 LV 총자산 평가 내림을 구분합니다.'),internal:true},
 {...prepStep('lending_vault','lending_vault','지분→현금 · 내부 환산','floor(S × (total_assets+1) / (total_supply+10^6))','내부 계산','가상 자산 1·가상 지분 10^6과 U256 곱셈을 사용하여 7자리 현금 수량을 반환합니다.','offset 6에 따른 지분 13자리 단위를 반영합니다.'),internal:true}
]});
// 사용자 거래와 운영 주체의 행위를 별도 영역으로 분리한다.
const adminIds=new Set(['deploy-protocol','configure-protocol','kyc-sync','factory-governance','issuer-freeze','issuer-clawback']);
const adminFlows=walkthroughs.filter(f=>adminIds.has(f.id));
const ttlSteps=configFlow.steps.filter(s=>s.fn==='keep_alive');
configFlow.steps=configFlow.steps.filter(s=>s.fn!=='keep_alive');
configFlow.title='ProtocolConfig 정책·상한 설정';
configFlow.steps.forEach((s,i)=>s.tx=i+1);
adminFlows.splice(2,0,{id:'asset-authorization',title:'자산 발행자 · 수령 승인',note:'SAC 발행자 권한이 필요한 별도 운영입니다. Radius 프로토콜 관리자 권한과 같다고 가정하지 않습니다. 승인 대상 주소는 배포 후 또는 배포 전 계산하여 준비하고 예치 전에 승인합니다.',steps:[
 prepStep('user','cash','set_authorized','id: 현금 수령 계정 또는 LendingVault, authorize: true','현금 SAC 관리자','승인이 필요한 현금 자산의 수령 주소를 승인합니다.','Factory 승인이 현금 SAC 승인을 대신하지 않습니다.'),
 prepStep('user','collateral','set_authorized','id: 차입자 또는 CollateralVault, authorize: true','담보 SAC 관리자','승인이 필요한 담보 자산의 수령 주소를 승인합니다.','담보 예치 전에 발행자 승인을 준비합니다.',2)
]});
adminFlows.push({id:'pause-entries',title:'신규 진입 중지·재개',note:'ParticipantRegistry 관리자만 변경합니다. Factory 배포 권한의 취소와 별개이며 기존 채무 상환을 막는 정책이 아닙니다.',steps:[
 prepStep('user','participant_registry','pause_openings','paused: true','admin.require_auth()','신규 마켓 생성과 차입을 중지하면 can_lend와 can_borrow 모두 Paused를 반환합니다.','사고 대응을 위한 운영 기능입니다.'),
 prepStep('user','participant_registry','pause_openings','paused: false','admin.require_auth()','관리자가 판단하여 신규 진입을 재개합니다.','자격·금리·LTV 등 나머지 검사는 계속 적용됩니다.',2)
]});
adminFlows.push({id:'ttl-maintenance',title:'운영자 · TTL 유지',note:'정책 변경과 별개인 유지보수입니다. 호출 자체는 공개이며 실제 Keeper 주기 실행과 비용 지급 설정은 후속 운영 작업입니다.',steps:ttlSteps});
walkthroughs.push({id:'cv-share-accounting',title:'CV 지분 발행·잠금·환매',note:'repo-market v0.0.1의 비양도성 지분 모델을 적용함 · 각 단계는 별도 거래 예시 · 상환은 만기 이후 · CV redeem과 LV redeem은 구분',steps:[
 prepStep('user','collateral_vault','deposit','amount: 기초 자산 수량','owner 승인','실제 담보 수령 후 내림 환산한 rcVAULT 지분 발행 · 0지분 거부','예치 담보의 비례 청구권을 기록함'),
 prepStep('repo_router','collateral_vault','lock','market: M, amount: 기초 자산 수량','Router + owner 승인','필요한 CV 지분을 올림 환산해 마켓별로 잠금','중복 사용·잠금 지분 출금 방지',2),
 prepStep('repo_market','collateral_vault','allocation','market: M','공개 조회','잠금 지분의 현재 기초 자산 환산액을 내림 조회 · 기부·회수 반영','Market 건전성 검사에 사용',2),
 prepStep('repo_market','collateral_vault','unlock','market: M','해당 Market 승인','전액 상환 후 잠금 지분을 자유 지분으로 전환 · 토큰 전송 없음','상환 후 담보 회수 준비',3),
 prepStep('user','repo_router','redeem','holder: H, market: M, amount: CV 지분 수량','holder 승인','등록 시장과 CV 출처 확인','최종 검사를 포함한 CV 지분 환매',4),
 prepStep('repo_router','collateral_vault','redeem','amount: CV 지분 수량','Router + owner 승인','자유 지분 소각 · 내림 환산한 담보 반환','CV 지분을 실제 자산으로 회수',4),
 prepStep('repo_router','repo_market','check_account_status','holder: H, 관련 마켓 전체','Router 최종 검사','채무가 남으면 건전성 검사 · 실패 시 지분 소각과 토큰 전송 전체 취소','CV 호출 종료 후 검사하여 재진입 회피',4)
]});
// 기본 예치·차입·상환 흐름에도 CV 지분의 발행/잠금/소각을 표시함
for(const flow of walkthroughs){
 if(flow.id==='cv-share-accounting') continue;
 for(const st of flow.steps){
  if(st.to!=='collateral_vault') continue;
  const effects={
   deposit:'기초 담보 수취 후 비양도성 rcVAULT 지분을 내림 발행 · owner 지분/공급/자유 지분 증가 · 0지분 예치 거부',
   lock:'amount는 기초 자산 수량 · 필요한 CV 지분을 올림 환산해 마켓별로 잠금 · 자유 지분 감소',
   unlock:'해당 마켓 잠금 CV 지분을 자유 지분으로 전환 · 지분 소각이나 토큰 인출은 수행하지 않음',
   withdraw:'amount는 기초 자산 수량 · 필요한 자유 CV 지분 올림 소각 후 담보 지급 · Router 최종 검사 실패 시 소각과 지급 전체 취소',
   allocation:'잠금 CV 지분을 현재 기초 자산 수량으로 내림 환산 · 기부/회수 반영'
  };
  if(effects[st.fn]) st.effect=effects[st.fn];
 }
}
const participantFlows=walkthroughs.filter(f=>!adminIds.has(f.id));
walkthroughs.splice(0,walkthroughs.length,...participantFlows);
for(const f of walkthroughs){
 f.steps=f.steps.filter(s=>!(s.from==='user'&&['cash','collateral'].includes(s.to)&&s.fn==='set_authorized'));
 const txOrder=[...new Set(f.steps.map(s=>s.tx))];
 f.steps.forEach(s=>s.tx=txOrder.indexOf(s.tx)+1);
 if(['create-market','create-collateral'].includes(f.id))f.note+=' 필요한 SAC 수령 승인은 아래 관리자 운영 흐름에서 발행자가 별도로 준비합니다.';
}
for(const flows of [walkthroughs,adminFlows])flows.forEach((f,i)=>{f.title=`${i+1}. ${f.title.replace(/^\d+\.\s*/, '')}`;});
const actorName=s=>s.from!=='user'?mapNames[s.from]:s.fn==='keep_alive'?'운영자 / Keeper':s.auth.includes('SAC 관리자')?'자산 발행자 관리자':s.auth.includes('updater')?'KYC updater':s.auth.includes('admin')||s.auth.includes('관리자')?'관리자 · Radius / 지정 기관':s.fn.includes('__constructor')?'배포 운영자':'참여자 · 대여자 / 차입자';
const flowIndex=id=>walkthroughs.findIndex(f=>f.id===id);
const mapNames={...Object.fromEntries(D.contracts.map(c=>[c.id,c.name])),user:'참여자 · 대여자 / 차입자',cash:'현금 SAC',collateral:'담보 토큰 / LV 지분',nav_feed:'외부 온체인 NAV 피드'};
Object.assign(coords,{user:[55,30],collateral:[370,650],cash:[685,650],nav_feed:[55,650]});
// Token and participant endpoints are not additional Radius contracts.
for(const id of ['user','collateral','cash','nav_feed']){
 const [x,y]=coords[id];$('#nodes').insertAdjacentHTML('beforeend',`<g class="endpoint" data-endpoint="${id}" transform="translate(${x},${y})"><rect width="190" height="65" rx="12"/><text x="12" y="37">${mapNames[id]}</text></g>`);
}
$('#edges').insertAdjacentHTML('beforeend','<path id="call-edge" marker-end="url(#arrow)"/>');
// Labels sit above the node layer so the active function remains readable.
$('.diagram svg').insertAdjacentHTML('beforeend','<g id="call-label" aria-label="현재 함수 호출"><rect rx="9"/><text class="call-function" text-anchor="middle" y="-5"></text><text class="call-authority" text-anchor="middle" y="17"></text><title></title></g>');
const authorityLabel=s=>s.internal?'컨트랙트 내부 처리 · 별도 서명 없음':s.approvalTree?'대여자: deposit + transfer 승인':s.fn==='approve'?'lender 서명 → operator allowance':s.fn==='deposit'&&s.to==='collateral_vault'?'owner.require_auth() · 소유자 승인':s.fn==='deposit'?(s.args.includes('operator: operator')?'lender + operator 승인':'소유자 승인 (require_auth)'):s.fn==='transfer_from'?'operator 승인 + allowance 차감':s.auth.startsWith('공개 조회')?'별도 조회 서명 불필요':s.auth.split(' — ')[0].split(' · ')[0];
let mapFlow=0,mapStep=0,mapTimer=null;
function stopMap(){clearInterval(mapTimer);mapTimer=null;$('#map-play').textContent='▶ 자동 재생';$('#map-play').setAttribute('aria-pressed','false');}
function renderMap(){
 const f=walkthroughs[mapFlow],s=f.steps[mapStep];
 $('#map-flow').value=String(mapFlow);
 $('#map-note').innerHTML=renderEffect(f.note);
 $('#map-progress').textContent=`${f.title} · 거래 ${s.tx} · ${mapStep+1} / ${f.steps.length}`;
 $('#map-prev').disabled=mapStep===0;$('#map-next').disabled=mapStep===f.steps.length-1;
 $('#map-steps').innerHTML=f.steps.map((v,i)=>`<button class="map-step ${i===mapStep?'active':''}" aria-current="${i===mapStep?'step':'false'}" data-index="${i}"><span>${i<mapStep?'✓':i+1}</span><div><small>TX ${v.tx} · ${esc(mapNames[v.to])}</small><b>${esc(v.fn)}</b></div></button>`).join('');
 document.querySelectorAll('.node,.endpoint').forEach(n=>{const id=n.dataset.id||n.dataset.endpoint;n.classList.toggle('calling',id===s.from);n.classList.toggle('receiving',id===s.to);});
 document.querySelectorAll('.edge').forEach(n=>n.classList.remove('active'));
 const [x,y]=coords[s.from],[xx,yy]=coords[s.to];
 const horizontal=y===yy, forward=xx>x, down=yy>y;
 const height=id=>['user','cash','collateral','nav_feed'].includes(id)?65:82;
 $('#call-edge').setAttribute('d',s.internal?`M${x+190} ${y+20}H${x+265}V${y+110}H${x+95}V${y+82}`:horizontal?`M${x+(forward?190:0)} ${y+40}L${xx+(forward?0:190)} ${yy+40}`:`M${x+95} ${y+(down?height(s.from):0)}L${xx+95} ${yy+(down?0:height(s.to))}`);
 const path=$('#call-edge'),mid=path.getPointAtLength(path.getTotalLength()/2);
 const label=$('#call-label'),functionText=label.querySelector('.call-function'),authorityText=label.querySelector('.call-authority');
 functionText.textContent=`${mapStep+1}. ${s.fn}${s.internal?'':'(…)'}`;
 authorityText.textContent=authorityLabel(s);
 label.querySelector('title').textContent=`${mapNames[s.from]} → ${mapNames[s.to]}\n${s.fn}(${s.args})\n${s.auth}`;
 const width=Math.max(functionText.getComputedTextLength(),authorityText.getComputedTextLength())+28;
 const cx=Math.max(width/2+8,Math.min(1210-width/2-8,mid.x));
 label.setAttribute('transform',`translate(${cx},${mid.y-16})`);
 const rect=label.querySelector('rect');rect.setAttribute('x',String(-width/2));rect.setAttribute('y','-26');rect.setAttribute('width',String(width));rect.setAttribute('height','54');
 $('#map-call').innerHTML=`<span class="badge">TX ${s.tx} · ${s.internal?'내부 처리':'호출'} ${mapStep+1}</span><p class="map-route">${esc(mapNames[s.from])}<br><strong>↓ ${esc(s.fn)}</strong><br>${esc(mapNames[s.to])}</p><h3>${s.internal?'처리하는 자산·지분':'전달 인자'}</h3><pre>${esc(s.args.split(', ').join('\n'))}</pre><h3>필요 승인 / 권한</h3>${renderEffect(s.auth)}${s.approvalTree||(s.to==='lending_vault'&&s.fn==='deposit')?lenderAuthExplanation:''}${s.approvalTree?`<details class="approval-detail" open><summary>호출 트리란? · 이번에 승인하는 내용</summary><pre>${esc(s.approvalTree)}</pre>${renderEffect(s.approvalMeaning)}</details><details class="approval-detail" open><summary>SAC가 실제로 검사하는 항목</summary><ul>${s.tokenChecks.map((t,i)=>`<li>${esc(t)}${i===0?`<p><strong>lender 승인이란?</strong><br>${esc(s.lenderApproval)}</p>${renderEffect(s.lenderApprovalExtra)}`:''}</li>`).join('')}</ul><p class="small">현재 발행 현금 자산의 일반 계정 → Vault 예시입니다. XLM이나 발행자 자체가 보내고 받는 경우에는 일부 규칙이 다릅니다. <a href="https://github.com/stellar/stellar-protocol/blob/master/core/cap-0046-06.md" target="_blank" rel="noreferrer">SAC 명세 ↗</a></p></details>`:''}${connectorExplanation(s)}<h3>왜 필요한 호출인가?</h3>${renderEffect(s.purpose)}<h3>검사와 상태 변화</h3>${renderEffect(s.effect)}<p class="small">설명용 호출 경로 · 실제 실행/승인 결과가 아닙니다.</p>`;
 // Keep the lower flow section useful without a competing playback state.
 $('#flowtitle').textContent=f.title;$('#flowtext').innerHTML=`<h3>${esc(s.fn)}</h3>${connectorExplanation(s)}<h4>왜 필요한 호출인가?</h4>${renderEffect(s.purpose)}<h4>검사와 상태 변화</h4>${renderEffect(s.effect)}`;
 $('#signature').textContent=f.steps.map((v,i)=>`${i===mapStep?'▶':' '} TX ${v.tx} ${mapNames[v.from]} → ${mapNames[v.to]}.${v.fn}\n  승인: ${v.auth}`).join('\n');
 if(D.contracts.some(c=>c.id===s.to))select(s.to);
 if(mapStep===f.steps.length-1)stopMap();
}
$('#map-flow').innerHTML=walkthroughs.map((f,i)=>`<option value="${i}">${f.title}</option>`).join('');
$('#map-flow').onchange=e=>{stopMap();mapFlow=+e.target.value;mapStep=0;renderMap();};
$('#map-prev').onclick=()=>{stopMap();mapStep=Math.max(0,mapStep-1);renderMap();};
$('#map-next').onclick=()=>{stopMap();mapStep=Math.min(walkthroughs[mapFlow].steps.length-1,mapStep+1);renderMap();};
$('#map-reset').onclick=()=>{stopMap();mapStep=0;renderMap();};
$('#map-steps').onclick=e=>{const b=e.target.closest('[data-index]');if(b){stopMap();mapStep=+b.dataset.index;renderMap();}};
$('#map-play').onclick=()=>{if(mapTimer){stopMap();return;}if(mapStep===walkthroughs[mapFlow].steps.length-1){mapStep=0;renderMap();}$('#map-play').textContent='Ⅱ 일시 정지';$('#map-play').setAttribute('aria-pressed','true');mapTimer=setInterval(()=>{mapStep++;renderMap();},2400);};
// Pause when hidden so returning to the document does not skip the explanation.
document.addEventListener('visibilitychange',()=>{if(document.hidden)stopMap();});
renderMap();

const lendingGuide=document.createElement('div');
lendingGuide.className='panel lending-guide';
lendingGuide.innerHTML='<h3>LendingVault.deposit · 어떤 승인이 필요한가?</h3><p><b>직접 예치</b> · lender = operator<br><code>deposit [내부 from.require_auth] → CashSAC.transfer [내부 from.require_auth]</code><br>별도 approve 없이 대여자의 호출 트리 승인으로 전송합니다.</p><p><b>대리 예치</b> · lender ≠ operator<br><code>CashSAC.approve(lender, operator, A, L)</code> → <code>deposit</code> → <code>CashSAC.transfer_from</code><br>approve의 spender는 operator입니다. 예치 거래에는 lender와 operator 승인도 필요합니다.</p><div><button data-deposit-flow="cash-deposit">직접 예치 화살표 보기</button> <button data-deposit-flow="delegated-deposit">approve부터 따라가기 →</button></div>';
$('#map-steps').after(lendingGuide);
lendingGuide.onclick=e=>{const b=e.target.closest('[data-deposit-flow]');if(!b)return;stopMap();mapFlow=flowIndex(b.dataset.depositFlow);mapStep=0;renderMap();$('.map-controls').scrollIntoView({block:'start'});};

const collateralGuide=document.createElement('div');
collateralGuide.className='panel lending-guide';
collateralGuide.innerHTML='<h3>CollateralVault.deposit · 담보를 자유 잔액으로 예치</h3><p><code>owner → deposit(D) → 담보 토큰.transfer(owner, Vault, D) → balance(Vault)</code><br>deposit 내부에서 <code>owner.require_auth()</code>를 요구합니다. 토큰 전송도 소유자의 승인 트리에 포함되며, 사전 approve는 필요 없습니다.</p><p>수취 잔고를 검사한 뒤 total·free를 늘립니다. 지분 발행이나 시장별 잠금은 하지 않습니다. 담보가 하위 LendingVault 지분이면 같은 경로를 사용하되 D는 13자리 지분 최소 단위입니다. 기초 SAC 담보 D는 7자리입니다.</p><button id="show-collateral-deposit">담보 예치 화살표 보기 →</button>';
lendingGuide.after(collateralGuide);
$('#show-collateral-deposit').onclick=()=>{stopMap();mapFlow=flowIndex('collateral-deposit');mapStep=0;renderMap();$('.map-controls').scrollIntoView({block:'start'});};

// 아래 관리자 영역은 위 참여자 재생 상태와 독립적으로 탐색한다.
let adminFlow=0,adminStep=0;
function renderAdmin(){
 const f=adminFlows[adminFlow],s=f.steps[adminStep];
 $('#admin-flow').value=String(adminFlow);
 $('#admin-note').innerHTML=renderEffect(f.note);
 $('#admin-progress').textContent=`${f.title} · TX ${s.tx} · ${adminStep+1} / ${f.steps.length}`;
 $('#admin-prev').disabled=adminStep===0;
 $('#admin-next').disabled=adminStep===f.steps.length-1;
 $('#admin-route').innerHTML=`<div><small>호출 주체</small><br><strong>${esc(actorName(s))}</strong></div><span aria-hidden="true">→</span><div><small>실행 함수</small><br><strong>${esc(s.fn)}</strong></div><span aria-hidden="true">→</span><div><small>대상 계약</small><br><strong>${esc(mapNames[s.to])}</strong></div>`;
 $('#admin-steps').innerHTML=f.steps.map((v,i)=>`<button class="map-step ${i===adminStep?'active':''}" aria-current="${i===adminStep?'step':'false'}" data-index="${i}"><span>${i+1}</span><div><small>TX ${v.tx} · ${esc(mapNames[v.to])}</small><b>${esc(v.fn)}</b></div></button>`).join('');
 $('#admin-call').innerHTML=`<span class="badge">${esc(actorName(s))}</span><h3>${esc(s.fn)}</h3><pre>${esc(s.args)}</pre><h3>필요 권한</h3>${renderEffect(s.auth)}<h3>검사와 상태 변화</h3>${renderEffect(s.effect)}<h3>목적</h3>${renderEffect(s.purpose)}`;
}
$('#admin-flow').innerHTML=adminFlows.map((f,i)=>`<option value="${i}">${esc(f.title)}</option>`).join('');
$('#admin-flow').onchange=e=>{adminFlow=+e.target.value;adminStep=0;renderAdmin();};
$('#admin-prev').onclick=()=>{adminStep=Math.max(0,adminStep-1);renderAdmin();};
$('#admin-next').onclick=()=>{adminStep=Math.min(adminFlows[adminFlow].steps.length-1,adminStep+1);renderAdmin();};
$('#admin-reset').onclick=()=>{adminStep=0;renderAdmin();};
$('#admin-steps').onclick=e=>{const b=e.target.closest('[data-index]');if(b){adminStep=+b.dataset.index;renderAdmin();}};
renderAdmin();

// 출금·차입은 최종 강제 검사, 상환·보충만 하는 거래는 가격 검사 예외다.
oldFlows.repay.note += ' 출금은 Router 경유이며 변경 전후 공유 CV의 모든 관련 마켓을 검사합니다. 기존 채무도 부족하면 전체 취소합니다. 상환·보충만 하는 배치는 가격 검사 없이 허용합니다.';
