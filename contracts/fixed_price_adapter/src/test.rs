//! [유형: 고정 가격 어댑터 단위] 지정 SAC와 직하위 지분 환산을 Mock 출처로 검증한다.
//! 실행: cargo test --manifest-path fixed_price_adapter/Cargo.toml --locked --offline
use super::*;
use radius_repo_types::AssetConfig;
use soroban_sdk::{contract, contractimpl, testutils::Address as _};

#[contract]
// Factory 출처와 직하위 지분 환산을 제어하는 대역이다. 지분 2를 현금 3으로 평가한다.
struct Dependencies;
#[contractimpl]
impl Dependencies {
    pub fn set(e: Env, asset: Address, kind: AssetKind, base: Address) {
        e.storage().instance().set(
            &asset,
            &AssetConfig {
                kind,
                base_asset: base,
                depth: 1,
            },
        );
    }
    pub fn asset_config(e: Env, asset: Address) -> Option<AssetConfig> {
        e.storage().instance().get(&asset)
    }
    pub fn underlying(e: Env, cash: Address) {
        e.storage().instance().set(&"cash", &cash);
    }
    pub fn query_asset(e: Env) -> Address {
        e.storage().instance().get(&"cash").unwrap()
    }
    pub fn convert_to_assets(_e: Env, shares: i128) -> i128 {
        shares * 3 / 2
    }
    pub fn convert_to_shares(_e: Env, assets: i128) -> i128 {
        assets * 2 / 3
    }
}
// 실제 고정 어댑터와 담보·현금 SAC를 준비한다. 평가 정책은 외부 가격 피드를 사용하지 않는다.
struct F {
    e: Env,
    factory: Address,
    collateral: Address,
    cash: Address,
    adapter: Address,
}
impl F {
    fn new() -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        let factory = e.register(Dependencies, ());
        let collateral = e
            .register_stellar_asset_contract_v2(Address::generate(&e))
            .address();
        let cash = e
            .register_stellar_asset_contract_v2(Address::generate(&e))
            .address();
        DependenciesClient::new(&e, &factory).set(&collateral, &AssetKind::BaseSac, &collateral);
        let adapter = e.register(
            FixedPriceAdapter,
            (FixedAdapterConfig {
                factory: factory.clone(),
                assets: soroban_sdk::vec![&e, collateral.clone(), cash.clone()],
            },),
        );
        Self {
            e,
            factory,
            collateral,
            cash,
            adapter,
        }
    }
    fn client(&self) -> FixedPriceAdapterClient<'_> {
        FixedPriceAdapterClient::new(&self.e, &self.adapter)
    }
}

// [유형: 1:1 평가·수치 경계]
// 검증 대상: 같은 소수점의 SAC 수량은 0·1·최대값에서도 그대로 대응한다.
// 사전 조건: 동일 소수점의 담보·현금 SAC를 1:1 정책으로 지정한다.
// 실행: 0·1·일반 수량·i128 최대값을 양방향 환산하고 설정을 읽는다.
// 기대 결과: 최소 단위 수량은 그대로 대응하고 Factory 주소도 배포 설정과 일치한다.
#[test]
fn fixed_sac_quote_preserves_base_units_and_config() {
    let f = F::new();
    assert_eq!(f.client().config().factory, f.factory);
    for amount in [0, 1, 12345, i128::MAX] {
        assert_eq!(f.client().quote(&f.collateral, &f.cash, &amount), amount);
        assert_eq!(
            f.client().amount_for_value(&f.collateral, &f.cash, &amount),
            amount
        );
    }
}

// [유형: 출처·입력 거부]
// 검증 대상: 미등록 담보·미지정 현금·음수 수량은 1달러 자산으로 간주하지 않는다.
// 사전 조건: 등록 담보·현금과 목록에 없는 SAC를 준비한다.
// 실행: 미등록 담보·미지정 현금·음수 평가와 역환산을 시도한다.
// 기대 결과: 임의 토큰을 1달러 자산으로 간주하지 않고 잘못된 입력은 실패한다.
#[test]
fn unknown_assets_and_negative_amounts_fail_closed() {
    let f = F::new();
    let unknown =
        f.e.register_stellar_asset_contract_v2(Address::generate(&f.e))
            .address();
    for (asset, cash) in [(&unknown, &f.cash), (&f.collateral, &unknown)] {
        assert_eq!(
            f.client().try_quote(asset, cash, &1),
            Err(Ok(Error::UnsupportedAsset.into()))
        );
        assert_eq!(
            f.client().try_amount_for_value(asset, cash, &1),
            Err(Ok(Error::UnsupportedAsset.into()))
        );
    }
    assert_eq!(
        f.client().try_quote(&f.collateral, &f.cash, &-1),
        Err(Ok(Error::InvalidAmount.into()))
    );
    assert_eq!(
        f.client().try_amount_for_value(&f.collateral, &f.cash, &-1),
        Err(Ok(Error::InvalidAmount.into()))
    );
}

// Factory 등록만으로 고정가를 허용하지 않는다. 목록 밖 담보는 0 수량도 양방향 거부한다.
#[test]
fn registered_base_sac_outside_fixed_policy_is_rejected() {
    let f = F::new();
    let unlisted =
        f.e.register_stellar_asset_contract_v2(Address::generate(&f.e))
            .address();
    DependenciesClient::new(&f.e, &f.factory).set(&unlisted, &AssetKind::BaseSac, &unlisted);
    for amount in [0, 1] {
        assert_eq!(
            f.client().try_quote(&unlisted, &f.cash, &amount),
            Err(Ok(Error::UnsupportedAsset.into()))
        );
        assert_eq!(
            f.client().try_amount_for_value(&unlisted, &f.cash, &amount),
            Err(Ok(Error::UnsupportedAsset.into()))
        );
    }
}

// 정식 지분이어도 기초 현금이 고정가 목록에 없으면 평가·역환산을 모두 거부한다.
#[test]
fn registered_share_with_unlisted_underlying_is_rejected() {
    let f = F::new();
    let share = f.e.register(Dependencies, ());
    let unlisted =
        f.e.register_stellar_asset_contract_v2(Address::generate(&f.e))
            .address();
    DependenciesClient::new(&f.e, &share).underlying(&unlisted);
    DependenciesClient::new(&f.e, &f.factory).set(&share, &AssetKind::LendingShare, &f.collateral);
    for amount in [0, 1, 10] {
        assert_eq!(
            f.client().try_quote(&share, &f.cash, &amount),
            Err(Ok(Error::UnsupportedAsset.into()))
        );
        assert_eq!(
            f.client().try_amount_for_value(&share, &f.cash, &amount),
            Err(Ok(Error::UnsupportedAsset.into()))
        );
    }
}

// [유형: 지분 평가·반올림]
// 검증 대상: 등록된 지분만 직하위 현금으로 환산하고 지급 가치를 넘는 지분을 주지 않는다.
// 사전 조건: 지분 2가 현금 3에 대응하는 직하위 볼트 Mock과 출처 등록을 준비한다.
// 실행: 지분을 평가하고 현금 가치 0부터 99까지 압류 지분 수량을 역환산한다.
// 기대 결과: 직하위 볼트 비율을 사용하고 반환 지분의 평가 가치가 지급 현금 가치를 넘지 않는다.
#[test]
fn share_conversion_uses_immediate_vault_and_rounds_down() {
    let f = F::new();
    let share = f.e.register(Dependencies, ());
    DependenciesClient::new(&f.e, &share).underlying(&f.cash);
    DependenciesClient::new(&f.e, &f.factory).set(&share, &AssetKind::LendingShare, &f.collateral);
    assert_eq!(f.client().quote(&share, &f.cash, &10), 15);
    for value in 0..100 {
        let shares = f.client().amount_for_value(&share, &f.cash, &value);
        assert!(f.client().quote(&share, &f.cash, &shares) <= value);
    }
}

// [유형: 생성자 거부]
// 검증 대상: 빈 목록은 평가 정책이 없으므로 배포할 수 없다.
// 사전 조건: 평가할 SAC 목록이 빈 설정을 준비한다.
// 실행: FixedPriceAdapter를 배포한다.
// 기대 결과: 생성자에서 정책을 거부한다. should_panic은 이 거부가 있어야 테스트가 성공한다는 뜻이다.
#[test]
#[should_panic(expected = "Error(Contract, #101)")]
fn empty_policy_is_rejected() {
    let e = Env::default();
    e.register(
        FixedPriceAdapter,
        (FixedAdapterConfig {
            factory: Address::generate(&e),
            assets: Vec::new(&e),
        },),
    );
}

// [유형: 생성자 거부]
// 검증 대상: 같은 SAC를 중복 등록하면 배포를 거부한다.
// 사전 조건: 같은 SAC가 두 번 들어간 평가 목록을 준비한다.
// 실행: FixedPriceAdapter를 배포한다.
// 기대 결과: 중복 정책을 생성자에서 거부한다.
#[test]
#[should_panic(expected = "Error(Contract, #101)")]
fn duplicate_sac_policy_is_rejected() {
    let f = F::new();
    f.e.register(
        FixedPriceAdapter,
        (FixedAdapterConfig {
            factory: f.factory.clone(),
            assets: soroban_sdk::vec![&f.e, f.cash.clone(), f.cash],
        },),
    );
}

// G 계정 주소는 자산 계약이 아니므로 생성자가 UnsupportedAsset으로 거부한다.
#[test]
#[should_panic(expected = "Error(Contract, #115)")]
fn account_address_policy_is_rejected() {
    let f = F::new();
    let account = Address::from_str(
        &f.e,
        "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF",
    );
    f.e.register(
        FixedPriceAdapter,
        (FixedAdapterConfig {
            factory: f.factory,
            assets: soroban_sdk::vec![&f.e, account],
        },),
    );
}

// 일반 컨트랙트가 자산 인터페이스를 흉내 내도 SAC 목록에는 등록할 수 없다.
#[test]
#[should_panic(expected = "Error(Contract, #115)")]
fn non_sac_contract_policy_is_rejected() {
    let f = F::new();
    let non_sac = f.e.register(Dependencies, ());
    f.e.register(
        FixedPriceAdapter,
        (FixedAdapterConfig {
            factory: f.factory,
            assets: soroban_sdk::vec![&f.e, non_sac],
        },),
    );
}

// 서로 다른 SAC 16개는 허용하고, 경계의 마지막 자산도 평가할 수 있다.
#[test]
fn sixteen_sac_assets_are_supported() {
    let f = F::new();
    let mut assets = soroban_sdk::vec![&f.e, f.collateral.clone(), f.cash.clone()];
    for _ in 2..16 {
        assets.push_back(
            f.e.register_stellar_asset_contract_v2(Address::generate(&f.e))
                .address(),
        );
    }
    let last = assets.last().unwrap();
    DependenciesClient::new(&f.e, &f.factory).set(&last, &AssetKind::BaseSac, &last);
    let adapter = f.e.register(
        FixedPriceAdapter,
        (FixedAdapterConfig {
            factory: f.factory,
            assets: assets.clone(),
        },),
    );
    let client = FixedPriceAdapterClient::new(&f.e, &adapter);
    assert_eq!(client.config().assets, assets);
    assert_eq!(client.quote(&last, &f.cash, &123), 123);
    assert_eq!(client.amount_for_value(&last, &f.cash, &123), 123);
}

// 중복 없는 유효 SAC라도 17개면 목록 상한 오류로 배포를 거부한다.
#[test]
#[should_panic(expected = "Error(Contract, #101)")]
fn seventeen_sac_assets_are_rejected() {
    let f = F::new();
    let mut assets = soroban_sdk::vec![&f.e, f.collateral.clone(), f.cash.clone()];
    for _ in 2..17 {
        assets.push_back(
            f.e.register_stellar_asset_contract_v2(Address::generate(&f.e))
                .address(),
        );
    }
    f.e.register(
        FixedPriceAdapter,
        (FixedAdapterConfig {
            factory: f.factory,
            assets,
        },),
    );
}
