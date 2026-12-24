//! [유형: Registry 단위] 실제 SAC 승인과 참여자·관리자 권한을 검증한다.
//! 실행: cargo test --manifest-path participant_registry/Cargo.toml --locked --offline
use super::*;
use radius_repo_types::{AssetConfig, AssetKind};
use soroban_sdk::token;
use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, IssuerFlags, Ledger, MockAuth, MockAuthInvoke},
    IntoVal,
};

#[contract]
// 지분 주소가 어떤 기초 SAC를 참조하는지만 알려주는 대역이다. SAC 승인 자체는 실제 테스트 자산에서 읽는다.
struct FactoryMock;
#[contractimpl]
impl FactoryMock {
    pub fn register(e: Env, asset: Address, base: Address) {
        e.storage().instance().set(
            &asset,
            &AssetConfig {
                kind: AssetKind::LendingShare,
                base_asset: base,
                depth: 1,
            },
        );
    }
    pub fn asset_config(e: Env, asset: Address) -> Option<AssetConfig> {
        e.storage().instance().get(&asset)
    }
}
// 실제 Registry·SAC와 지분 출처 Mock을 준비한다. admin은 관리자, who는 승인받은 참여자다.
struct F {
    e: Env,
    admin: Address,
    who: Address,
    asset: Address,
    factory: Address,
    registry: Address,
}
impl F {
    fn new() -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        e.mock_all_auths();
        let admin = Address::generate(&e);
        let who = Address::generate(&e);
        let sac = e.register_stellar_asset_contract_v2(admin.clone());
        sac.issuer().set_flag(IssuerFlags::RequiredFlag);
        sac.issuer().set_flag(IssuerFlags::RevocableFlag);
        let asset = sac.address();
        token::StellarAssetClient::new(&e, &asset).set_authorized(&who, &true);
        let factory = e.register(FactoryMock, ());
        let adapter = e.register(
            radius_permission_adapter::PermissionAdapter,
            (admin.clone(), Address::generate(&e)),
        );
        radius_permission_adapter::PermissionAdapterClient::new(&e, &adapter).set_approval(
            &who,
            &asset,
            &u64::MAX,
        );
        let registry = e.register(
            ParticipantRegistry,
            (admin.clone(), factory.clone(), adapter),
        );
        Self {
            e,
            admin,
            who,
            asset,
            factory,
            registry,
        }
    }
    fn client(&self) -> ParticipantRegistryClient<'_> {
        ParticipantRegistryClient::new(&self.e, &self.registry)
    }
}

// [유형: SAC 자격]
// 검증 대상: 별도 명단 대신 현재 발행자 승인과 철회를 그대로 반영한다.
// 사전 조건: 승인이 필요한 실제 테스트 SAC에서 참여자 보유 승인을 설정한다.
// 실행: 승인을 조회하고 발행자가 철회한 뒤 다시 조회한다.
// 기대 결과: Registry가 자체 명단 대신 현재 SAC 승인 상태를 반영한다.
#[test]
fn eligibility_tracks_actual_sac_authorization_and_revocation() {
    let f = F::new();
    assert!(f.client().is_eligible(&f.who, &f.asset));
    token::StellarAssetClient::new(&f.e, &f.asset).set_authorized(&f.who, &false);
    assert!(!f.client().is_eligible(&f.who, &f.asset));
}

// [유형: 지분 출처]
// 검증 대상: 등록 지분은 기초 SAC 자격으로 판정하고 미등록 WASM 자산은 거부한다.
// 사전 조건: 미등록 WASM 토큰과 기초 SAC가 있는 Factory Mock을 준비한다.
// 실행: 미등록 조회, 지분 등록 후 조회, 기초 승인 철회 후 조회를 수행한다.
// 기대 결과: 미등록 토큰은 거부되고 등록 지분의 자격은 기초 SAC 자격을 따른다.
#[test]
fn registered_share_resolves_base_asset_and_unknown_share_is_denied() {
    let f = F::new();
    let share = f.e.register(FactoryMock, ());
    assert!(!f.client().is_eligible(&f.who, &share));
    FactoryMockClient::new(&f.e, &f.factory).register(&share, &f.asset);
    assert!(f.client().is_eligible(&f.who, &share));
    token::StellarAssetClient::new(&f.e, &f.asset).set_authorized(&f.who, &false);
    assert!(!f.client().is_eligible(&f.who, &share));
}

// [유형: 관리자 권한]
// 검증 대상: pause는 관리자만 바꾸며 자산 승인과 잔고는 별개다.
// 사전 조건: pause가 꺼진 Registry에 관리자와 참여자를 준비한다.
// 실행: 무승인 pause를 거부한 뒤 관리자의 정확한 승인 트리로 중지한다.
// 기대 결과: 관리자만 pause를 바꾸며 pause가 SAC 보유 승인까지 바꾸지는 않는다.
#[test]
fn only_admin_can_pause_with_exact_authorization() {
    let f = F::new();
    f.e.mock_auths(&[]);
    assert!(f.client().try_pause_openings(&true).is_err());
    assert!(!f.client().openings_paused());
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &f.registry,
            fn_name: "pause_openings",
            args: (true,).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    f.client().pause_openings(&true);
    assert!(f.client().openings_paused());
    assert!(f.client().is_eligible(&f.who, &f.asset));
}

// [유형: 참여자 권한]
// 검증 대상: 대리인 등록은 참여자 자신이 승인해야 하며 부여·철회가 분리된다.
// 사전 조건: 참여자와 대리인 주소를 준비한다.
// 실행: 무승인 등록, 승인된 등록, 반대 방향 조회, 위임 철회를 실행한다.
// 기대 결과: 등록·철회는 참여자의 승인이 필요하고 위임 방향이 뒤집히지 않는다.
#[test]
fn delegate_grant_and_revoke_require_participant_consent() {
    let f = F::new();
    let agent = Address::generate(&f.e);
    f.e.mock_auths(&[]);
    assert!(f.client().try_set_delegate(&f.who, &agent, &true).is_err());
    assert!(!f.client().is_delegate(&f.who, &agent));
    f.e.mock_all_auths();
    f.client().set_delegate(&f.who, &agent, &true);
    assert!(f.client().is_delegate(&f.who, &agent));
    assert!(!f.client().is_delegate(&agent, &f.who));
    f.client().set_delegate(&f.who, &agent, &false);
    assert!(!f.client().is_delegate(&f.who, &agent));
}

// [유형: TTL]
// 검증 대상: 대리인 조회는 관리자 승인 없이 해당 키와 인스턴스 TTL을 연장한다.
// 사전 조건: 위임을 등록하고 원장을 420,000개 진행한다.
// 실행: 승인 대역을 제거한 뒤 is_delegate를 조회한다.
// 기대 결과: 기존 위임은 유지되고 해당 키와 인스턴스 TTL이 각각 500,000원장으로 연장된다.
#[test]
fn delegate_lookup_extends_entry_and_instance_ttl_without_auth() {
    use soroban_sdk::testutils::storage::{Instance, Persistent};
    let f = F::new();
    let agent = Address::generate(&f.e);
    f.client().set_delegate(&f.who, &agent, &true);
    f.e.ledger()
        .set_sequence_number(f.e.ledger().sequence() + 420000);
    f.e.mock_auths(&[]);
    assert!(f.client().is_delegate(&f.who, &agent));
    f.e.as_contract(&f.registry, || {
        assert_eq!(
            f.e.storage()
                .persistent()
                .get_ttl(&Key::Delegate(f.who.clone(), agent)),
            500000
        );
        assert_eq!(f.e.storage().instance().get_ttl(), 500000);
    });
}

// 공급자 연결은 배포 시 고정되며 잘못된 주소를 거부한다.
#[test]
fn adapter_connection_is_fixed_and_requires_wasm() {
    let f = F::new();
    assert!(matches!(
        f.client().permission_adapter().executable(),
        Some(Executable::Wasm(_))
    ));
}

#[contract]
struct LegacyAdapter;
#[contractimpl]
impl LegacyAdapter {
    pub fn is_approved(_participant: Address, _asset: Address) -> bool {
        true
    }
}

// 새 조회 함수가 없는 구형 공급자의 승인으로 신규 진입을 허용하지 않음
#[test]
fn missing_provider_method_fails_closed() {
    let f = F::new();
    let legacy = f.e.register(LegacyAdapter, ());
    let id = f.e.register(
        ParticipantRegistry,
        (f.admin.clone(), f.factory.clone(), legacy),
    );
    assert!(!ParticipantRegistryClient::new(&f.e, &id).is_eligible(&f.who, &f.asset));
}

// SAC 주소를 자격 공급자 계약으로 잘못 연결하면 배포를 거절한다.
#[test]
#[should_panic]
fn sac_cannot_be_configured_as_permission_adapter() {
    let f = F::new();
    f.e.register(ParticipantRegistry, (f.admin, f.factory, f.asset));
}

// 중지와 미승인 오류를 구분하며 자격 조회 자체는 pause와 독립적으로 유지한다.
#[test]
fn can_enter_distinguishes_pause_and_ineligible_and_rechecks_approval() {
    let f = F::new();
    assert_eq!(f.client().try_can_enter(&f.who, &f.asset), Ok(Ok(())));
    f.client().pause_openings(&true);
    assert_eq!(
        f.client().try_can_enter(&f.who, &f.asset),
        Err(Ok(Error::Paused))
    );
    assert!(f.client().is_eligible(&f.who, &f.asset));
    token::StellarAssetClient::new(&f.e, &f.asset).set_authorized(&f.who, &false);
    // 두 조건 모두 실패하면 중지 오류를 우선 반환한다.
    assert_eq!(
        f.client().try_can_enter(&f.who, &f.asset),
        Err(Ok(Error::Paused))
    );
    f.client().pause_openings(&false);
    assert_eq!(
        f.client().try_can_enter(&f.who, &f.asset),
        Err(Ok(Error::Ineligible))
    );
    token::StellarAssetClient::new(&f.e, &f.asset).set_authorized(&f.who, &true);
    assert_eq!(f.client().try_can_enter(&f.who, &f.asset), Ok(Ok(())));
}

// 등록 지분도 기초 SAC로 검사하며 공급자 인터페이스 오류는 Ineligible로 반환한다.
#[test]
fn can_enter_resolves_shares_and_denies_broken_provider() {
    let f = F::new();
    let share = f.e.register(FactoryMock, ());
    assert_eq!(
        f.client().try_can_enter(&f.who, &share),
        Err(Ok(Error::Ineligible))
    );
    FactoryMockClient::new(&f.e, &f.factory).register(&share, &f.asset);
    assert_eq!(f.client().try_can_enter(&f.who, &share), Ok(Ok(())));
    let id =
        f.e.register(ParticipantRegistry, (f.admin, f.factory.clone(), f.factory));
    assert_eq!(
        ParticipantRegistryClient::new(&f.e, &id).try_can_enter(&f.who, &f.asset),
        Err(Ok(Error::Ineligible))
    );
}

// SAC 승인과 KYC 승인은 독립적이다. 어느 한쪽만 승인되어도 신규 진입을 거절한다.
#[test]
fn sac_and_kyc_are_both_required() {
    let f = F::new();
    let id = f.client().permission_adapter();
    let kyc = radius_permission_adapter::PermissionAdapterClient::new(&f.e, &id);
    kyc.revoke(&f.who, &f.asset);
    assert!(!f.client().is_eligible(&f.who, &f.asset));
    kyc.set_approval(&f.who, &f.asset, &(f.e.ledger().timestamp() + 10));
    assert!(f.client().is_eligible(&f.who, &f.asset));
    token::StellarAssetClient::new(&f.e, &f.asset).set_authorized(&f.who, &false);
    assert!(kyc.is_address_whitelisted(&f.who, &f.asset));
    assert!(!f.client().is_eligible(&f.who, &f.asset));
    token::StellarAssetClient::new(&f.e, &f.asset).set_authorized(&f.who, &true);
    f.e.ledger().set_timestamp(f.e.ledger().timestamp() + 10);
    assert_eq!(
        f.client().try_can_enter(&f.who, &f.asset),
        Err(Ok(Error::Ineligible))
    );
}

// 동일 주소와 동일 SAC로 역할만 바꿔 네 조합을 검사함. 대여는 어댑터 만료와 무관함
#[test]
fn role_checks_keep_cash_authorization_independent_of_kyc() {
    let f = F::new();
    let r = f.client();
    let id = r.permission_adapter();
    let kyc = radius_permission_adapter::PermissionAdapterClient::new(&f.e, &id);
    let sac = token::StellarAssetClient::new(&f.e, &f.asset);
    let expiry = f.e.ledger().timestamp() + 10;
    for authorized in [false, true] {
        sac.set_authorized(&f.who, &authorized);
        for approved in [false, true] {
            if approved {
                kyc.set_approval(&f.who, &f.asset, &expiry);
            } else {
                kyc.revoke(&f.who, &f.asset);
            }
            assert_eq!(r.is_lender_eligible(&f.who, &f.asset), authorized);
            assert_eq!(r.try_can_lend(&f.who, &f.asset).is_ok(), authorized);
            assert_eq!(
                r.try_can_borrow(&f.who, &f.asset).is_ok(),
                authorized && approved
            );
            assert_eq!(
                r.try_can_enter(&f.who, &f.asset),
                r.try_can_borrow(&f.who, &f.asset)
            );
        }
    }
    f.e.ledger().set_timestamp(expiry);
    assert_eq!(
        r.try_can_borrow(&f.who, &f.asset),
        Err(Ok(Error::Ineligible))
    );
    r.can_lend(&f.who, &f.asset);
    r.pause_openings(&true);
    assert!(r.is_lender_eligible(&f.who, &f.asset));
    assert_eq!(r.try_can_lend(&f.who, &f.asset), Err(Ok(Error::Paused)));
    assert_eq!(r.try_can_borrow(&f.who, &f.asset), Err(Ok(Error::Paused)));
}

// 공급자가 올바른 조회 함수를 제공하지 않아도 대여자는 현금 SAC 승인만 있으면 진입함
#[test]
fn lender_requires_a_real_sac_and_never_depends_on_the_kyc_provider() {
    let f = F::new();
    let legacy = f.e.register(LegacyAdapter, ());
    let id =
        f.e.register(ParticipantRegistry, (f.admin, f.factory.clone(), legacy));
    let r = ParticipantRegistryClient::new(&f.e, &id);
    r.can_lend(&f.who, &f.asset);
    assert_eq!(
        r.try_can_borrow(&f.who, &f.asset),
        Err(Ok(Error::Ineligible))
    );
    let share = f.e.register(FactoryMock, ());
    FactoryMockClient::new(&f.e, &f.factory).register(&share, &f.asset);
    assert_eq!(r.try_can_lend(&f.who, &share), Err(Ok(Error::Ineligible)));
}

// 기초 담보의 SAC만 조회함. 볼트에 KYC 기록이 없어도 되며 잘못된 자산은 거부함
#[test]
fn vault_authorization_uses_only_the_exact_sac() {
    let f = F::new();
    let vault = f.e.register(FactoryMock, ());
    let registry = f.client();
    let issuer = token::StellarAssetClient::new(&f.e, &f.asset);
    assert!(!registry.is_vault_authorized(&vault, &f.asset));
    issuer.set_authorized(&vault, &true);
    assert!(registry.is_vault_authorized(&vault, &f.asset));
    assert!(!registry.is_eligible(&vault, &f.asset));
    assert!(!registry.is_vault_authorized(&vault, &f.factory));
    assert!(!registry.is_vault_authorized(&vault, &Address::generate(&f.e)));
    issuer.set_authorized(&vault, &false);
    assert!(!registry.is_vault_authorized(&vault, &f.asset));
}
