#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Render a standalone Korean architecture report from local verification evidence."""
from pathlib import Path
import html, json, re
# 기존 검증 JSON과 소스 정보를 읽어 독립 실행 가능한 한국어 HTML을 만든다. 테스트를 재실행하지 않는다.
ROOT = Path(__file__).resolve().parents[1]
# 화면에 표시할 컨트랙트 역할·권한·API 설명이다. 이 사전은 수동 관리하는 설명 데이터다.
info = {
'nav_oracle': ('NavOracle','가격원 관리','가격원 제안 → 대기 → 승인 → 활성화. 동일 Oracle 주소를 참조하는 Market/LV에 전환이 적용되며 floor는 유지됩니다. 기존 Adapter 직접 참조 마켓에는 소급되지 않습니다.', '관리: owner / 이전 수락: pending owner / 조회: 공개', ['propose_upgrade(wasm_hash)', 'pending_upgrade()', 'cancel_upgrade()', 'execute_upgrade(wasm_hash)', 'propose_source(source)', 'approve_source(source)', 'set_active_source(source)', 'remove_source(source)', 'get_price()', 'is_above_floor(floor)', 'transfer_ownership(new_owner)', 'accept_ownership()', 'keep_alive(sources)']),
'price_feed_adapter': ('PriceFeedAdapter','NAV 진입 검사','SEP-40 온체인 USD 피드의 가격·시각을 검증하고 USD 7자리 NAV를 반환합니다. HTTP 호출·수동 가격 입력·고정값 대체는 없습니다.', '조회: 공개 / 피드 연결·허용 경과 시간: 배포 시 고정', ['config()', 'collateral()', 'get_price()']),
'market_registry': ('MarketRegistry','신뢰·등록','승인된 Factory만 마켓을 등록합니다. 배포된 Market/LV 연결과 하위 출처를 확인하고 기록을 보존합니다.', '승인: admin / 등록: 승인 Factory / 조회: 공개', ['bootstrap_factory(factory)', 'propose_factory(factory)', 'accept_factory(factory)', 'cancel_factory_proposal(factory)', 'revoke_factory(factory)', 'is_factory(factory)', 'register(factory, market)', 'record(market)', 'market_info(market)', 'share_market(lv)', 'markets_slice(offset, limit)', 'keep_alive(factory, market)']),
'permission_adapter': ('PermissionAdapter','자격 공급자','권한 있는 updater가 외부 KYC 승인·만료·철회를 기록합니다. 실제 공급자 API 동기화 서비스는 미구현입니다.', '승인·철회: 고정 updater / 코드 교체: upgrade_admin / 조회: 공개', ['upgrade_admin()', 'propose_upgrade(wasm_hash)', 'pending_upgrade()', 'cancel_upgrade()', 'execute_upgrade(wasm_hash)', 'set_approval(participant, asset, valid_until)', 'revoke(participant, asset)', 'is_address_whitelisted(participant, asset)', 'is_approved(participant, asset)', 'updater()']),
'protocol_config': ('ProtocolConfig','프로토콜 설정','관리자 정책·대출 자산별 기준·담보 프로필·단계별 LTV를 관리합니다. Factory는 생성 시 조회한 값을 시장에 고정합니다.', '설정 변경: admin / 조회·keep_alive: 공개', ['policy()', 'set_fee(fee_bps, recipient)', 'set_max_depth(max_depth)', 'set_max_term(seconds)', 'set_max_apr(bps)', 'set_grace_period_bounds(min, max)', 'set_lender_priority_period(seconds)', 'set_lending_asset(asset, policy)', 'lending_policy(asset)', 'set_collateral(asset, profile)', 'collateral_profile(asset)', 'set_borrow_ltv(asset, depth, ltv_bps)', 'borrow_ltv(asset, depth)', 'remove_lending_asset(asset)', 'remove_collateral(asset)', 'keep_alive(asset)']),
'collateral_vault_factory': ('CollateralVaultFactory','담보 측','보유자·자산별 Vault 배포와 주소 예측. 생성된 Vault의 출처도 기록합니다.', '보유자 서명', ['vault_address(owner, asset)','deploy(owner, asset)','vault_of(owner, asset)','vault_identity(vault)']),
'collateral_vault': ('CollateralVault','담보 측','담보 예치 시 비양도성 rcVAULT 지분을 발행하고 최대 10개 시장에 지분을 잠금 배정함. 회수 시 자유 담보를 먼저 차감하고 초과 손실을 할당량에 비례해 반영함', '예치: owner / 인출·환매·잠금: Router + owner / 해제·압류: 해당 Market', ['deposit(amount: assets)','withdraw(amount: assets)','redeem(amount: CV shares)','balance(owner), total_supply(), decimals()','convert_to_assets(amount), convert_to_shares(amount)','free_shares(), allocated_shares(market)','lock(market, amount: assets)','unlock(market)','seize(market, recipient, amount)','sync_balance()']),
'repo_router': ('RepoRouter','연결','개설 자격과 만기를 확인한 뒤 예치, 잠금, 차입, 한도 및 기초 담보 볼트 승인 재검사를 한 거래로 실행함', '개시·보충: holder 승인 트리', ['open(holder, market, deposit_amount, collateral, principal, maturity)','batch(holder, actions)','top_up(holder, market, deposit_amount, amount)','withdraw(holder, market, amount)','redeem(holder, market, cv_shares)']),
'market_factory': ('MarketFactory','시장 생성','불변 조건의 Market과 LendingVault를 함께 배포합니다. Registry 승인 확인 후 배포·등록합니다. 마켓·지분 출처 조회는 중앙 Registry로 위임합니다.', '시장 생성: lender / 신규 코드 관리: code_admin', ['active_code()', 'pending_code()', 'propose_code(code)', 'cancel_code()', 'activate_code(code)', 'market_code(market)', 'create_market_at_version(request, version)', 'create_market(request: MarketParams) → (market, lending_vault)','market_registry()', 'depth_of(market)','asset_config(asset)','market_info(market)','can_receive(asset, recipient)']),
'repo_market': ('RepoMarket','거래 상태','P1·P2, 현재 발생 채무와 만기 이후 전액 상환을 관리합니다. 담보 청산은 현재 미지원입니다.', '개시: Router + holder / 상환: payer 승인 (대리 상환 가능) / 청산: 미지원', ['open_position(holder, collateral, principal)','repay(account, payer)','check_position(holder)','check_account_status(holder)','check_margin(holder)','liquidate(holder, liquidator, recipient, amount, claimant)','debtOf(account), position(account)', 'borrower()','isMatured()','navAboveFloor()','liquidation_opens_at()','public_liquidation_opens_at()','settle_exhausted(holder)']),
'lending_vault': ('LendingVault','현금 측','시장별 고정 대여자의 현금을 보관하고 청구권 지분을 발행합니다. 내부 현금 + 현재 발생 총채무 - 발생 이자 수수료로 13자리 지분 가치를 계산합니다. 직접 기부는 제외합니다.', '예치: lender / 지급·정산: 고정 Market / 환매: owner 또는 allowance operator', ['deposit(amount, receiver, from, operator)','mint(shares, receiver, from, operator)','withdraw(amount, receiver, owner, operator)','redeem(amount, receiver, owner, operator)','pay_out(holder, principal, due)','settle(holder, payer, paid, remaining)','pay_fee(recipient, amount)','transfer / transfer_from / approve / allowance / burn','convert_to_* / preview_* / max_*', 'totalBorrows(), accruedFees()', 'available_cash(), outstanding(), position_due(holder)', 'maturity(), nav_policy()']),
'participant_registry': ('ParticipantRegistry','참여 자격','대여자는 현금 SAC 승인만 확인하고 차입자는 기초 담보 SAC 승인과 KYC/KYB를 함께 확인합니다. 기초 담보 볼트에는 해당 SAC 승인만 적용함. 신규 진입 pause는 Registry 관리자가 변경함', 'pause: admin / 대리인 설정: participant / 자격 조회: 누구나', ['can_lend(lender, cash)', 'is_lender_eligible(lender, cash)', 'is_vault_authorized(vault, collateral)', 'can_borrow(participant, asset)', 'can_enter(participant, asset) → can_borrow', 'is_eligible(who, asset)','pause_openings(paused)','set_delegate(participant, agent, allowed)','is_delegate(participant, agent)','openings_paused()']),
'fixed_price_adapter': ('FixedPriceAdapter','가격','지정된 SAC의 담보 1토큰을 현금 1토큰으로 평가합니다. 13자리 LV 지분은 직하위 convert_to_assets로 7자리 현금에 환산합니다.', '조회: 누구나 / 주소·가격 정책 변경 API 없음', ['config() → FixedAdapterConfig','quote(asset, cash, amount)','amount_for_value(asset, cash, value)']),
}
# 마지막 검증 결과를 읽는다. 파일이 없으면 빈 결과를 사용하며 성공한 테스트를 추정하지 않는다.
evidence_path=ROOT/'out/protocol-verification/protocol-validation.json'
evidence=json.loads(evidence_path.read_text()) if evidence_path.exists() else {'suites':[], 'total_passed':0,'artifacts':[], 'all_wasm_resources':{}}
# 컨트랙트 설명에 소스 링크와 현재 파일 줄 수를 추가한다.
spec=json.loads((ROOT/'scripts/protocol-contract-spec.json').read_text())
# 추가된 ProtocolConfig는 과거 Notion 원문이 아니라 현재 코드 기반 설명이다.
spec['contracts']['ProtocolConfig'] = {
 'name': 'ProtocolConfig',
 'blocks': [{'type': 'paragraph', 'text': '현재 코드 기반 추가 구현입니다. 과거 Notion 2.1 원문에 포함된 내용으로 표시하지 않습니다.'}],
 'implementation_notes': ['Admin·ProtocolPolicy는 instance, Lending·Collateral·Ltv는 자산별 persistent 키에 저장합니다.', 'CollateralProfile은 VaultFactory·PriceAdapter·ParticipantRegistry 주소를 포함하고, borrow_ltv는 기초 담보·단계별 별도 조회입니다.', '수수료는 마켓 생성 시 고정하며 상환 이자에서 차감하여 즉시 전송합니다. NAV 정책은 담보별 Nav 키에 저장하고 신규 기초 시장에 고정합니다.', 'TTL 운영은 #16, 수수료 운영 검토는 #17, 기존 콘솔 API 전환은 #10에서 추적합니다.']}
spec['contracts']['MarketRegistry'] = {
 'name': 'MarketRegistry',
 'blocks': [{'type': 'paragraph', 'text': '현재 코드 기반 독립 마켓 등록소. Factory 승인 후 배포, 배포 후 마켓 등록 순서를 사용합니다.'}],
 'implementation_notes': ['관리자만 Factory를 승인·취소하며 최초 1회 bootstrap 이후 제안·대기를 거칩니다.', 'Market/LV 연결·만기·하위 마켓을 배포 계약에서 읽고 등록합니다. 하위와 동일 Router·대여 자산·만기 및 더 낮은 LTV를 재검사합니다. 기록은 수정·삭제하지 않습니다.', '승인 취소는 신규 등록만 중단합니다. 기존 마켓 기록과 출구는 유지됩니다.', 'CV·Router의 고정 Factory 조회 API가 중앙 등록 기록을 반환합니다. 다중 Factory 간 라우팅 자동 승인은 별도입니다.', 'TTL 키 갱신은 제공하지만 실제 Keeper 운영은 #16의 후속 작업입니다.']}
spec['contracts']['PriceFeedAdapter'] = {
 'name': 'PriceFeedAdapter', 'blocks': [{'type': 'paragraph', 'text': '온체인 NAV 진입 검사 전용 어댑터. 담보 평가용 FixedPriceAdapter와 별개입니다.'}],
 'implementation_notes': ['base=USD·피드 정밀도·네트워크를 매번 확인합니다.', 'max_age는 배포 시 60~259,200초(1분~72시간)로 고정합니다. 가격·관측 시각이 양수이며 미래가 아니고, 관측 경과 시간이 max_age 이하일 때만 허용합니다.', '모든 재담보 단계가 최하단 NAV 정책을 상속합니다. 예치·mint와 매 차입에서 검사하고, 상환·환매·건전성·보충에는 이 게이트를 적용하지 않습니다.', '실제 운영 피드 주소·지원 자산 매핑은 별도 확정해야 합니다. 로컬 테스트는 모의 외부 피드와 실제 어댑터 WASM을 사용합니다.']}
spec['contracts']['NavOracle'] = {
 'name': 'NavOracle', 'blocks': [{'type': 'paragraph', 'text': 'repo-market v0.0.1의 WTGXXPriceOracle 가격원 관리 정책을 담보별 Stellar 계약으로 구현합니다.'}],
 'implementation_notes': ['PriceFeedAdapter를 배포한 뒤 NavOracle을 배포하고 ProtocolConfig의 NavPolicy.adapter에 Oracle 주소를 지정합니다.', '초기 피드는 최신 가격 없이 승인·활성화합니다. 새 피드는 동일 담보와 정상 가격을 확인한 뒤 대기하며, 승인과 활성화는 별도입니다.', '승인된 피드는 즉시 전환할 수 있고 활성 피드는 삭제할 수 없습니다. 관리자는 2단계로 이전하며 소유권 포기는 금지합니다.', '동일 Oracle을 참조하는 기존 Market/LV는 전환을 따르지만 floor는 그대로입니다. 기존 Adapter 직접 주소 마켓은 새 배포가 필요합니다.', 'Source 키는 persistent에 저장하며 keep_alive로 유지합니다. 실제 피드 연결과 Keeper 운영은 Future TODO입니다.']}
contracts=[]
for key,(name,group,description,authority,api) in info.items():
 source=ROOT/'contracts'/key/'src/lib.rs'
 contracts.append({'id':key,'name':name,'group':group,'description':description,'authority':authority,'api':api,'source':f'../contracts/{key}/src/lib.rs','lines':len(source.read_text().splitlines()),'design':spec['contracts']['FixedPriceAdapter' if key=='fixed_price_adapter' else name]})
# Rust의 #[test] 함수명을 찾아 화면에서 검색할 테스트 목록을 만든다.
tests=[]
dirs={**{key:f'contracts/{key}' for key in info},'repo_types':'crates/repo_types','price_adapter':'contracts/price_adapter','integration_tests':'tests/integration'}
for key in list(info) + ['repo_types','price_adapter','integration_tests']:
 for p in (ROOT/dirs[key]/'src').rglob('*.rs'):
  for name in re.findall(r'#\[test\](?:\s*#\[[^\]]*\])*\s*fn\s+(\w+)',p.read_text()):tests.append({'suite':key,'name':name})
# 네트워크별 공급자 설정과 저장된 RPC·실자산 검토 결과를 함께 표시한다.
profiles={n:json.loads((ROOT/f'config/oracles/{n}.json').read_text()) for n in ['mainnet','testnet']}
probe_path=ROOT/'out/oracles/oracle-network-probe.json'
probe=json.loads(probe_path.read_text()) if probe_path.exists() else {'results':[]}
review_path=ROOT/'out/oracles/wisdomtree-redstone-review.json'
review=json.loads(review_path.read_text()) if review_path.exists() else None
# HTML 안에 넣을 데이터 묶음이다. 현재 소스와 저장된 증빙의 생성 시점은 다를 수 있다.
data={'contract_spec':spec,'contracts':contracts,'evidence':evidence,'tests':tests,'oracle_profiles':profiles,'oracle_probe':probe,'wisdomtree_review':review}
# JSON의 <를 이스케이프하여 HTML 스크립트 태그를 잘못 닫는 것을 막는다.
encoded=json.dumps(data,ensure_ascii=False).replace('<','\\u003c')
# 아래 문자열은 HTML·CSS·JavaScript 템플릿이다. 구조도, 흐름, 권한표, 테스트 검색과 증빙을 렌더링한다.
page=r'''<!doctype html>
<html lang="ko"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Radius · 구현 구조와 검증</title>
<style>
:root{--bg:#f5f5f0;--paper:#fff;--ink:#172a29;--muted:#647471;--line:#dbe3dc;--green:#116651;--mint:#e3f3e9;--amber:#a56a16}*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--ink);font:15px/1.75 -apple-system,BlinkMacSystemFont,"Apple SD Gothic Neo","Noto Sans KR",sans-serif}a{color:var(--green)}button,input{font:inherit}button{cursor:pointer}aside{position:fixed;top:0;left:0;width:235px;height:100vh;border-right:1px solid var(--line);padding:32px 22px;background:#f1f2eb;overflow:auto}.brand{letter-spacing:.2em;font-size:20px;font-weight:800}aside p{font-size:12px;color:var(--muted)}nav a{display:block;text-decoration:none;color:var(--muted);padding:8px 0}nav a:hover{color:var(--green)}main{margin-left:235px;max-width:1550px;padding:48px 48px 70px}.eyebrow{color:var(--green);letter-spacing:.13em;font-size:12px;font-weight:700}h1{font-size:clamp(32px,4vw,52px);line-height:1.22;letter-spacing:-.04em;margin:14px 0 18px}h2{font-size:26px;letter-spacing:-.03em;margin:0 0 12px}h3{font-size:18px;margin:4px 0 10px}p{margin:0 0 16px}.lead{font-size:17px;color:var(--muted);max-width:850px}.badge{display:inline-flex;background:var(--mint);color:var(--green);border-radius:20px;padding:3px 11px;font-size:12px;font-weight:600}.warning{background:#fff5e3;border:1px solid #ecd3a2;padding:15px 20px;border-radius:12px;color:#754d18}.stats{display:grid;grid-template-columns:repeat(4,1fr);gap:14px;margin:26px 0}.stat,.panel{background:var(--paper);border:1px solid var(--line);border-radius:16px;padding:22px}.stat b{display:block;font-size:32px;letter-spacing:-.04em}.stat span{font-size:12px;color:var(--muted)}section{scroll-margin-top:25px;margin-top:56px}.split{display:grid;grid-template-columns:minmax(0,1fr) 300px;gap:18px}.diagram{padding:8px;overflow:auto;min-width:0}.diagram svg{display:block;min-width:700px;width:100%;height:auto}.edge{stroke:#c7d7cf;stroke-width:2;fill:none;marker-end:url(#arrow)}.edge.active{stroke:var(--green);stroke-width:4}.node rect{fill:#fff;stroke:#b5c8bc;stroke-width:1.5}.node:hover rect,.node.selected rect{fill:var(--mint);stroke:var(--green);stroke-width:2.5}.node text{pointer-events:none;fill:var(--ink);font-size:15px;font-weight:650}.node .sub{font-size:12px;fill:var(--muted);font-weight:400}.node{cursor:pointer}.small{font-size:13px;color:var(--muted)}.detail{position:relative}.detail code{word-break:break-all}.tabs{display:flex;gap:8px;flex-wrap:wrap;margin:18px 0}.tabs button,.stepbtn{border:1px solid var(--line);border-radius:9px;background:#fff;color:var(--muted);padding:8px 15px}.tabs button[aria-selected=true],.stepbtn.active{background:var(--green);border-color:var(--green);color:white}.steps{display:flex;gap:10px;flex-wrap:wrap;margin:12px 0}.flowbody{display:grid;grid-template-columns:1fr 1fr;gap:24px}.signature{font-family:ui-monospace,monospace;font-size:13px;white-space:pre-wrap;background:#f0f5f0;padding:18px;border-radius:12px}.cards{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:16px}.card{display:flex;flex-direction:column;gap:12px}.card .small{margin:0}.card ul{padding-left:18px;margin:0}.card li{font:12px/1.8 ui-monospace,monospace;overflow-wrap:anywhere}.card .auth{font-size:12px;padding-top:10px;border-top:1px solid var(--line)}table{border-collapse:collapse;width:100%;font-size:13px}th,td{padding:13px 12px;text-align:left;border-bottom:1px solid var(--line);vertical-align:top}th{color:var(--muted);font-weight:600}code{font-size:12px;background:#eef3ee;padding:2px 5px;border-radius:4px}pre{overflow:auto;background:#172a29;color:#e5f1e8;padding:20px;border-radius:12px;font-size:12px}input[type=search]{width:100%;padding:12px 15px;border:1px solid var(--line);border-radius:10px;margin:12px 0}.testlist{display:grid;grid-template-columns:1fr 1fr;gap:8px;max-height:350px;overflow:auto}.testitem{font:12px/1.7 ui-monospace,monospace;background:white;border:1px solid var(--line);border-radius:8px;padding:10px;overflow-wrap:anywhere}.testitem span{color:var(--green);font-family:inherit}.chain{display:flex;gap:10px;align-items:center;flex-wrap:wrap}.chain div{padding:16px;background:var(--mint);border-radius:10px;flex:1;min-width:180px}.hash{font:11px/1.5 ui-monospace,monospace;overflow-wrap:anywhere}.table-scroll{overflow:auto}.range{width:100%;accent-color:var(--green)}.footer{border-top:1px solid var(--line);margin-top:50px;padding-top:20px;color:var(--muted);font-size:12px}.grid2{display:grid;grid-template-columns:1fr 1fr;gap:18px}.pill{padding:3px 8px;background:#edf1ec;border-radius:5px;font-size:11px}.flowtitle{font-size:21px;font-weight:700}ul{padding-left:20px}.statusline{font-size:12px;color:var(--green)}@media(max-width:1100px){aside{width:185px}main{margin-left:185px;padding:30px 24px}.split{grid-template-columns:1fr}.cards{grid-template-columns:repeat(2,1fr)}}@media(max-width:720px){aside{position:static;width:auto;height:auto;padding:16px 20px;border-right:0;border-bottom:1px solid var(--line)}aside nav{display:flex;gap:14px;overflow:auto;font-size:12px}aside p{display:none}main{margin:0;padding:26px 18px}.stats{grid-template-columns:1fr 1fr}.cards,.grid2,.flowbody,.testlist{grid-template-columns:1fr}section{margin-top:36px}}@media print{aside,.tabs,.steps,input,.range{display:none}main{margin:0;padding:0}section{break-inside:avoid}.testlist{max-height:none}.cards{grid-template-columns:1fr 1fr}.diagram svg{min-width:0}.panel{box-shadow:none}}

.map-controls{display:flex;flex-wrap:wrap;gap:10px;align-items:center;margin:18px 0}.map-controls select,.map-controls button{font:inherit;padding:8px 12px;border:1px solid var(--line);border-radius:8px;background:white;color:var(--ink)}.map-controls p{flex-basis:100%;margin:0}.map-controls button:disabled{opacity:.4;cursor:default}#map-progress{font-size:13px;color:var(--green)}#map-steps{display:flex;gap:8px;overflow:auto;padding:16px 0}.map-step{display:flex;gap:10px;align-items:center;flex-shrink:0;text-align:left;border:1px solid var(--line);border-radius:10px;padding:10px 14px;background:white;color:var(--ink)}.map-step small,.map-step b{display:block}.map-step small{font-size:11px;color:var(--muted)}.map-step b{font:12px/1.8 ui-monospace,monospace}.map-step.active{border-color:var(--green);background:var(--mint)}.map-step>span{font-size:18px;color:var(--green)}.map-route{font-size:16px;overflow-wrap:anywhere;margin-top:14px}.map-auth{background:#fff5e3;padding:12px;border-radius:8px;font-size:13px}#map-call{min-width:0}#map-call pre{white-space:pre-wrap;overflow-wrap:anywhere;padding:12px}#map-call h3{font-size:14px}#map-call p{font-size:13px}.endpoint rect{fill:#f0f3ed;stroke:#b5c8bc;stroke-dasharray:5 4}.endpoint text{font-size:14px;fill:var(--ink)}.node.calling rect,.endpoint.calling rect{fill:#fff0d6;stroke:#bd7b22;stroke-width:3}.node.receiving rect,.endpoint.receiving rect{fill:var(--mint);stroke:var(--green);stroke-width:3}#call-edge{fill:none;stroke:var(--green);stroke-width:4;stroke-dasharray:9 5;animation:call-flow 1s linear infinite;pointer-events:none}.map-contract{padding:14px 22px}.map-contract summary{cursor:pointer}button:focus-visible,select:focus-visible,.node:focus-visible{outline:3px solid #bd7b22;outline-offset:3px}@keyframes call-flow{to{stroke-dashoffset:-28}}@media(prefers-reduced-motion:reduce){#call-edge{animation:none}}@media print{.map-controls,#map-steps{display:none}}
#call-label{pointer-events:none}#call-label rect{fill:#fff;stroke:var(--green);stroke-width:1.5}#call-label .call-function{font:600 16px ui-monospace,monospace;fill:var(--green)}#call-label .call-authority{font-size:13px;fill:#805313}.lending-guide{margin-bottom:16px}.lending-guide p{font-size:13px}.lending-guide code{overflow-wrap:anywhere}.lending-guide button{border:1px solid var(--green);background:var(--mint);color:var(--green);border-radius:8px;padding:8px 14px;margin-top:6px}
.approval-detail{border-top:1px solid var(--line);padding:12px 0}.approval-detail summary{cursor:pointer;font-size:13px;font-weight:600}.approval-detail li{font-size:13px;line-height:1.8;margin-bottom:10px}
.connector-role{background:var(--mint);border-left:3px solid var(--green);padding:12px;margin:14px 0;border-radius:6px}.connector-role p{margin-bottom:8px}
#cards{grid-template-columns:minmax(0,1fr)}.contract-columns{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1.3fr);gap:28px}.contract-card h4{font-size:14px;margin:16px 0 10px}.contract-card p,.contract-card li{font-size:13px;line-height:1.8;overflow-wrap:anywhere}.contract-card li{font-family:inherit;font-size:13px;margin-bottom:9px}.contract-card code{white-space:normal;overflow-wrap:anywhere}.contract-design{min-width:0;border-left:1px solid var(--line);padding-left:24px}.contract-design summary{cursor:pointer;font-size:14px;font-weight:650;margin-bottom:16px}.contract-design td{overflow-wrap:anywhere;min-width:110px}.contract-design th{white-space:nowrap}.contract-design p{margin-top:12px}.contract-card .current-apis li{font-family:ui-monospace,monospace}.contract-card .auth p{margin:6px 0}@media(max-width:900px){.contract-columns{grid-template-columns:minmax(0,1fr)}.contract-design{border-left:0;border-top:1px solid var(--line);padding:18px 0 0}}@media print{.contract-columns{grid-template-columns:1fr}}
</style></head><body>
<aside><div class="brand">RADIUS</div><p>REPO INFRA · IMPLEMENTATION<br>현재 코드 / 과거 설계 별도 표시</p><nav><a href="#overview">구현 개요</a><a href="#architecture">12개 컨트랙트 구조</a><a href="#flows">참여자 흐름·승인</a><a href="#admin-flows">관리자 운영 흐름</a><a href="#pricing">가격 정책</a><a href="#contracts">인터페이스</a><a href="#verification">검증 결과</a><a href="#edge-cases">Edge Cases · 해결 사례</a><a href="#future-todo">Future TODO</a></nav><p><a href="repo-infra-on-stellar-technical-architecture.ko.html">설계 원문 열기 ↗</a></p></aside>
<main><header id="overview"><div class="eyebrow">IMPLEMENTED ARCHITECTURE · LOCAL VERIFICATION</div><h1>담보는 보유자에게,<br>거래 권한은 시장에.</h1><p class="lead">ProtocolConfig 정책 조회부터 마켓 배포·예치·대출·만기 상환·출금까지 연결한 현재 구현입니다. 구조의 노드를 누르거나 흐름 단계를 선택하면 누가 서명하고 어떤 컨트랙트가 자금을 옮기는지 확인할 수 있습니다.</p><span class="badge">13개 컨트랙트 구현 · Soroban 테스트 환경 실행 검증</span><div class="stats" id="stats"></div><p>신규 배포부터 PermissionAdapter와 NavOracle의 실행 코드는 최소 24시간 대기 후 교체할 수 있음. MarketFactory의 버전 변경은 이후 생성하는 Market과 LendingVault에만 적용됨. 기존 마켓과 두 볼트의 코드는 고정됨. <a href="contract-upgrades.ko.md">권한과 배포 절차</a></p><div class="panel" style="margin:18px 0"><h3>현재 만기 정책 · RepoMarket.isMatured()</h3><p><code>현재 시각 &gt;= maturity</code>이면 만기입니다. 정확한 만기부터 현금 예치·신규/추가 차입은 금지하고 전액 상환을 허용합니다. 이자는 만기까지만 계산합니다. 별도 Controller 배포·부도 선언·유예 기간은 없습니다.</p><p class="small">Ethereum 비교 기준: repo-market v0.0.1 <code>54a10f2</code>. 현재 청산 precheck는 빈 stub이며 담보 청산 실행은 후속 작업입니다. MarketParams에 liquidation_ltv 추가, MarketConfig.controller·Position.default_at 제거로 ABI·저장 구조가 변경되어 기존 배포를 자동 업그레이드하지 않고 신규 배포해야 합니다.</p></div><p class="warning">이 페이지는 저장소 코드와 로컬 테스트의 설명입니다. Testnet/Mainnet 배포, 외부 감사, 실제 발행자 승인 및 운영 준비 완료를 뜻하지 않습니다. 검증된 범위와 남은 항목은 아래에 명시합니다.</p><div class="warning" style="margin-top:16px"><strong>대여자 자격 정책 변경</strong><p>고정 대여자는 기초 담보 SAC 보유 승인 없이 마켓을 생성하고 자기 LV 지분을 수령할 수 있습니다. 현금 SAC 자격은 유지해야 합니다. 차입자의 담보 자격 및 실제 담보 수령자의 자격 검사는 유지합니다.</p><p>자유 LV 지분을 원래 고정 대여자에게 반환하는 경로도 이 정책을 적용합니다. 다른 수령자와 다른 마켓 지분에 대한 포괄적 예외는 아닙니다. <a href="vault-authorization.md">승인 정책 상세</a></p></div><div class="panel" style="margin-top:18px"><h3>CV 지분 회계 · repo-market v0.0.1</h3><div class="table-scroll"><table><thead><tr><th>구분</th><th>LendingVault</th><th>CollateralVault</th></tr></thead><tbody><tr><td>보관 자산</td><td>현금 SAC</td><td>기초 담보 SAC 또는 하위 LV 지분</td></tr><tr><td>발행 지분</td><td>LV 지분</td><td>비양도성 rcVAULT 지분</td></tr><tr><td>예치</td><td>현금 수취·LV 지분 발행</td><td>담보 수취·CV 지분 발행</td></tr><tr><td>잠금</td><td>상위 CV에 예치해 재담보 가능</td><td>마켓별 CV 지분 잠금 배정</td></tr><tr><td>퇴장</td><td>LV 지분 소각·현금 지급</td><td>자유 CV 지분 소각·담보 지급·Router 최종 검사</td></tr></tbody></table></div><ul><li>담보 예치 → rcVAULT 지분 발행, 일반 전송 금지</li><li>지분 decimals = 기초 자산 decimals + 6 · SAC 담보 13자리 / 13자리 LV 담보 19자리</li><li>내부 자유·잠금 장부는 CV 지분 단위 · lock 입력과 allocation 조회는 기존 기초 자산 단위 유지</li><li>Market은 잠금 지분의 현재 기초 자산 환산액으로 건전성 검사</li><li>회수 손실은 자유 담보에서 먼저 차감하고 부족분만 마켓별 잠금 지분에 비례해 반영함</li><li>상환 → 지분 잠금 해제 · withdraw → 필요한 지분 올림 소각 · redeem → 지정 지분 소각 및 담보 내림 지급</li><li>Router.redeem 및 BatchAction.Redeem은 CV 환매 · LV 환매와 구분</li><li>CV 호출 종료 후 관련 Market 최종 검사 · 실패 시 소각·전송 전체 취소</li><li>가상 자산 1·가상 지분 10^6 적용 · 전액 환매 후 잔여 자산 가능 · 0가치 자유 지분 소각 가능</li><li>기존 CV 저장 구조와 호환되지 않으므로 신규 배포 필요 · 자동 데이터 이관 미지원</li><li>상위 LV 지분은 계속 CV에 예치하는 Stellar 구조 · EVC 직접 담보 등록과 차이 유지</li></ul></div></header>
<section id="architecture"><div class="eyebrow">01 / CONTRACT MAP</div><h2>참여자 거래 흐름 · 대여자와 차입자</h2><p class="small">흐름을 선택하고 호출 순서대로 따라가세요. 초록 선은 현재 호출, 주황 노드는 호출자, 초록 노드는 수신자입니다. 노드를 누르면 컨트랙트 설명을 확인할 수 있습니다.</p>
<p class="notice">권장 순서: ① 시장 생성 → ② LendingVault 현금 공급 → ③ 담보 Vault 생성·승인 → ④ Repo 대출 개시 → ⑤ 만기 이후 전액 상환 → ⑥ 담보 출금·지분 환매. 대리 예치는 현금 공급의 선택 경로이며, 담보는 미리 예치하거나 open 안에서 예치할 수 있습니다. 현금 공급과 담보 준비는 순서를 바꿀 수 있습니다.</p><div class="panel" style="margin-bottom:16px"><h3>역할별 자격 검사 · ParticipantRegistry</h3><pre>시장 생성: designated_borrower = Some → 담보 자격 사전 검사
           designated_borrower = None → 사전 검사 생략
대출 개시: 지정 주소 일치 + 현재 자격 재검사

대여자 · MarketFactory
  → ParticipantRegistry.can_lend(lender, cash)
    ├─ openings_paused() → Paused 오류
    └─ is_lender_eligible(lender, cash) → 현금 SAC.authorized(lender)

차입자 · MarketFactory / RepoRouter / RepoMarket
  → ParticipantRegistry.can_borrow(participant, asset)
    ├─ openings_paused() → Paused 오류
    └─ is_eligible(participant, asset)
       ├─ 기초 SAC.authorized(participant): 발행자 보유 승인
       └─ PermissionAdapter.is_address_whitelisted(participant, 기초 SAC)
          └─ 외부 KYC 온체인 기록의 유효기간 검사
       미승인·만료·조회 실패 → Ineligible 오류

기초 담보 볼트 · RepoMarket 지급 전 / RepoRouter 최종 검사
  → ParticipantRegistry.is_vault_authorized(vault, collateral)
    └─ 해당 SAC.authorized(vault) → 미승인 또는 조회 실패 시 거래 취소
  상환과 잠금 해제에는 개설 자격 검사를 적용하지 않음</pre><p>고정 대여자의 지분 수령은 현금 SAC 승인만 확인합니다. 같은 지갑이 지분을 담보로 차입할 때는 기초 담보 SAC 승인과 KYC/KYB 기록이 모두 필요합니다. PermissionAdapter는 외부 KYC 기록을 보관하며 실제 WisdomTree API·지갑 매핑·자동 동기화는 미구현입니다. 공급자 조회 실패는 자격 없음으로 처리합니다.</p></div><div class="panel map-controls"><label for="map-flow">참여자 거래 흐름</label><select id="map-flow"></select><button id="map-prev">← 이전</button><button id="map-play" aria-pressed="false">▶ 자동 재생</button><button id="map-next">다음 →</button><button id="map-reset">처음으로</button><span id="map-progress" role="status" aria-live="polite"></span><p id="map-note" class="small"></p><p class="small">H = 보유자 · M = 시장 · 수량/주소는 기호로 표시합니다. 재생은 설명용이며 지갑 서명이나 거래 제출을 하지 않습니다. require_auth는 호출 트리 승인, approve는 토큰 allowance 설정입니다.</p></div><div class="split"><div class="panel diagram"><svg viewBox="0 0 1210 750" role="group" aria-label="호출 단계별 컨트랙트 구조도"><defs><marker id="arrow" markerWidth="7" markerHeight="7" refX="6" refY="3.5" orient="auto"><path d="M0 0L7 3.5L0 7" fill="#87a391"/></marker></defs><g id="edges"></g><g id="nodes"></g></svg></div><div class="panel" id="map-call"></div></div><div id="map-steps" aria-label="호출 단계"></div><article class="panel" id="connector-overview" style="margin-bottom:16px;scroll-margin-top:20px"><span class="badge">VaultConnector 역할은 현재 구현에 있습니다</span><h3 style="margin-top:12px">RepoRouter · RepoMarket · CollateralVault가 역할을 나눕니다</h3><p>설계 그림에서 EVC가 하던 것으로 설명한 VaultConnector의 핵심 역할은 현재 코드에 구현되어 있습니다. 별도 VaultConnector 컨트랙트가 하나 더 있는 것이 아니라, 기존 컨트랙트들이 개시의 원자성·시장별 잠금·압류 권한을 나눠 담당합니다.</p><div class="table-scroll"><table><thead><tr><th>개념상의 역할</th><th>현재 담당</th><th>흐름에서 하는 일</th></tr></thead><tbody><tr><td>한 거래로 개시 · 최종 검사</td><td>RepoRouter</td><td>open → 담보 예치 → lock → open_position → check_account_status → 기초 담보 승인 재검사. 마지막 검사 실패 시 이번 개시 거래 전체 롤백.</td></tr><tr><td>시장별 담보 잠금</td><td>CollateralVault</td><td>lock(market, amount)로 자유 담보를 시장별 배정분으로 기록. 고정 Router 권한 + 소유자 승인 요구.</td></tr><tr><td>현금과 담보의 연결</td><td>RepoMarket</td><td>LendingVault의 pay_out / settle과 CollateralVault의 unlock / seize를 직접 호출.</td></tr><tr><td>해당 시장만 압류</td><td>CollateralVault</td><td>등록 시장인지 확인하고 market.require_auth() 및 해당 시장의 배정 한도를 검사. 다른 시장의 담보를 임의 압류할 수 없음.</td></tr></tbody></table></div><pre>보유자 → RepoRouter.open
          ├─ CollateralVault.deposit (필요 시)
          ├─ CollateralVault.lock (시장별 배정)
          ├─ RepoMarket.open_position
          │    ├─ 기초 담보 볼트의 SAC 승인 확인
          │    └─ LendingVault.pay_out (현금 지급)
          ├─ RepoMarket.check_account_status (관련 기존 채무도 검사)
          └─ 기초 담보 차입자와 볼트 자격 재검사 (실패 시 전체 롤백)</pre><p class="small">시장 생성·사전 현금 예치는 별도 거래입니다. 시장 간 압류 권한은 분리되지만, 발행자가 공유 Vault의 SAC 잔고를 동결·회수하는 것은 별도 자산 통제이며 여러 배정분에 영향을 줄 수 있습니다. 이 대응표는 그림의 핵심 역할에 대한 설명이며 EVC의 전체 기능과 동일함을 뜻하지 않습니다.</p><p class="small">소스: <a href="../repo_router/src/lib.rs">RepoRouter.open</a> · <a href="../repo_market/src/lib.rs">RepoMarket</a> · <a href="../collateral_vault/src/lib.rs">CollateralVault.lock / seize</a></p></article><details class="panel map-contract"><summary>선택한 컨트랙트 설명 · 소스</summary><div class="detail" id="detail"></div></details></section>
<section id="flows"><div class="eyebrow">02 / TRANSACTION FLOWS</div><h2>누가 승인하고, 어떤 순서로 실행하는가</h2><p class="small">사용자는 함수·인자·하위 호출이 담긴 트리를 승인합니다. 직접 호출자 컨트랙트의 권한은 호스트가 충족하며 중간 컨트랙트에는 자동 전파되지 않습니다.</p><div class="panel"><div class="flowtitle" id="flowtitle"></div><div class="flowbody"><div id="flowtext"></div><div class="signature" id="signature"></div></div></div></section>
<section id="admin-flows"><div class="eyebrow">ADMIN / OPERATIONS</div><h2>관리자 운영 흐름 · Radius / 지정 기관</h2><p>참여자가 수행하는 거래와 분리된 운영 절차입니다. ProtocolConfig의 상한·정책 변경은 지정 admin만 수행합니다. 정책 조회는 공개이며, 마켓 생성 중에는 Factory가 읽어 검사합니다.</p><p class="small">프로토콜 관리자, SAC 발행자 관리자, KYC updater는 서로 다른 권한 주체입니다. TTL 유지 호출은 공개이며 Keeper 운영자가 실행할 수 있습니다. 아래 표시는 설명용이며 거래를 제출하지 않습니다.</p><div class="panel map-controls"><label for="admin-flow">관리자 운영 선택</label><select id="admin-flow"></select><button id="admin-prev">← 이전</button><button id="admin-next">다음 →</button><button id="admin-reset">처음으로</button><span id="admin-progress" role="status" aria-live="polite"></span><p id="admin-note" class="small"></p></div><div class="panel"><div class="chain" id="admin-route" aria-label="관리자 호출 흐름도"></div></div><div id="admin-steps" aria-label="관리자 호출 단계"></div><div class="panel" id="admin-call"></div></section>
<section id="pricing">
<div class="eyebrow">PRICE · VAULT ACCOUNTING · NAV ENTRY</div>
<h2>고정 환산 · 현재 지분 가치 · NAV 진입 검사</h2>
<div class="grid2"><div class="panel"><h3>기초 담보 · 토큰 단위 1:1</h3><p>FixedPriceAdapter는 허용된 SAC의 <strong>담보 1토큰 = 현금 1토큰</strong>을 가정합니다. 양쪽 모두 7자리이므로 최소 단위도 1:1입니다. 실제 달러 가격이나 실시간 NAV가 같다는 보장은 아닙니다.</p></div>
<div class="panel"><h3>LV 지분 · 현재 순자산</h3><p>Factory에 등록된 직하위 LV의 <code>convert_to_assets</code>로 평가합니다. LV는 자체 원금·원금×실행 시각을 저장하므로 Market을 역호출하거나 담보 체인을 재귀 평가하지 않습니다.</p><pre>총자산 = 내부 현금
       + 현재 발생 총채무(이자 내림·만기 상한)
       - floor(현재 총이자 × fee_bps / 10000)</pre><p>직접 SAC 기부는 내부 현금과 지분 가치에 반영하지 않습니다. Market.debtOf의 개별 이자 올림과 LV 전체 채무의 내림은 용도가 다릅니다.</p></div>
<div class="panel"><h3>현금 7자리 · 지분 13자리</h3><p><code>decimals_offset = 6</code>, 가상 자산 1, 가상 지분 10^6을 사용합니다.</p><pre>지분 → 현금 = floor(
  shares × (총자산 + 1)
  / (총지분 + 10^6)
)</pre><p>빈 볼트의 현금 1토큰(10^7 최소 단위)은 지분 1토큰(10^13 최소 단위)에 대응합니다. 두 최소 단위 수량을 같은 숫자로 취급하면 안 됩니다.</p></div>
<div class="panel"><h3>NAV · 예치와 매 차입의 조건</h3><p>PriceFeedAdapter는 온체인 USD 피드의 가격·관측 시각·최신성을 검사합니다. 모든 단계에서 최하단 NAV가 floor 이상이어야 예치·mint와 첫/추가 차입을 허용합니다.</p><pre>Market.navAboveFloor()
  → LV.nav_policy()
  → PriceFeedAdapter.get_price()
  → 유효한 최신 가격 &gt; 0 및 가격 &gt;= floor</pre><p>누락·실패·오래된 가격·floor 미달은 차입을 취소합니다. 이 NAV 게이트는 상환·환매·건전성 검사·담보 보충·출금에 적용하지 않습니다.</p></div></div>
<div class="panel" style="margin-top:18px"><h3>정책과 배포 범위</h3><p>FixedAdapter의 Factory·SAC 목록은 불변입니다. 새 가격 정책은 새 어댑터를 ProtocolConfig 담보 프로필에 연결한 뒤 새 Market을 생성해 적용합니다. 기존 Market은 변경되지 않으며 같은 Factory를 재사용할 수 있습니다.</p><p><code>amount_for_value</code>는 반환 담보 가치를 입력 이하로 제한하는 내림 역환산입니다. 향후 청산용 확장이며 현재 Ethereum 고정 어댑터의 직접 대응 API는 아닙니다. 청산 실행은 여전히 미지원입니다.</p><p>LV 생성자의 <code>LendingTerms { apr, year_basis_days, fee_bps }</code>, 회계 저장 구조와 지분 단위가 변경되어 신규 배포·바인딩 갱신이 필요합니다. 콘솔 전체 bootstrap 전환(#10)·실제 피드와 updater 운영(#19)은 별도 잔여 작업입니다.</p><p class="small"><a href="../fixed_price_adapter/README.md">FixedPriceAdapter</a> · <a href="../lending_vault/README.md">LendingVault 회계</a></p></div></section>

<section id="contracts"><div class="eyebrow">03 / INTERFACES</div><h2>컨트랙트별 책임과 공개 함수</h2><p class="small">원문 표에서 생략된 인증 주소를 실제 함수에 명시했습니다. <code>owner/holder</code>, <code>payer</code>, <code>liquidator</code>, <code>claimant</code>는 호출 권한 확인용입니다. 원문 seize는 현재 <code>seize(market, recipient, amount)</code>로 시장을 명시합니다.</p><p class="small"><a href="https://app.notion.com/p/40f0727039a681cb9d49e086251226c6" target="_blank" rel="noreferrer">Notion · 2.1 컨트랙트와 인터페이스 ↗</a>를 2026-11-06에 읽어 반영했습니다. 설계 v1.1의 책임·호출자·효과·이벤트와 현재 코드의 인터페이스를 나란히 표시합니다. 설계 원문의 함수명·이벤트 표기는 현재 ABI와 다를 수 있습니다.</p><p class="warning">12개 컨트랙트: 자체 구현 11개 + OpenZeppelin의 ERC-4626 기반 Stellar용 볼트 구현을 재사용·확장한 LendingVault. LendingVault도 별도 WASM으로 빌드하고 시장마다 새 인스턴스를 배포합니다.</p><input id="contractSearch" type="search" placeholder="컨트랙트·함수·역할 검색" aria-label="컨트랙트 검색"><div class="cards" id="cards"></div><details class="panel" style="margin-top:18px"><summary>Notion 2.1 · 스토리지와 TTL</summary><div id="contract-storage"></div><p class="small">실제 TTL 유지·복원은 별도 트랜잭션과 운영이 필요합니다. 아래 설명이 키퍼 운영 완료를 의미하지는 않습니다.</p></details></section>
<section id="market-entry-limits"><div class="panel"><h3>시장 생성·차입·예치 경계</h3><pre>ProtocolConfig.set_max_term(초) — 관리자 설정 필수, 기본 0은 생성 불가
MarketFactory → 미래 만기 및 max_term 검사 → RepoMarket + LendingVault 배포·등록
RepoMarket → None인 공개 시장은 첫 성공 차입자로 고정 (실패 시 롤백)
LendingVault → now >= maturity이면 deposit/mint 거절, 입금 상한 0
               withdraw/redeem은 기존 조건으로 유지</pre><p>MarketRegistry가 Factory 승인과 공식 마켓 출처를 관리하며 RepoMarket·LendingVault는 별도 계약입니다. 매 차입은 navAboveFloor로 최하단 NAV 정책을 재검사합니다. 실제 운영 max_term 값은 별도 설정해야 합니다.</p></div></section>
<section id="withdraw-health"><h2>출금과 최종 건전성 검사</h2><p>Router.withdraw 또는 batch → CV.withdraw → CV 호출 종료 → 관련 Market.check_account_status → CV 배정 조회 순서입니다. CV 직접 출금은 거부합니다. 변경 전후 배정과 요청 마켓을 합쳐 검사하며, 차입·출금이 포함되면 기존 포지션도 담보 부족·가격 오류 시 전체 취소합니다. 채무가 없으면 가격 조회 없이 통과합니다. 상환·보충만 하는 거래는 가격 검사를 생략하고 부족분이 남는 보충도 허용합니다.</p></section><section id="verification"><div class="eyebrow">05 / LOCAL EVIDENCE</div><h2>구현과 함께 실행한 검증</h2><div class="grid2"><div class="panel"><h3>테스트 결과</h3><table><thead><tr><th>검증 묶음</th><th>통과</th><th>실패</th></tr></thead><tbody id="suites"></tbody></table><p class="small" style="margin-top:12px">통합 테스트에는 공용 계약까지 WASM으로 연결한 경로가 포함됩니다. 다른 통합 사례는 실제 컨트랙트의 네이티브 구현과 Factory가 배포한 Market·Vault WASM을 연결합니다. MockAuth는 호출 트리를 검사하며 실제 지갑 서명 및 네트워크 검증은 별도입니다.</p></div><div class="panel"><h3>권한과 실패 경로</h3><ul><li>Router 우회·서명 누락·만기 불일치 거절</li><li>마지막 담보 검사 실패 시 예치·현금·포지션 롤백</li><li>pause 및 담보 동결 중 현금 상환·배정 해제</li><li>만기 직전·정확한 만기·만기 이후 경계·청산 호출 거절</li><li>clawback 담보 부족 감지·보충·다른 시장 배정 격리</li><li>실제 3단계 개시·4단계 거절·하위 마켓 출처 검사</li><li>지정 차입자 제한·실패 시 상태 변경 취소</li><li>Oracle 가격·유효기간·메타데이터·장애 시 퇴장 검증</li></ul></div></div><div class="panel" style="margin-top:18px"><h3>전체 WASM 실행 시 로컬 자원 측정</h3><div class="table-scroll"><table><thead><tr><th>호출</th><th>Instructions</th><th>메모리</th><th>메모리 읽기 항목</th><th>쓰기 항목</th></tr></thead><tbody id="resources"></tbody></table></div><p class="small">soroban-sdk 호스트의 로컬 측정이며 현재 네트워크 한도 조회나 실제 수수료 시뮬레이션을 대신하지 않습니다. 이 테스트는 SDK의 호출별 자원 제한 검사를 유지하며, 테스트 설정·MockAuth 기록용 누적 budget만 초기화합니다.</p></div><input id="testSearch" type="search" placeholder="실행된 Rust 테스트 이름 검색" aria-label="테스트 검색"><div class="testlist" id="tests"></div><details class="panel" style="margin-top:18px"><summary>WASM 크기·해시 확인</summary><div class="table-scroll"><table><thead><tr><th>컨트랙트</th><th>크기</th><th>SHA-256</th></tr></thead><tbody id="artifacts"></tbody></table></div><p class="small"><a href="../out/protocol-verification/protocol-validation.json">검증 JSON·소스 해시 열기</a></p></details><pre>make protocol-test
# 현재 프로토콜 WASM 빌드 → Rust·설정 테스트 → 증빙 JSON → 이 HTML 재생성</pre></section>
<section id="edge-cases"><div class="eyebrow">EDGE CASE · IMPLEMENTED &amp; VERIFIED</div><h2>LTV 경계값 · 소수 인정액 · 큰 금액의 곱셈</h2>
<p>최종 건전성 검사는 <strong>채무가 담보 인정액보다 엄격히 작을 때만</strong> 통과합니다. Ethereum과 같은 동률 거부 규칙을 적용하면서, LTV 적용 중간값을 내림해 정상 출금을 막는 문제도 피합니다.</p>
<div class="grid2"><div class="panel"><h3>문제 · 단순히 &lt;로 바꾸면 부족합니다</h3>
<ul><li>기존 <code>채무 &lt;= floor(담보 가치 × LTV)</code>는 채무와 인정액이 같아도 통과했습니다.</li>
<li><code>채무 &lt; floor(담보 가치 × LTV)</code>로만 바꾸면 인정액 9000.9가 9000으로 내려가 채무 9000을 잘못 거부합니다.</li>
<li>금액은 i128에 들어가더라도, 그 값에 10000이나 LTV bps를 곱한 중간값은 i128 범위를 넘을 수 있습니다.</li></ul></div>
<div class="panel"><h3>Solution · U256 교차 곱</h3><pre>U256(만기 채무 P2) × 10000
    &lt;
U256(담보 가치) × U256(borrow_ltv)</pre>
<ul><li>나눗셈 없이 비교해 LTV 적용으로 생기는 소수 인정액을 보존합니다.</li>
<li>곱하기 전에 U256으로 변환합니다. 양수 i128 금액과 u32 LTV의 교차 곱은 U256 범위에 들어갑니다.</li>
<li>채무가 있으면 0 이하 담보 가치는 거부합니다. 채무가 없으면 가격 조회 없이 통과합니다.</li></ul>
<p class="small">담보 가치 자체를 구하는 PriceAdapter의 환산·반올림 정책은 그대로입니다. 이 해결책은 최종 LTV 비교의 추가 내림을 없앱니다.</p></div></div>
<div class="panel" style="margin-top:18px"><h3>경계값 비교 · LTV 90% = 9000 bps</h3>
<div class="table-scroll"><table><thead><tr><th>채무</th><th>담보 가치</th><th>담보 인정액</th><th>최종 결과</th></tr></thead><tbody>
<tr><td>8999</td><td>10000</td><td>9000</td><td>통과 · 인정액 미만</td></tr>
<tr><td>9000</td><td>10000</td><td>9000</td><td>거부 · 정확한 동률</td></tr>
<tr><td>9001</td><td>10000</td><td>9000</td><td>거부 · 인정액 초과</td></tr>
<tr><td>9000</td><td>10001</td><td>9000.9</td><td>통과 · 소수 단위 여유</td></tr>
</tbody></table></div>
<p><code>9000 × 10000 = 90000000 &lt; 10001 × 9000 = 90009000</code>이므로 마지막 사례는 통과합니다.</p>
<p class="small">정수 금액 단위를 단순화한 예시입니다. 9000.9는 계산상 인정액이며 토큰 금액 저장 형식을 소수형으로 바꾼 것이 아닙니다.</p></div>
<div class="panel" style="margin-top:18px"><h3>출금·배치에 적용한 결과</h3>
<pre>Router.withdraw / batch
  → CV 출금 호출 종료
  → 관련 Market의 최종 건전성 검사
      → 교차 곱이 엄격히 작음: 거래 확정
      → 동률·초과·가격 오류: 같은 거래 전체 취소
         (앞선 상환·unlock·현금/담보 전송·성공 이벤트 포함)</pre>
<p>요청에 직접 적지 않은 공유 CV의 마켓도 검사합니다. 상환·담보 보충만 하는 거래의 가격 장애 예외는 유지합니다.</p>
<h4>검증 완료</h4><ul>
<li><code>health_uses_strict_cross_products_without_rounding_or_overflow</code>: 경계 직전·동률·초과, 소수 인정액, 0·음수 가치, i128 최대 금액.</li>
<li><code>withdrawal_strict_ltv_boundary_and_fractional_headroom</code>: 실패 시 잔액·배정 유지와 성공 이벤트 취소, 소수 여유가 있으면 출금 성공.</li>
<li><code>equality_in_shared_market_rolls_back_repay_and_withdraw</code>: 다른 마켓의 동률로 앞선 상환까지 취소, 여유 확보 후 같은 배치 성공.</li></ul>
<p class="small">수정 커밋 <a href="https://github.com/radiusxyz/radius-stellar/commit/f476bfd">f476bfd</a> · 관련 <a href="https://github.com/radiusxyz/radius-stellar/issues/50">Edge Cases #50</a>, <a href="https://github.com/radiusxyz/radius-stellar/issues/58">Feat #58 · 완료</a>, <a href="https://github.com/radiusxyz/radius-stellar/issues/52">Withdraw #52 · 완료</a>. 해당 경계값 테스트를 보존하며 최신 전체 실행 결과는 이 페이지의 검증 표·증빙 JSON을 확인합니다. Testnet 배포를 뜻하지 않습니다.</p>
</div></section>
<section id="future-todo"><div class="eyebrow">FUTURE TODO</div><h2>앞으로 할 작업</h2><p class="small">미완료 작업과 추후 정책 결정 항목입니다. 기능 구현·운영 연결·실행 검증을 완료한 뒤 해당 작업을 완료 처리합니다.</p><div class="grid2">
<div class="panel"><h3>배포·사용자 화면</h3><ul>
<li>새 Factory·LendingTerms 생성자와 MarketParams, 13자리 지분 단위에 맞춰 바인딩·배포 도구·테스트넷 콘솔을 수정한다.</li>
<li>MarketRegistry부터 연결 계약·Factory 배포, Factory 승인, 정책 설정까지 배포 절차를 자동화한다.</li>
<li>참여자 화면과 관리자 화면을 분리하고 정책 상한은 읽기 전용으로 보여준다.</li>
<li>새 ABI·저장 구조에 맞는 계약을 Testnet에 배포하고 주소·WASM 해시를 기록한다.</li>
</ul><p class="small">관련 작업: <a href="https://github.com/radiusxyz/radius-stellar/issues/10">Market #10</a> · <a href="https://github.com/radiusxyz/radius-stellar/issues/18">MarketRegistry #18</a></p></div>
<div class="panel"><h3>운영 정책·TTL</h3><ul>
<li>관리자·KYC updater·비용 지급 계정과 Factory 승인 대기 시간을 결정한다.</li>
<li>운영 max_term·max_apr·담보 단계별 LTV·최소 채무를 확정하고 설정한다.</li>
<li>미구현 NAV 가격원 관리: 제안·대기·승인·활성화·제거 정책과 고정 Oracle 주소 아래의 가격원 전환을 구현한다. 현재 기존 마켓의 어댑터·floor는 고정되어 있다.</li>
<li>전체 계약·코드·persistent 키 목록을 Keeper에 등록한다. Registry의 승인·제안·마켓·지분·목록 키도 포함한다.</li>
<li>TTL 점검 주기·비용 예산·실패 알림·재시도·아카이브 복원 절차를 운영 환경에 연결한다.</li>
</ul><p class="small">관련 작업: <a href="https://github.com/radiusxyz/radius-stellar/issues/16">TTL Risk #16</a> · <a href="../config/maintenance/README.md">Keeper 실행 안내</a></p></div>
<div class="panel"><h3>실제 자산·자격 연동</h3><ul>
<li>WisdomTree KYC 공급자 조회·지갑 매핑·PermissionAdapter 동기화 서비스를 연결한다.</li>
<li>승인 만료·철회 반영 시간과 공급자 장애 시 재시도·운영 대응 정책을 확정한다.</li>
<li>실제 담보·대출 자산 주소와 발행자 승인 절차를 확인하고 연동 검증한다.</li>
<li>Future TODO #47: 운영용 온체인 NAV 피드·자산 매핑 연결과 실제 관측 검증은 보류한다. max_age 설정 범위 60초~72시간은 계약에 구현되어 있으며 운영값은 피드 갱신 주기에 맞춰 결정한다.</li>
</ul></div>
<div class="panel" id="apr-edge-cases"><div class="eyebrow">EDGE CASE · DECISION PENDING</div><h3>금리 정밀도와 Ethereum 변환</h3>
<p>현재 APR은 정수 <code>u32</code> bps입니다. <code>10000 = 100%</code>이며 최소 간격은 <strong>0.01%포인트</strong>입니다. Stellar 자체의 제한이 아니라 현재 프로토콜의 표현 방식입니다.</p>
<table><thead><tr><th>입력 금리</th><th>bps 값</th><th>현재 표현</th></tr></thead><tbody><tr><td>5.25%</td><td>525</td><td>정확히 가능</td></tr><tr><td>5.255%</td><td>525.5</td><td>정수 필드로 정확히 표현 불가</td></tr></tbody></table>
<p>Ethereum <code>fe209c2</code>는 WAD APR(<code>1e18 = 100%</code>)을 사용합니다. WAD 값이 <code>1e14</code>로 나누어떨어질 때 정수 bps로 정확히 변환됩니다. 금리 입력 정밀도는 토큰 소수점 및 최종 이자 금액의 올림과 별개입니다.</p>
<h4>Future TODO · 미완료</h4><ul>
<li>1 bps 미만 금리가 필요한지 결정하고, 정수 bps 유지 또는 더 세밀한 고정소수점 단위를 선택한다.</li>
<li>WAD → Stellar 변환의 거부·반올림 정책을 확정한다. 정책 확정 전 자동 절삭·반올림을 도입하지 않는다.</li>
<li>UI 입력·표시, max_apr, Factory 검증 및 마켓 스냅샷의 단위를 일치시킨다.</li>
<li>0·최소 양수·최대 금리·범위 초과, 5.25%·5.255%와 bps 경계값을 검증한다.</li>
<li>ACT/360·ACT/365 및 여러 시점 추가 차입의 만기 채무를 Ethereum과 비교한다.</li>
<li>작은 원금·짧은 기간의 이자 올림, 큰 금액·기간의 중간 연산 및 i128 한계를 검증한다.</li>
<li>단위 변경 시 ABI·저장 구조·기존 스냅샷·배포 마이그레이션 정책을 정한다.</li>
</ul><p class="small">현재 금리 단위와 계산 코드는 변경하지 않았습니다. 관련 작업: <a href="https://github.com/radiusxyz/radius-stellar/issues/50">Task #50 · Edge Cases and Precision Review</a></p></div>
<div class="panel"><h3>후속 금융 기능 · 정책 결정 필요</h3><ul>
<li>이자 수수료 즉시 전송과 전송 실패 시 LV 보류·collect_fees 후속 지급은 구현되어 있다. 운영 수수료율·수령자 권한을 확정하고 Testnet에서 실제 전송을 검증한다.</li>
<li>담보 청산·할인·부분 청산·손실 정산 정책을 확정한 뒤 구현한다.</li>
<li>청산 구현 시 압류 상태 시작·종료를 연결한다. 현재 상환의 압류 거부 검사는 내부 상태를 설정한 단위 테스트로 검증하며 공개 청산 실행은 미지원이다.</li>
<li>조기 상환 repay_accrued·repay_accrued_at의 이자 할인·대여자 합의·시각 고정 정책은 Future TODO로 보류한다.</li>
<li>미실현 손실의 평가·회계 반영 방식이 필요한지 검토한다.</li>
</ul><p class="small">관련 작업: <a href="https://github.com/radiusxyz/radius-stellar/issues/17">Protocol Fee Settlement #17</a></p></div>
<div class="panel"><h3>실행 검증·출시 준비</h3><ul>
<li>현재 버전의 생성·예치·대출·상환·환매·재담보 시나리오를 Testnet에서 실행하고 거래 증빙을 남긴다.</li>
<li>Factory 승인 대기·취소, pause, 자격 철회, 만기 직전·정확한 만기·만기 이후 경계를 실제 거래로 검증한다.</li>
<li>SDK 29 연결 변경을 포함해 외부 보안 검토와 테스트 커버리지 점검을 진행한다.</li>
<li>Mainnet 적용 전 배포 주소·정책·운영 권한과 장애 대응 절차를 최종 확인한다.</li>
</ul><p class="small">관련 작업: <a href="https://github.com/radiusxyz/radius-stellar/issues/3">WASM 시나리오 #3</a> · <a href="https://github.com/radiusxyz/radius-stellar/issues/4">기능 검증 #4</a></p></div>
</div></section>
<footer class="footer">RADIUS · 저장소 소스와 로컬 검증 결과로 생성한 문서. <a href="repo-infra-on-stellar-technical-architecture.ko.html">원문 v1.1</a> · <a href="vault-authorization.md">권한 문서</a> · <a href="../out/protocol-verification/protocol-validation.json">검증 증빙</a><br>이 파일은 외부 라이브러리·CDN 없이 브라우저에서 열 수 있습니다.</footer></main>
<script id="data" type="application/json">__DATA__</script><script>
const D=JSON.parse(document.querySelector('#data').textContent), E=D.evidence;
const $=s=>document.querySelector(s),esc=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
$('#stats').innerHTML=[[D.contracts.length,'실제 컨트랙트 · 각각 독립 WASM'],[E.total_passed,'로컬 테스트 통과'],['3단계','실제 재담보 개시 검증'],['1회 서명','차입자의 개시 승인 트리']].map(([a,b])=>`<div class="stat"><b>${a}</b><span>${b}</span></div>`).join('');
const coords={nav_oracle:[370,540],price_feed_adapter:[55,540],market_registry:[990,540],permission_adapter:[990,410],protocol_config:[990,220],participant_registry:[360,30],market_factory:[675,30],fixed_price_adapter:[990,30],repo_router:[55,220],repo_market:[370,220],collateral_vault_factory:[55,410],collateral_vault:[370,410],lending_vault:[685,410]};
const edges=[['nav-source','nav_oracle','price_feed_adapter'],['fr','market_factory','participant_registry'],['rp','participant_registry','permission_adapter'],['mr','repo_market','participant_registry'],['fp','market_factory','protocol_config'],['rm','repo_router','repo_market'],['rc','repo_router','collateral_vault'],['mc','repo_market','collateral_vault'],['ml','repo_market','lending_vault'],['ma','repo_market','fixed_price_adapter'],['rg','repo_router','participant_registry'],['fm','market_factory','repo_market'],['fl','market_factory','lending_vault'],['fc','collateral_vault_factory','collateral_vault']];
$('#nodes').innerHTML=D.contracts.map(c=>{let [x,y]=coords[c.id];return `<g tabindex="0" role="button" aria-label="${c.name} 상세" class="node" data-id="${c.id}" transform="translate(${x},${y})"><rect width="190" height="82" rx="12"/><text x="15" y="32">${c.name}</text><text class="sub" x="15" y="57">${c.group}</text></g>`}).join('');
$('#edges').innerHTML=edges.map(([id,a,b])=>{let [x,y]=coords[a],[xx,yy]=coords[b];let path;if(y===yy){let forward=xx>x;path=`M${x+(forward?190:0)} ${y+41}L${xx+(forward?0:190)} ${yy+41}`;}else if(id==='rp'){path=`M${x+190} ${y+65}H1195V${yy+41}H${xx+190}`;}else if(id==='fl'){path=`M${x+190} ${y+41}H960V451H${xx+190}`;}else{let down=yy>y;path=`M${x+95} ${y+(down?82:0)}L${xx+95} ${yy+(down?0:82)}`;}return `<path id="edge-${id}" class="edge" d="${path}"/>`}).join('');
function select(id){const c=D.contracts.find(c=>c.id===id);document.querySelectorAll('.node').forEach(n=>n.classList.toggle('selected',n.dataset.id===id));$('#detail').innerHTML=`<span class="badge">구현 · 로컬 검증</span><h3 style="margin-top:16px">${c.name}</h3>${renderEffect(c.description)}${renderEffect(c.authority)}<a href="${c.source}">소스 보기 ↗</a><p class="small">${c.lines}줄 · 공개 함수 ${c.api.length}개 묶음</p>`;}
document.querySelectorAll('.node').forEach(n=>{n.onclick=()=>{select(n.dataset.id);$('.map-contract').open=true;};n.onkeydown=e=>{if(e.key==='Enter'||e.key===' '){e.preventDefault();select(n.dataset.id);$('.map-contract').open=true}}});select('repo_market');
__MAP_SCRIPT__
function designBlocks(blocks){return blocks.map(b=>b.type==='table'?`<div class="table-scroll"><table><thead><tr>${b.headers.map(h=>`<th>${esc(h)}</th>`).join('')}</tr></thead><tbody>${b.rows.map(row=>`<tr>${row.map(cell=>`<td>${esc(cell)}</td>`).join('')}</tr>`).join('')}</tbody></table></div>`:b.type==='list'?`<ul>${b.items.map(t=>`<li>${esc(t)}</li>`).join('')}</ul>`:`${renderEffect(b.text)}`).join('');}
function cards(){const q=$('#contractSearch').value.toLowerCase();const matches=D.contracts.filter(c=>JSON.stringify(c).toLowerCase().includes(q));$('#cards').innerHTML=matches.map(c=>`<article class="panel card contract-card" id="contract-${c.id}"><div><span class="pill">${esc(c.group)}</span><h3>${esc(c.name)}</h3>${renderEffect(c.description)}</div><div class="contract-columns"><div>${c.id==='lending_vault'?`<div class="connector-role"><h4>ERC-4626 · SEP-56 · OpenZeppelin의 관계</h4><p><strong>ERC-4626:</strong> 자산 예치와 지분 발행·환매 모델의 기반이 되는 Ethereum 토큰화 볼트 표준입니다.</p><p><strong>SEP-56:</strong> 이 모델을 바탕으로 Stellar용 볼트 인터페이스를 정의한 초안(Draft)입니다. 표준 문서이며 배포된 컨트랙트가 아닙니다.</p><p><strong>OpenZeppelin Stellar Contracts:</strong> 실제 사용하는 Rust 볼트 구현입니다. 자산·지분 환산, 예치·발행·인출·환매 기능을 제공합니다.</p><p><strong>우리 LendingVault:</strong> 이 구현에 고정 대여자·Market 권한, 내부 현금·현재 발생 채무·수수료 회계와 지분 offset 6을 추가합니다. 현금은 별도의 SAC가 관리하고 LV 지분은 LendingVault가 발행합니다.</p><p>따라서 “SEP-56이라는 컨트랙트를 사용한다”보다는 “OpenZeppelin의 ERC-4626 기반 Stellar용 볼트 구현을 사용하며, SEP-56 초안을 관련 인터페이스로 참고한다”가 정확합니다. 오른쪽의 “OpenZeppelin SEP-56 볼트”는 Notion 설계 원문의 표현입니다.</p><p class="small"><a href="https://docs.openzeppelin.com/stellar-contracts/tokens/vault/vault" target="_blank" rel="noreferrer">OpenZeppelin 공식 Vault 문서 ↗</a> · <a href="https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0056.md" target="_blank" rel="noreferrer">SEP-56 초안 ↗</a> · <a href="../vendor/openzeppelin/README.md">재사용 버전·라이선스·SDK 조정</a></p></div>`:''}<h4>현재 구현 · 주요 공개 함수</h4><ul class="current-apis">${c.api.map(a=>`<li><code>${esc(a)}</code></li>`).join('')}</ul><div class="auth"><strong>필요 승인 / 권한</strong>${renderEffect(c.authority)}</div><h4>설계와 대조 · 실제 사용 시 확인</h4><ul>${c.design.implementation_notes.map(n=>`<li>${esc(n)}</li>`).join('')}</ul><a class="small" href="${c.source}">현재 Rust 소스 보기 ↗</a></div><details class="contract-design"><summary>${c.id==='protocol_config'?'현재 코드 기반 추가 구현':'과거 Notion 2.1 · 현재 API와 구분'} · ${esc(c.design.name)} · 책임 / 함수·호출자·효과</summary>${designBlocks(c.design.blocks)}</details></div></article>`).join('')||'<p class="panel">일치하는 컨트랙트가 없습니다.</p>';}
$('#contractSearch').oninput=cards;cards();
$('#contract-storage').innerHTML=designBlocks(D.contract_spec.contracts['스토리지'].blocks);
$('#suites').innerHTML=E.suites.map(s=>`<tr><td>${s.name}</td><td>${s.passed}</td><td>${s.failed}</td></tr>`).join('');const resourceNames={open:'개시',repay:'상환',maturity:'만기 확인',liquidate:'청산'};$('#resources').innerHTML=Object.entries(E.all_wasm_resources).map(([k,v])=>`<tr><td>${resourceNames[k]||k}</td><td>${v.instructions.toLocaleString()}</td><td>${(v.mem_bytes/1e6).toFixed(2)} MB</td><td>${v.memory_read_entries}</td><td>${v.write_entries}</td></tr>`).join('');$('#artifacts').innerHTML=E.artifacts.map(a=>`<tr><td>${a.name}</td><td>${a.bytes.toLocaleString()} B</td><td class="hash">${a.sha256}</td></tr>`).join('');
function tests(){let q=$('#testSearch').value.toLowerCase();$('#tests').innerHTML=D.tests.filter(t=>(t.suite+t.name).toLowerCase().includes(q)).map(t=>`<div class="testitem"><span>${t.suite}</span><br>${t.name}</div>`).join('');}$('#testSearch').oninput=tests;tests();




</script></body></html>'''
# 템플릿의 데이터 자리표시자를 교체하여 기존 HTML 보고서를 덮어쓴다.
# 정적 설명과 동적 템플릿의 일반 문단을 항목식으로 표시한다. 경로·배지·짧은 메타 정보는 유지한다.
def bullet_paragraph(match):
    attrs, body = match.groups()
    if any(marker in attrs for marker in ['map-route', 'badge', 'eyebrow']):
        return match.group(0)
    # 함수명·URL·소수점은 보존하고 한국어 문장 경계만 나눈다.
    body = re.sub(r'(?<=다\.)\s+', '</li><li>', body)
    return '<ul' + attrs + '><li>' + body + '</li></ul>'
page = page.replace('__MAP_SCRIPT__', (ROOT/'scripts/protocol-map.js').read_text())
page = re.sub(r'<p\b([^>]*)>(.*?)</p>', bullet_paragraph, page, flags=re.S)
# 설명 종결을 항목식(함·됨·임·없음)으로 통일한다. 원본 인용 데이터 파일은 수정하지 않는다.
def concise_ending(match):
    word = match.group(0)
    special = {'만듭니다': '만듦', '건너뜁니다': '건너뜀'}
    if word in special:
        return special[word]
    if word.endswith('습니다'):
        return word[:-3] + '음'
    stem = word[:-2]  # '니다' 제거 후 받침 ㅂ을 ㅁ으로 변경
    if stem and 0xAC00 <= ord(stem[-1]) <= 0xD7A3 and (ord(stem[-1]) - 0xAC00) % 28 == 17:
        return stem[:-1] + chr(ord(stem[-1]) - 1)
    return word
rendered = page.replace('__DATA__', encoded)
rendered = re.sub(r'[가-힣]+니다', concise_ending, rendered)
# HTML 설명의 종결 마침표만 제거하고 JS 데이터의 문장 경계는 목록 렌더링에 사용함
rendered = re.sub(r'([가-힣])\.(?=</|\n)', r'\1', rendered)
(ROOT/'docs/protocol-implementation.ko.html').write_text(rendered)
print('Rendered docs/protocol-implementation.ko.html')
