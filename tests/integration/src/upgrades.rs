//! 다음 배포용 WASM의 지연된 교체, 신규 마켓 코드 선택, 기존 약정 불변성을 검증함
use super::*;
use radius_lending_vault::LendingVaultClient;
use radius_market_factory::MarketCode;
use radius_nav_oracle::NavOracleClient;
use radius_permission_adapter::PermissionAdapterClient;
use radius_repo_types::MarketRequest;
use soroban_sdk::Executable;

const PERMISSION: &[u8] = include_bytes!("../../../artifacts/radius_permission_adapter.wasm");
const NAV: &[u8] = include_bytes!("../../../artifacts/radius_nav_oracle.wasm");

// 같은 ABI와 저장 형식을 유지한 채 custom section을 추가해 다른 실행 코드 해시를 생성함
fn revision(e: &Env, wasm: &[u8]) -> BytesN<32> {
    let mut bytes = wasm.to_vec();
    bytes.extend_from_slice(b"\0\x05\x03rev\x02");
    e.deployer().upload_contract_wasm(bytes.as_slice())
}

fn permission(f: &F) -> Address {
    ParticipantRegistryClient::new(&f.e, &f.registry).permission_adapter()
}

#[test]
fn adapter_upgrade_requires_code_admin_exact_hash_and_delay() {
    let f = F::wasm();
    let e = &f.e;
    let id = permission(&f);
    let adapter = PermissionAdapterClient::new(e, &id);
    let original = id.executable();
    let hash = revision(e, PERMISSION);
    let now = e.ledger().timestamp();
    let until = now + DAY + 1;
    adapter.set_approval(&f.a, &f.coll, &until);
    assert_eq!(adapter.updater(), f.admin);
    assert_eq!(adapter.upgrade_admin(), f.third);
    assert!(adapter
        .try_propose_upgrade(&e.deployer().upload_contract_wasm(PERMISSION))
        .is_err());
    assert!(adapter
        .try_propose_upgrade(&BytesN::from_array(e, &[0; 32]))
        .is_err());
    // KYC updater 서명만 제공하면 코드 교체 제안은 거절됨
    e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &id,
            fn_name: "propose_upgrade",
            args: (hash.clone(),).into_val(e),
            sub_invokes: &[],
        },
    }]);
    assert!(adapter.try_propose_upgrade(&hash).is_err());
    assert_eq!(adapter.pending_upgrade(), None);
    e.mock_all_auths();
    adapter.propose_upgrade(&hash);
    assert!(adapter.try_propose_upgrade(&hash).is_err());
    let plan = adapter.pending_upgrade().unwrap();
    assert_eq!(plan.ready_at, now + DAY);
    e.ledger().set_timestamp(plan.ready_at - 1);
    assert!(adapter.try_execute_upgrade(&hash).is_err());
    e.ledger().set_timestamp(plan.ready_at);
    assert!(adapter
        .try_execute_upgrade(&BytesN::from_array(e, &[9; 32]))
        .is_err());
    e.mock_auths(&[]);
    assert!(adapter.try_cancel_upgrade().is_err());
    assert!(adapter.try_execute_upgrade(&hash).is_err());
    assert_eq!(adapter.pending_upgrade(), Some(plan));
    assert_eq!(id.executable(), original);
    e.mock_all_auths();
    adapter.execute_upgrade(&hash);
    assert_eq!(id.executable(), Some(Executable::Wasm(hash.clone())));
    assert_eq!(adapter.pending_upgrade(), None);
    assert!(adapter.try_execute_upgrade(&hash).is_err());
    assert_eq!(adapter.updater(), f.admin);
    assert_eq!(adapter.upgrade_admin(), f.third);
    assert!(adapter.is_approved(&f.a, &f.coll));
    e.ledger().set_timestamp(until);
    assert!(!adapter.is_approved(&f.a, &f.coll));
}

#[test]
fn adapter_missing_wasm_rolls_back_and_proposal_can_be_cancelled() {
    let f = F::wasm();
    let e = &f.e;
    let id = permission(&f);
    let c = PermissionAdapterClient::new(e, &id);
    let original = id.executable();
    let missing = BytesN::from_array(e, &[7; 32]);
    c.propose_upgrade(&missing);
    let plan = c.pending_upgrade().unwrap();
    e.ledger().set_timestamp(plan.ready_at);
    assert!(c.try_execute_upgrade(&missing).is_err());
    assert_eq!(id.executable(), original);
    assert_eq!(c.pending_upgrade(), Some(plan));
    c.cancel_upgrade();
    assert_eq!(c.pending_upgrade(), None);
    assert!(c.is_approved(&f.a, &f.coll));
}

#[test]
fn oracle_owner_change_cancels_pending_code_and_preserves_feed() {
    let f = F::managed_nav();
    let e = &f.e;
    let id = LendingVaultClient::new(e, &f.lv).nav_policy().adapter;
    let oracle = NavOracleClient::new(e, &id);
    let source = oracle.active_source();
    let hash = revision(e, NAV);
    let original = id.executable();
    e.mock_auths(&[]);
    assert!(oracle.try_propose_upgrade(&hash).is_err());
    e.mock_all_auths();
    oracle.propose_upgrade(&hash);
    oracle.transfer_ownership(&Some(f.third.clone()));
    oracle.accept_ownership();
    assert_eq!(oracle.pending_upgrade(), None);
    assert!(oracle.try_execute_upgrade(&hash).is_err());
    oracle.propose_upgrade(&hash);
    let at = oracle.pending_upgrade().unwrap().ready_at;
    e.ledger().set_timestamp(at - 1);
    assert!(oracle.try_execute_upgrade(&hash).is_err());
    assert_eq!(id.executable(), original);
    e.ledger().set_timestamp(at);
    oracle.execute_upgrade(&hash);
    assert_eq!(id.executable(), Some(Executable::Wasm(hash)));
    assert_eq!(oracle.owner(), f.third);
    assert_eq!(oracle.active_source(), source);
    assert!(oracle.is_approved(&source));
    assert_eq!(oracle.collateral(), f.coll);
    assert_eq!(oracle.get_price(), 10_000_000);
    assert!(f.market().navAboveFloor());
}

#[test]
fn factory_versions_only_new_pairs_and_preserves_existing_settlement() {
    let f = F::wasm();
    let e = &f.e;
    f.open();
    let factory = MarketFactoryClient::new(e, &f.factory);
    let old = factory.active_code();
    let v2 = MarketCode {
        version: 2,
        market_hash: revision(e, MARKET),
        vault_hash: revision(e, LV),
    };
    let cfg = f.market().config();
    let before = f.market().position(&f.a);
    let cv = CollateralClient::new(e, &f.cv);
    let lv = LendingVaultClient::new(e, &f.lv);
    let shares = lv.balance(&f.b);
    let vault_code = f.cv.executable();
    assert_eq!(old.version, 1);
    assert_eq!(factory.market_code(&f.m), Some(old.clone()));
    assert_eq!(factory.market_code(&f.cv), None);
    assert_eq!(factory.code_admin(), f.admin);
    assert!(factory.try_propose_code(&old).is_err());
    assert!(factory
        .try_propose_code(&MarketCode {
            version: 2,
            ..old.clone()
        })
        .is_err());
    assert!(factory
        .try_propose_code(&MarketCode {
            version: 3,
            ..v2.clone()
        })
        .is_err());
    assert!(factory
        .try_propose_code(&MarketCode {
            vault_hash: v2.market_hash.clone(),
            ..v2.clone()
        })
        .is_err());
    e.mock_auths(&[]);
    assert!(factory.try_propose_code(&v2).is_err());
    e.mock_all_auths();
    factory.propose_code(&v2);
    factory.cancel_code();
    assert_eq!(factory.pending_code(), None);
    factory.propose_code(&v2);
    let proposal = factory.pending_code().unwrap();
    assert_eq!(proposal.ready_at, e.ledger().timestamp() + DAY);
    assert!(factory.try_propose_code(&v2).is_err());
    e.ledger().set_timestamp(proposal.ready_at - 1);
    assert!(factory.try_activate_code(&v2).is_err());
    assert_eq!(factory.active_code(), old);
    e.ledger().set_timestamp(proposal.ready_at);
    e.mock_auths(&[]);
    assert!(factory.try_activate_code(&v2).is_err());
    assert!(factory.try_cancel_code().is_err());
    e.mock_all_auths();
    assert!(factory
        .try_activate_code(&MarketCode {
            vault_hash: old.vault_hash.clone(),
            ..v2.clone()
        })
        .is_err());
    assert_eq!(factory.pending_code(), Some(proposal));
    factory.activate_code(&v2);
    assert_eq!(factory.active_code(), v2);
    assert_eq!(factory.pending_code(), None);
    assert!(factory.try_activate_code(&v2).is_err());
    let mut request = MarketRequest::from(&cfg.params);
    request.apr += 1;
    assert!(factory.try_create_market_at_version(&request, &1).is_err());
    let (new, new_lv) = factory.create_market_at_version(&request, &2);
    assert_eq!(factory.market_code(&new), Some(v2.clone()));
    assert_eq!(new.executable(), Some(Executable::Wasm(v2.market_hash)));
    assert_eq!(new_lv.executable(), Some(Executable::Wasm(v2.vault_hash)));
    assert_eq!(factory.market_code(&f.m), Some(old.clone()));
    assert_eq!(f.m.executable(), Some(Executable::Wasm(old.market_hash)));
    assert_eq!(f.lv.executable(), Some(Executable::Wasm(old.vault_hash)));
    assert_eq!(f.cv.executable(), vault_code);
    assert_eq!(f.market().config(), cfg);
    assert_eq!(f.market().position(&f.a), before);
    assert_eq!(cv.allocation(&f.m), 10000);
    assert_eq!(lv.balance(&f.b), shares);
    e.ledger().set_timestamp(cfg.params.maturity);
    assert_eq!(f.market().repay(&f.a, &f.a), 9090);
    assert_eq!(cv.allocation(&f.m), 0);
    RepoRouterClient::new(e, &f.router).withdraw(&f.a, &f.m, &10000);
    let preview = lv.preview_redeem(&shares);
    assert_eq!(lv.redeem(&shares, &f.b, &f.b, &f.b), preview);
    assert_eq!(lv.total_supply(), 0);
}

#[test]
fn oracle_code_delay_respects_longer_source_policy() {
    let f = F::managed_nav();
    let e = &f.e;
    let id = LendingVaultClient::new(e, &f.lv).nav_policy().adapter;
    let source = NavOracleClient::new(e, &id).active_source();
    let slow = e.register(NAV, (f.admin.clone(), f.coll.clone(), source, 3 * DAY));
    let oracle = NavOracleClient::new(e, &slow);
    let hash = revision(e, NAV);
    let start = e.ledger().timestamp();
    oracle.propose_upgrade(&hash);
    assert_eq!(oracle.pending_upgrade().unwrap().ready_at, start + 3 * DAY);
    e.ledger().set_timestamp(start + DAY);
    assert!(oracle.try_execute_upgrade(&hash).is_err());
    e.ledger().set_timestamp(start + 3 * DAY);
    oracle.execute_upgrade(&hash);
    assert_eq!(oracle.source_delay(), 3 * DAY);
}

#[test]
fn unavailable_new_code_cannot_partially_register_a_market() {
    let f = F::wasm();
    let e = &f.e;
    let factory = MarketFactoryClient::new(e, &f.factory);
    let old = factory.active_code();
    let bad = MarketCode {
        version: 2,
        vault_hash: BytesN::from_array(e, &[77; 32]),
        ..old.clone()
    };
    let mut request = MarketRequest::from(&f.market().config().params);
    request.apr += 1;
    factory.propose_code(&bad);
    e.ledger()
        .set_timestamp(factory.pending_code().unwrap().ready_at);
    factory.activate_code(&bad);
    // 두 번째 배포가 실패한 뒤 같은 조건으로 다시 생성할 수 있어야 함
    assert!(factory.try_create_market_at_version(&request, &2).is_err());
    assert_eq!(factory.market_code(&f.m), Some(old.clone()));
    let recovery = MarketCode { version: 3, ..old };
    factory.propose_code(&recovery);
    e.ledger()
        .set_timestamp(factory.pending_code().unwrap().ready_at);
    factory.activate_code(&recovery);
    let (new, _) = factory.create_market(&request);
    assert_eq!(factory.market_code(&new), Some(recovery));
}
