use super::*;
use radius_lending_vault::LendingVaultClient;

// 테스트 전용 상위 호출: 등록 전 상태 변경도 Registry 오류와 함께 취소되는지 확인한다.
#[soroban_sdk::contract]
struct RegistrationAttempt;
#[soroban_sdk::contractimpl]
impl RegistrationAttempt {
    pub fn run(e: Env, registry: Address, factory: Address, market: Address) {
        e.storage().instance().set(&0u32, &true);
        radius_market_registry::MarketRegistryClient::new(&e, &registry)
            .register(&factory, &market);
    }
    pub fn attempted(e: Env) -> bool {
        e.storage().instance().get(&0u32).unwrap_or(false)
    }
}

// 하위 NAV와 adapter만 또는 floor만 다른 경우를 독립적으로 검사한다.
// 나머지 조건이 같은 정상 대조군은 등록되어, 다른 검사가 먼저 실패한 결과와 구분한다.
#[test]
fn wasm_registry_nav_mismatches_rollback_entire_registration_call() {
    for case in 0..3 {
        let f = F::wasm();
        let registry_address = MarketFactoryClient::new(&f.e, &f.factory).market_registry();
        let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
        let mut config = f.market().config();
        config.depth = 2;
        config.params.collateral = f.lv.clone();
        config.params.collateral_market = Some(f.m.clone());
        config.params.borrow_ltv = 9100;
        let market = Address::generate(&f.e);
        let vault = Address::generate(&f.e);
        config.lending_vault = vault.clone();
        let original = LendingVaultClient::new(&f.e, &f.lv).nav_policy();
        let mut policy = original.clone();
        if case == 0 {
            let cfg =
                radius_price_feed_adapter::PriceFeedAdapterClient::new(&f.e, &original.adapter)
                    .config();
            policy.adapter = f.e.register(NAV_ADAPTER, (cfg,));
        } else if case == 1 {
            policy.floor += 1;
        }
        f.e.register_at(&market, MARKET, (config.clone(),));
        f.e.register_at(
            &vault,
            LV,
            (
                config.params.lender.clone(),
                config.params.asset.clone(),
                market.clone(),
                f.factory.clone(),
                config.params.maturity,
                policy,
                radius_repo_types::LendingTerms {
                    apr: config.params.apr,
                    year_basis_days: config.params.year_basis_days,
                    fee_bps: config.protocol_policy.fee_bps,
                },
            ),
        );
        let driver = f.e.register(RegistrationAttempt, ());
        let attempt = RegistrationAttemptClient::new(&f.e, &driver);
        f.e.mock_all_auths_allowing_non_root_auth();
        let old_record = registry.record(&f.m);
        let count = registry.market_count();
        let list = registry.markets_slice(&0, &100);
        let result = attempt.try_run(&registry_address, &f.factory, &market);
        if case < 2 {
            assert_eq!(
                result,
                Err(Ok(radius_market_registry::Error::InvalidConfig.into()))
            );
            assert!(!attempt.attempted());
            assert_eq!(registry.market_count(), count);
            assert_eq!(registry.markets_slice(&0, &100), list);
            assert_eq!(registry.market_at(&count), None);
            assert_eq!(registry.record(&market), None);
            assert_eq!(registry.share_market(&vault), None);
        } else {
            assert!(result.is_ok());
            assert!(attempt.attempted());
            assert_eq!(registry.market_count(), count + 1);
            assert_eq!(registry.share_market(&vault), Some(market));
        }
        assert_eq!(registry.record(&f.m), old_record);
        assert_eq!(LendingVaultClient::new(&f.e, &f.lv).nav_policy(), original);
    }
}
