//! [유형: ProtocolConfig 단위] 권한·설정 범위·삭제·버전·TTL을 실제 계약으로 검증한다.
//! 실행: cargo test --manifest-path protocol_config/Cargo.toml --locked --offline
use super::*;
use soroban_sdk::{
    testutils::{storage::Persistent, Address as _, Ledger, MockAuth, MockAuthInvoke},
    IntoVal,
};
#[contract]
struct Dependency;
#[contractimpl]
impl Dependency {
    pub fn ping() {}
}
struct F {
    e: Env,
    admin: Address,
    id: Address,
    asset: Address,
    dependency: Address,
}
impl F {
    fn new() -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        e.mock_all_auths();
        let admin = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let dependency = e.register(Dependency, ());
        let id = e.register(ProtocolConfig, (admin.clone(), 3u32));
        Self {
            e,
            admin,
            id,
            asset,
            dependency,
        }
    }
    fn client(&self) -> ProtocolConfigClient<'_> {
        ProtocolConfigClient::new(&self.e, &self.id)
    }
    fn profile(&self) -> CollateralProfile {
        CollateralProfile {
            collateral_vault_factory: self.dependency.clone(),
            price_adapter: self.dependency.clone(),
            participants: self.dependency.clone(),
        }
    }
    fn lending(&self) -> LendingPolicy {
        LendingPolicy {
            min_debt: 100_000_000,
            day_count_basis: 360,
        }
    }
}
// [유형: 권한] 모든 변경 진입점은 서명 없이 거부되며, 정확한 관리자 승인만 허용한다.
#[test]
fn mutations_require_admin_and_exact_authorization_succeeds() {
    let f = F::new();
    let c = f.client();
    c.set_lending_asset(&f.asset, &f.lending());
    c.set_collateral(&f.asset, &f.profile());
    let revision = c.policy().revision;
    f.e.mock_auths(&[]);
    assert!(c.try_set_fee(&1, &Some(f.admin.clone())).is_err());
    assert!(c.try_set_max_depth(&2).is_err());
    assert!(c.try_set_lending_asset(&f.asset, &f.lending()).is_err());
    assert!(c.try_remove_lending_asset(&f.asset).is_err());
    assert!(c.try_set_collateral(&f.asset, &f.profile()).is_err());
    assert!(c.try_remove_collateral(&f.asset).is_err());
    assert!(c.try_set_borrow_ltv(&f.asset, &1, &9000).is_err());
    assert_eq!(c.policy().revision, revision);
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &f.id,
            fn_name: "set_max_depth",
            args: (2u32,).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    c.set_max_depth(&2);
    assert_eq!(c.policy().max_rehypothecation_depth, 2);
}
// [유형: 자산별 설정] 실제 SAC별 금액 단위와 정책을 분리하고 미등록 항목은 None으로 반환한다.
#[test]
fn asset_policies_are_independent_and_revision_is_monotonic() {
    let f = F::new();
    let c = f.client();
    let other =
        f.e.register_stellar_asset_contract_v2(f.admin.clone())
            .address();
    assert_eq!(c.lending_policy(&f.asset), None);
    c.set_lending_asset(&f.asset, &f.lending());
    c.set_lending_asset(
        &other,
        &LendingPolicy {
            min_debt: 7,
            day_count_basis: 365,
        },
    );
    assert_eq!(c.lending_policy(&f.asset), Some(f.lending()));
    assert_eq!(c.lending_policy(&other).unwrap().min_debt, 7);
    assert_eq!(c.lending_policy(&other).unwrap().day_count_basis, 365);
    assert_eq!(c.policy().revision, 2);
    c.remove_lending_asset(&f.asset);
    assert_eq!(c.lending_policy(&f.asset), None);
    assert_eq!(c.lending_policy(&other).unwrap().min_debt, 7);
    assert_eq!(c.lending_policy(&other).unwrap().day_count_basis, 365);
}
// [유형: 입력 경계·롤백] 366·0·음수·잘못된 주소를 거부하고 이전 정책/버전을 보존한다.
#[test]
fn invalid_values_do_not_modify_configuration() {
    let f = F::new();
    let c = f.client();
    c.set_lending_asset(&f.asset, &f.lending());
    let before = c.policy();
    for days in [0, 359, 364, 366] {
        assert!(c
            .try_set_lending_asset(
                &f.asset,
                &LendingPolicy {
                    min_debt: 1,
                    day_count_basis: days
                }
            )
            .is_err());
    }
    for debt in [0, -1] {
        assert!(c
            .try_set_lending_asset(
                &f.asset,
                &LendingPolicy {
                    min_debt: debt,
                    day_count_basis: 360
                }
            )
            .is_err());
    }
    assert!(c
        .try_set_lending_asset(&f.dependency, &f.lending())
        .is_err());
    for depth in [0, 4, u32::MAX] {
        assert!(c.try_set_max_depth(&depth).is_err());
    }
    assert!(c.try_set_fee(&10001, &Some(f.admin.clone())).is_err());
    assert!(c.try_set_fee(&1, &None).is_err());
    let mut invalid = f.profile();
    invalid.price_adapter = Address::generate(&f.e);
    assert!(c.try_set_collateral(&f.asset, &invalid).is_err());
    assert_eq!(c.policy(), before);
    assert_eq!(c.lending_policy(&f.asset), Some(f.lending()));
}
// [유형: 담보·단계 설정] LTV를 담보/단계별 보관하고 삭제 후 재등록 시 이전 LTV가 부활하지 않는다.
#[test]
fn profiles_and_depth_ltv_are_explicit_and_delisting_clears_ltv() {
    let f = F::new();
    let c = f.client();
    assert!(c.try_set_borrow_ltv(&f.asset, &1, &9000).is_err());
    c.set_collateral(&f.asset, &f.profile());
    c.set_borrow_ltv(&f.asset, &1, &9000);
    c.set_borrow_ltv(&f.asset, &2, &8000);
    assert_eq!(c.collateral_profile(&f.asset), Some(f.profile()));
    assert_eq!(c.borrow_ltv(&f.asset, &1), Some(9000));
    assert_eq!(c.borrow_ltv(&f.asset, &2), Some(8000));
    for ltv in [0, 10001] {
        assert!(c.try_set_borrow_ltv(&f.asset, &1, &ltv).is_err());
    }
    c.remove_collateral(&f.asset);
    c.set_collateral(&f.asset, &f.profile());
    assert_eq!(c.borrow_ltv(&f.asset, &1), None);
}
// [유형: 수수료 설정] 설정 저장과 실제 수수료 정산을 구분한다. 수수료 설정과 무관한 배포·정산은 통합 테스트 대상이다.
#[test]
fn fee_configuration_requires_recipient_and_can_be_disabled() {
    let f = F::new();
    let c = f.client();
    c.set_fee(&200, &Some(f.admin.clone()));
    assert_eq!(c.policy().fee_bps, 200);
    c.set_fee(&0, &None);
    assert_eq!(c.policy().fee_recipient, None);
}
// [유형: TTL] 읽은 자산 정책 키는 임계값 아래에서 연장되어 미사용 키와 독립적으로 관리된다.
#[test]
fn reads_extend_persistent_policy_ttl() {
    let f = F::new();
    let c = f.client();
    c.set_lending_asset(&f.asset, &f.lending());
    f.e.ledger().set_sequence_number(420_000);
    let before = f.e.as_contract(&f.id, || {
        f.e.storage()
            .persistent()
            .get_ttl(&Key::Lending(f.asset.clone()))
    });
    assert!(before < 100_000);
    c.lending_policy(&f.asset);
    let after = f.e.as_contract(&f.id, || {
        f.e.storage()
            .persistent()
            .get_ttl(&Key::Lending(f.asset.clone()))
    });
    assert!(after >= 500_000);
}

// [유형: 장기 보존] 거래가 없어도 주기적 유지 호출로 초기 TTL보다 오래 정책을 유지한다.
// 관리자 서명 없이 TTL만 연장하며 정책 값과 설정 버전은 그대로 보존한다.
#[test]
fn permissionless_maintenance_preserves_all_asset_keys_across_ttl_cycles() {
    let f = F::new();
    let c = f.client();
    c.set_lending_asset(&f.asset, &f.lending());
    c.set_collateral(&f.asset, &f.profile());
    for depth in 1..=3 {
        c.set_borrow_ltv(&f.asset, &depth, &(9500 - depth * 500));
    }
    let policy = c.policy();
    f.e.mock_auths(&[]);
    for sequence in [420_000, 840_000, 1_260_000] {
        f.e.ledger().set_sequence_number(sequence);
        c.keep_alive(&f.asset);
        f.e.as_contract(&f.id, || {
            let storage = f.e.storage().persistent();
            assert!(storage.get_ttl(&Key::Lending(f.asset.clone())) >= TTL_EXTEND);
            assert!(storage.get_ttl(&Key::Collateral(f.asset.clone())) >= TTL_EXTEND);
            for depth in 1..=3 {
                assert!(storage.get_ttl(&Key::Ltv(f.asset.clone(), depth)) >= TTL_EXTEND);
            }
        });
        assert_eq!(c.policy(), policy);
        assert_eq!(c.lending_policy(&f.asset), Some(f.lending()));
        assert_eq!(c.collateral_profile(&f.asset), Some(f.profile()));
        for depth in 1..=3 {
            assert_eq!(c.borrow_ltv(&f.asset, &depth), Some(9500 - depth * 500));
        }
    }
}

// [유형: 삭제 정책] 유지보수는 없는 정책을 생성하거나 관리자가 삭제한 정책을 부활시키지 않는다.
#[test]
fn maintenance_rejects_unknown_or_delisted_asset_without_recreating_policy() {
    let f = F::new();
    let c = f.client();
    assert_eq!(c.try_keep_alive(&f.asset), Err(Ok(Error::NotListed.into())));
    c.set_collateral(&f.asset, &f.profile());
    c.set_borrow_ltv(&f.asset, &1, &9000);
    c.remove_collateral(&f.asset);
    assert_eq!(c.try_keep_alive(&f.asset), Err(Ok(Error::NotListed.into())));
    assert_eq!(c.collateral_profile(&f.asset), None);
    assert_eq!(c.borrow_ltv(&f.asset, &1), None);
}

// 최대 만기는 양수이며 관리자만 변경한다. 미설정 기본값은 0이다.
#[test]
fn max_term_requires_admin_and_positive_seconds() {
    let f = F::new();
    let c = f.client();
    assert_eq!(c.policy().max_term, 0);
    assert!(c.try_set_max_term(&0).is_err());
    f.e.mock_auths(&[]);
    assert!(c.try_set_max_term(&86400).is_err());
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &f.id,
            fn_name: "set_max_term",
            args: (86400u64,).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    c.set_max_term(&86400);
    assert_eq!(c.policy().max_term, 86400);
    assert_eq!(c.policy().revision, 1);
}

// 금리 상한은 양수이며 관리자만 변경한다. 미설정 시 신규 시장 생성은 차단된다.
#[test]
fn max_apr_requires_admin_and_positive_bps() {
    let f = F::new();
    let c = f.client();
    assert_eq!(c.policy().max_apr, 0);
    assert!(c.try_set_max_apr(&0).is_err());
    f.e.mock_auths(&[]);
    assert!(c.try_set_max_apr(&1200).is_err());
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &f.id,
            fn_name: "set_max_apr",
            args: (1200u32,).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    c.set_max_apr(&1200);
    assert_eq!(c.policy().max_apr, 1200);
    assert_eq!(c.policy().revision, 1);
}

#[contract]
struct NavMock;
#[contractimpl]
impl NavMock {
    pub fn __constructor(e: Env, asset: Address) {
        e.storage().instance().set(&0u32, &asset);
    }
    pub fn collateral(e: Env) -> Address {
        e.storage().instance().get(&0u32).unwrap()
    }
}
// NAV 정책은 등록 담보·동일 자산 어댑터·양수 floor·관리자 권한을 요구하며 삭제 시 제거한다.
#[test]
fn nav_policy_authority_asset_binding_and_removal() {
    let f = F::new();
    let c = f.client();
    let adapter = f.e.register(NavMock, (f.asset.clone(),));
    let policy = radius_repo_types::NavPolicy {
        adapter: adapter.clone(),
        floor: 9_500_000,
    };
    assert!(c.try_set_nav_policy(&f.asset, &policy).is_err());
    c.set_collateral(&f.asset, &f.profile());
    let mut bad = policy.clone();
    bad.floor = 0;
    assert!(c.try_set_nav_policy(&f.asset, &bad).is_err());
    bad = policy.clone();
    bad.adapter = f.e.register(NavMock, (Address::generate(&f.e),));
    assert!(c.try_set_nav_policy(&f.asset, &bad).is_err());
    f.e.mock_auths(&[]);
    assert!(c.try_set_nav_policy(&f.asset, &policy).is_err());
    f.e.mock_all_auths();
    c.set_nav_policy(&f.asset, &policy);
    assert_eq!(c.nav_policy(&f.asset), Some(policy));
    c.keep_alive(&f.asset);
    c.remove_collateral(&f.asset);
    assert_eq!(c.nav_policy(&f.asset), None);
}
