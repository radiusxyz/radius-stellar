//! #75 | 같은 원장에 두 배포 구성을 두고 실제 WASM 호출의 연결과 원자성을 확인함
use super::*;
use radius_collateral_vault_factory::Error as VaultError;
use radius_market_registry::MarketRegistryClient;
use radius_permission_adapter::PermissionAdapterClient;
use radius_repo_types::Error;

// 원래 배포 A와 동일 자산을 쓰는 B의 고정 주소를 미리 배정함
struct Deployment {
    factory: Address,
    vaults: Address,
    router: Address,
    participants: Address,
    markets: Address,
}

impl Deployment {
    fn second(f: &F) -> Self {
        let e = &f.e;
        e.mock_all_auths_allowing_non_root_auth();
        let factory = Address::generate(e);
        let vaults = Address::generate(e);
        let adapter = ParticipantRegistryClient::new(e, &f.registry).permission_adapter();
        let participants = e.register(REGISTRY, (f.admin.clone(), factory.clone(), adapter));
        let router = e.register(
            ROUTER,
            (factory.clone(), participants.clone(), vaults.clone()),
        );
        let markets = e.register(MR, (f.admin.clone(), 60u64));
        e.register_at(
            &vaults,
            VF,
            (
                e.deployer().upload_contract_wasm(CV),
                router.clone(),
                factory.clone(),
            ),
        );
        let config = e.register(PC, (f.admin.clone(), 3u32));
        radius_protocol_config::ProtocolConfigClient::new(e, &config).set_collateral(
            &f.coll,
            &radius_repo_types::CollateralProfile {
                collateral_vault_factory: vaults.clone(),
                participants: participants.clone(),
                price_adapter: f.adapter.clone(),
                liquidation_discount_bps: 200,
            },
        );
        e.register_at(
            &factory,
            MF,
            (
                router.clone(),
                participants.clone(),
                vaults.clone(),
                config,
                markets.clone(),
                e.deployer().upload_contract_wasm(MARKET),
                e.deployer().upload_contract_wasm(LV),
                soroban_sdk::vec![e, f.coll.clone(), f.cash.clone()],
                f.admin.clone(),
            ),
        );
        MarketRegistryClient::new(e, &markets).bootstrap_factory(&factory);
        e.mock_all_auths();
        Self {
            factory,
            vaults,
            router,
            participants,
            markets,
        }
    }
}

fn assert_absent(f: &F, factory: &Address, asset: &Address) {
    let vf = CollateralVaultFactoryClient::new(&f.e, factory);
    let predicted = vf.vault_address(&f.third, asset);
    assert!(!predicted.exists());
    assert_eq!(vf.vault_of(&f.third, asset), None);
    assert_eq!(vf.vault_identity(&predicted), None);
}

fn assert_rejected(f: &F, factory: &Address) {
    let vf = CollateralVaultFactoryClient::new(&f.e, factory);
    assert_absent(f, factory, &f.coll);
    assert_eq!(
        vf.try_deploy(&f.third, &f.coll),
        Err(Ok(VaultError::InvalidConfig))
    );
    assert_absent(f, factory, &f.coll);
}

#[test]
fn sequential_wasm_queries_preserve_prediction_and_both_mappings() {
    let f = F::wasm();
    let b = Deployment::second(&f);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let a = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let other = CollateralVaultFactoryClient::new(&f.e, &b.vaults);
    assert_ne!(
        a.compute_address(&f.third, &f.coll),
        other.compute_address(&f.third, &f.coll)
    );
    for id in [&f.vf, &b.vaults] {
        let vf = CollateralVaultFactoryClient::new(&f.e, id);
        let expected = vf.compute_address(&f.third, &f.coll);
        issuer.set_authorized(&expected, &true);
        // 제한된 기본 예산에서 조회가 순차 종료되어야 생성자의 asset_config 재조회도 성공함
        f.e.cost_estimate().budget().reset_default();
        let vault = vf.deploy(&f.third, &f.coll);
        assert_eq!(vault, expected);
        assert!(issuer.authorized(&vault));
        assert_eq!(vf.vault_of(&f.third, &f.coll), Some(vault.clone()));
        assert_eq!(
            vf.vault_identity(&vault),
            Some((f.third.clone(), f.coll.clone()))
        );
        assert_eq!(
            vf.try_deploy(&f.third, &f.coll),
            Err(Ok(VaultError::AlreadyDeployed))
        );
    }
}

#[test]
fn mixed_links_leave_no_vault_or_forward_or_reverse_registration() {
    let f = F::wasm();
    let b = Deployment::second(&f);
    let e = &f.e;
    // register_at은 테스트 원장에서만 고정 설정 하나를 교체하는 수단임
    let configure_vaults = |router: &Address, factory: &Address| {
        e.register_at(
            &b.vaults,
            VF,
            (
                e.deployer().upload_contract_wasm(CV),
                router.clone(),
                factory.clone(),
            ),
        );
    };
    configure_vaults(&f.router, &b.factory);
    assert_rejected(&f, &b.vaults);
    configure_vaults(&b.router, &f.factory);
    assert_rejected(&f, &b.vaults);
    configure_vaults(&b.router, &b.factory);
    for links in [
        (f.factory.clone(), b.participants.clone(), b.vaults.clone()),
        (b.factory.clone(), f.registry.clone(), b.vaults.clone()),
        (b.factory.clone(), b.participants.clone(), f.vf.clone()),
    ] {
        e.register_at(&b.router, ROUTER, links);
        assert_rejected(&f, &b.vaults);
    }
    e.register_at(
        &b.router,
        ROUTER,
        (b.factory.clone(), b.participants.clone(), b.vaults.clone()),
    );
    let adapter = ParticipantRegistryClient::new(e, &f.registry).permission_adapter();
    e.mock_all_auths_allowing_non_root_auth();
    e.register_at(
        &b.participants,
        REGISTRY,
        (f.admin.clone(), f.factory.clone(), adapter.clone()),
    );
    e.mock_all_auths();
    assert_rejected(&f, &b.vaults);
    e.mock_all_auths_allowing_non_root_auth();
    e.register_at(
        &b.participants,
        REGISTRY,
        (f.admin.clone(), b.factory.clone(), adapter),
    );
    e.mock_all_auths();
    MarketRegistryClient::new(e, &b.markets).revoke_factory(&b.factory);
    assert_rejected(&f, &b.vaults);
    // 잘못된 B의 배포 시도는 A의 기존 등록과 무관함
    let original = CollateralVaultFactoryClient::new(e, &f.vf);
    assert_eq!(original.vault_of(&f.a, &f.coll), Some(f.cv.clone()));
    assert_eq!(
        original.vault_identity(&f.cv),
        Some((f.a.clone(), f.coll.clone()))
    );
}

#[test]
fn unsupported_asset_constructor_failure_leaves_both_mappings_empty() {
    let f = F::wasm();
    let asset =
        f.e.register_stellar_asset_contract_v2(f.admin.clone())
            .address();
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    assert_absent(&f, &f.vf, &asset);
    assert!(vf.try_deploy(&f.third, &asset).is_err());
    assert_absent(&f, &f.vf, &asset);
}

#[test]
fn empty_vault_creation_is_independent_of_borrower_eligibility() {
    let f = F::wasm();
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let kyc = PermissionAdapterClient::new(&f.e, &registry.permission_adapter());
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let router = RepoRouterClient::new(&f.e, &f.router);
    // 서로 다른 계정으로 KYC 철회, 소유자 SAC 철회, 개설 중지를 한 가지씩 적용함
    for (approved, authorized, paused) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let owner = Address::generate(&f.e);
        issuer.set_authorized(&owner, &true);
        issuer.mint(&owner, &10000);
        kyc.set_approval(&owner, &f.coll, &u64::MAX);
        if !approved {
            kyc.revoke(&owner, &f.coll);
        }
        if !authorized {
            issuer.set_authorized(&owner, &false);
        }
        registry.pause_openings(&paused);
        let expected = if paused {
            Error::Paused
        } else {
            Error::Ineligible
        };
        for asset in [&f.coll, &f.lv] {
            let predicted = vf.compute_address(&owner, asset);
            if asset == &f.coll {
                issuer.set_authorized(&predicted, &true);
            }
            assert_eq!(vf.deploy(&owner, asset), predicted);
            assert_eq!(registry.try_can_borrow(&owner, asset), Err(Ok(expected)));
        }
        assert_eq!(
            router.try_open(
                &owner,
                &f.m,
                &10000,
                &10000,
                &9000,
                &f.market().config().params.maturity
            ),
            Err(Ok(expected.into()))
        );
        assert_eq!(f.market().position(&owner), None);
        assert_eq!(token::Client::new(&f.e, &f.coll).balance(&owner), 10000);
    }
}

// 정상 배포와 양방향 등록까지 끝난 뒤 상위 호출이 실패하는 경우도 따로 검증함
#[soroban_sdk::contract]
struct RollbackProbe;

#[soroban_sdk::contractimpl]
impl RollbackProbe {
    pub fn deploy_then_abort(
        e: Env,
        vf: Address,
        owner: Address,
        asset: Address,
    ) -> Result<(), Error> {
        owner.require_auth();
        let client = CollateralVaultFactoryClient::new(&e, &vf);
        let v = client.deploy(&owner, &asset);
        assert_eq!(client.vault_of(&owner, &asset), Some(v.clone()));
        assert_eq!(client.vault_identity(&v), Some((owner, asset)));
        Err(Error::InvalidConfig)
    }
}

#[test]
fn outer_failure_reverts_vault_and_both_written_mappings() {
    let f = F::wasm();
    let probe = f.e.register(RollbackProbe, ());
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let predicted = vf.compute_address(&f.third, &f.coll);
    let sac = token::StellarAssetClient::new(&f.e, &f.coll);
    sac.set_authorized(&predicted, &true);
    assert_eq!(
        RollbackProbeClient::new(&f.e, &probe).try_deploy_then_abort(&f.vf, &f.third, &f.coll),
        Err(Ok(Error::InvalidConfig))
    );
    assert_absent(&f, &f.vf, &f.coll);
    // 별도 호출에서 부여한 사전 승인은 보존되고 같은 주소로 재시도할 수 있음
    assert!(sac.authorized(&predicted));
    assert_eq!(vf.deploy(&f.third, &f.coll), predicted);
}
