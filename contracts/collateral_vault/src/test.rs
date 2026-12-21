// 로컬 SDK 테스트: 각 사례는 별도 테스트 원장에서 조건을 구성하고 assert로 결과를 검사한다.
// MockAuth는 호출 권한을 모의하므로 실제 지갑 서명이나 공개 네트워크 검증을 대신하지 않는다.
extern crate std;
use super::*;
use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, IssuerFlags, Ledger, MockAuth, MockAuthInvoke},
    IntoVal,
};

#[contract]
// 자산 출처·마켓 등록·지분 수령 허용을 제어하는 Mock이다. 실제 MarketFactory 전체 구현은 아니다.
struct Registry;
#[contractimpl]
impl Registry {
    pub fn set_asset(env: Env, asset: Address, cfg: AssetConfig) {
        env.storage().instance().set(&asset, &cfg);
    }
    pub fn set_market(env: Env, market: Address, asset: Address) {
        env.storage().persistent().set(&market, &asset);
    }
    pub fn asset_config(env: Env, asset: Address) -> Option<AssetConfig> {
        env.storage().instance().get(&asset)
    }
    pub fn market_asset(env: Env, market: Address) -> Option<Address> {
        env.storage().persistent().get(&market)
    }
    pub fn allow_receive(env: Env, asset: Address, recipient: Address) {
        env.storage().instance().set(&(asset, recipient), &true);
    }
    pub fn can_receive(env: Env, asset: Address, recipient: Address) -> bool {
        env.storage()
            .instance()
            .get(&(asset, recipient))
            .unwrap_or(false)
    }
}
#[contract]
// 실제 Router가 아니라 예치·잠금·최종 실패를 조합해 원자성과 호출 권한을 시험하는 대역이다.
struct Router;
#[contractimpl]
impl Router {
    pub fn open(
        env: Env,
        vault: Address,
        market: Address,
        owner: Address,
        amount: i128,
        fail: bool,
    ) {
        owner.require_auth();
        let c = CollateralVaultClient::new(&env, &vault);
        c.deposit(&amount);
        c.lock(&market, &amount);
        env.storage().instance().set(&owner, &amount);
        assert!(!fail, "final position check failed");
    }
    pub fn lock(env: Env, vault: Address, market: Address, owner: Address, amount: i128) {
        owner.require_auth();
        CollateralVaultClient::new(&env, &vault).lock(&market, &amount);
    }
    pub fn position(env: Env, owner: Address) -> i128 {
        env.storage().instance().get(&owner).unwrap_or(0)
    }
}
#[contract]
// 볼트에 직접 unlock/seize를 요청하는 Mock 마켓이다. liquidate는 현금 전송 후 압류 실패를 재현한다.
struct Market;
#[contractimpl]
impl Market {
    pub fn unlock(env: Env, vault: Address, market: Address) {
        CollateralVaultClient::new(&env, &vault).unlock(&market);
    }
    pub fn seize(env: Env, vault: Address, market: Address, recipient: Address, amount: i128) {
        CollateralVaultClient::new(&env, &vault).seize(&market, &recipient, &amount);
    }
    pub fn liquidate(
        env: Env,
        vault: Address,
        recipient: Address,
        amount: i128,
        cash: Address,
        payer: Address,
        lender: Address,
    ) {
        payer.require_auth();
        token::Client::new(&env, &cash).transfer(&payer, &lender, &amount);
        CollateralVaultClient::new(&env, &vault).seize(
            &env.current_contract_address(),
            &recipient,
            &amount,
        );
    }
}

// 테스트 공통 환경. owner는 담보 소유자, m1/m5는 동일 볼트를 공유하는 서로 다른 마켓이다.
struct Fixture {
    env: Env,
    owner: Address,
    asset: Address,
    vault: Address,
    router: Address,
    registry: Address,
    m1: Address,
    m5: Address,
}
impl Fixture {
    // 실제 CollateralVault와 승인·동결·회수가 가능한 테스트 SAC를 등록하고 주변 계약은 Mock으로 연결한다.
    fn new() -> Self {
        let mut env = Env::default();
        env.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
            ..Default::default()
        });
        env.mock_all_auths();
        let owner = Address::generate(&env);
        let issuer = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(issuer);
        sac.issuer().set_flag(IssuerFlags::RequiredFlag);
        sac.issuer().set_flag(IssuerFlags::RevocableFlag);
        sac.issuer().set_flag(IssuerFlags::ClawbackEnabledFlag);
        let asset = sac.address();
        let admin = token::StellarAssetClient::new(&env, &asset);
        // 01 준비. 발행자가 보유자 주소를 승인한 뒤 테스트 담보를 발행함
        admin.set_authorized(&owner, &true);
        admin.mint(&owner, &1_000_000);
        let router = env.register(Router, ());
        let registry = env.register(Registry, ());
        let r = RegistryClient::new(&env, &registry);
        r.set_asset(
            &asset,
            &AssetConfig {
                kind: AssetKind::BaseSac,
                base_asset: asset.clone(),
                depth: 0,
            },
        );
        let m1 = env.register(Market, ());
        let m5 = env.register(Market, ());
        r.set_market(&m1, &asset);
        r.set_market(&m5, &asset);
        let vault = env.register(
            CollateralVault,
            (
                owner.clone(),
                asset.clone(),
                router.clone(),
                registry.clone(),
            ),
        );
        // 보유자와 볼트는 서로 다른 SAC 주소이므로 수신할 볼트도 따로 승인함
        admin.set_authorized(&vault, &true);
        Self {
            env,
            owner,
            asset,
            vault,
            router,
            registry,
            m1,
            m5,
        }
    }
    fn client(&self) -> CollateralVaultClient<'_> {
        CollateralVaultClient::new(&self.env, &self.vault)
    }
    fn lock(&self, market: &Address, amount: i128) {
        RouterClient::new(&self.env, &self.router).lock(&self.vault, market, &self.owner, &amount);
    }
    // 체크리스트의 A는 M1, B는 M5임. 300은 테스트 SAC의 최소 단위 기준임
    fn fund(&self) {
        self.client().deposit(&300);
        // 두 잠금은 담보를 외부로 보내지 않음. 자유 잔액만 300 → 200 → 50으로 감소함
        self.lock(&self.m1, 100);
        self.lock(&self.m5, 150);
    }
    // 자유·잠금 지분 합계=공급량, 환산 자산 합계≤실제 잔고, 배정 수≤10 검사
    fn assert_invariants(&self) {
        let c = self.client();
        let sum: i128 = c
            .allocations()
            .iter()
            .map(|a| {
                assert!(a.amount >= 0);
                a.amount
            })
            .sum();
        assert!(c.unencumbered() >= 0);
        // 내림·가상 지분의 몫 때문에 자산 환산 합계는 실제 자산 이하임
        assert!(c.unencumbered() + sum <= c.total_assets());
        let locked: i128 = c
            .allocations()
            .iter()
            .map(|a| c.allocated_shares(&a.market))
            .sum();
        assert_eq!(c.free_shares() + locked, c.total_supply());
        assert_eq!(c.balance(&self.owner), c.total_supply());
        assert_eq!(c.recorded_total(), c.total_assets());
        assert!(c.allocations().len() <= MAX_ALLOCATIONS);
    }
}

// [Vault Connector 01 · 계약 단위] 만기 상환까지 연결하는 경우는 approved_deposit.rs에서 검증함
// 검증 대상: 시장별 배정분이 분리되어 해제가 자기 시장에만 영향을 주는지 확인한다.
// 사전 조건: 담보 300 중 M1에 100, M5에 150을 잠가 자유 잔고 50을 만든다.
// 실행: M1이 자기 할당만 해제한다.
// 기대 결과: M1 할당은 0, 자유 잔고는 150이 되고 M5 할당 150은 그대로 남는다.
#[test]
fn allocations_are_isolated_and_unlock_only_affects_own_market() {
    let f = Fixture::new();
    f.fund();
    assert_eq!(f.client().unencumbered(), 50);
    f.env.mock_auths(&[]);
    MarketClient::new(&f.env, &f.m1).unlock(&f.vault, &f.m1);
    assert_eq!(f.client().unencumbered(), 150);
    assert_eq!(f.client().allocation(&f.m5), 150);
    assert_eq!(f.client().allocation(&f.m1), 0);
    f.assert_invariants();
}

// [Vault Connector 07 · 계약 단위] 마켓 대역으로 볼트의 seize 권한과 한도를 검증함
// 검증 대상: 시장 권한으로 다른 시장의 담보나 자기 배정 한도 초과 수량을 압류할 수 없는지 확인한다.
// 사전 조건: M1과 M5가 같은 볼트의 서로 다른 할당을 가진다.
// 실행: M1의 타 마켓 압류·해제, 한도 초과 압류, 외부 직접 호출을 시도한 뒤 자기 할당에서 91을 압류한다.
// 기대 결과: 잘못된 요청은 거부되고 M1 잔여 9와 M5 할당 150 및 전체 장부가 보존된다.
#[test]
fn controller_cannot_take_other_market_or_exceed_allocation() {
    let f = Fixture::new();
    f.fund();
    f.env.mock_auths(&[]);
    let m = MarketClient::new(&f.env, &f.m1);
    assert!(m.try_seize(&f.vault, &f.m5, &f.owner, &1).is_err());
    assert!(m.try_unlock(&f.vault, &f.m5).is_err());
    assert!(m.try_seize(&f.vault, &f.m1, &f.owner, &101).is_err());
    assert!(f.client().try_seize(&f.m1, &f.owner, &1).is_err());
    assert!(f.client().try_unlock(&f.m1).is_err());
    assert!(m.try_seize(&f.vault, &f.m1, &f.vault, &1).is_err());
    assert_eq!(f.client().allocation(&f.m5), 150);
    assert_eq!(f.client().allocation(&f.m1), 100);
    m.seize(&f.vault, &f.m1, &f.owner, &91);
    assert_eq!(f.client().allocation(&f.m1), 9);
    assert_eq!(f.client().allocation(&f.m5), 150);
    f.assert_invariants();
}

// 07 경계값. 새 원장에서 A가 정확히 자기 할당 100을 압류하면 수령자에게 100이 이체됨
// A의 할당만 삭제되고 같은 권한으로 1을 더 압류해도 B와 자유 담보는 줄어들지 않아야 함
#[test]
fn seize_exact_allocation_removes_only_its_market() {
    let f = Fixture::new();
    f.fund();
    let sac = token::Client::new(&f.env, &f.asset);
    let before = sac.balance(&f.owner);
    f.env.mock_auths(&[]);
    let a = MarketClient::new(&f.env, &f.m1);
    a.seize(&f.vault, &f.m1, &f.owner, &100);
    assert!(a.try_seize(&f.vault, &f.m1, &f.owner, &1).is_err());
    assert_eq!(sac.balance(&f.owner), before + 100);
    assert_eq!(sac.balance(&f.vault), 200);
    assert_eq!(f.client().allocations().len(), 1);
    assert_eq!(f.client().allocation(&f.m1), 0);
    assert_eq!(f.client().allocation(&f.m5), 150);
    assert_eq!(f.client().unencumbered(), 50);
    f.assert_invariants();
}

// 04·05. 각 사례는 자유 담보 50, A 100, B 150인 새 원장에서 시작함
// 자유 담보가 소진된 뒤에만 초과 손실을 A와 B의 잠금 비율 2 대 3으로 반영함
#[test]
fn clawback_consumes_free_first_then_reprices_allocations_pro_rata() {
    // 51 회수 시 1의 손실을 나누고 각 할당을 내림함. 나머지는 볼트에 남음
    for (loss, expected) in [
        (40, (10, 100, 150)),
        (50, (0, 100, 150)),
        (51, (0, 99, 149)),
        (80, (0, 88, 132)),
        (300, (0, 0, 0)),
    ] {
        let f = Fixture::new();
        f.fund();
        let cv = f.client();
        token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &loss);
        f.env.mock_auths(&[]);
        // 04. SAC 잔액은 즉시 감소함. 장부는 첫 동기화에서만 손실을 반영함
        assert_eq!(cv.total_assets(), 300 - loss);
        assert_eq!(cv.recorded_total(), 300);
        let check = || {
            let actual = (
                cv.unencumbered(),
                cv.allocation(&f.m1),
                cv.allocation(&f.m5),
            );
            assert_eq!(actual, expected, "회수량 {loss}");
            assert_eq!(cv.free_shares(), expected.0 * SHARE_OFFSET);
            assert_eq!(cv.total_supply(), (250 + expected.0) * SHARE_OFFSET);
            assert_eq!(cv.balance(&f.owner), cv.total_supply());
            assert_eq!(cv.allocated_shares(&f.m1), 100 * SHARE_OFFSET);
            assert_eq!(cv.allocated_shares(&f.m5), 150 * SHARE_OFFSET);
            assert_eq!(cv.allocations().len(), 2);
            for a in cv.allocations() {
                assert_eq!(a.amount, cv.allocation(&a.market));
            }
        };
        check();
        assert_eq!(cv.sync_balance(), (0, loss));
        assert_eq!(cv.recorded_total(), 300 - loss);
        assert_eq!(cv.sync_balance(), (0, 0));
        check();
        f.assert_invariants();
    }
}

// 기부는 기존 지분 가치를 높이며 전액 회수 후에도 잠금 지분과 검사 대상은 유지됨
#[test]
fn donations_and_full_clawback_preserve_exact_accounting() {
    let f = Fixture::new();
    f.fund();
    token::Client::new(&f.env, &f.asset).transfer(&f.owner, &f.vault, &7);
    assert_eq!(f.client().sync_balance(), (7, 0));
    assert_eq!(f.client().unencumbered(), 51);
    token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &307);
    f.client().sync_balance();
    assert_eq!(f.client().allocations().len(), 2);
    assert_eq!(f.client().allocation(&f.m1), 0);
    assert_eq!(f.client().free_shares(), 0);
    assert_eq!(f.client().total_supply(), 250_000_000);
    f.assert_invariants();
    f.env.mock_auths(&[]);
    MarketClient::new(&f.env, &f.m1).unlock(&f.vault, &f.m1);
}

// 최소 단위 미만의 환산액은 내림하며 잠금 지분 수량은 유실하지 않음
#[test]
fn share_conversion_rounds_down_without_destroying_shares() {
    let f = Fixture::new();
    f.client().deposit(&3);
    f.lock(&f.m5, 1);
    f.lock(&f.m1, 1);
    token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &2);
    f.client().sync_balance();
    assert_eq!(f.client().free_shares(), 0);
    for market in [&f.m1, &f.m5] {
        assert_eq!(f.client().allocation(market), 0);
        assert_eq!(f.client().allocated_shares(market), SHARE_OFFSET);
    }
    f.assert_invariants();
}

// [Vault Connector 06 · 계약 단위] 한 볼트의 활성 할당 수를 기준으로 검사함
// 검증 대상: 11번째 활성 배정을 거부하고 해제된 슬롯은 새 시장에 재사용할 수 있는지 검사한다.
// 사전 조건: 자유 담보와 등록 마켓 11개를 준비한다.
// 실행: 10개에 잠금을 설정한 뒤 11번째 잠금을 시도하고 기존 슬롯 하나를 해제해 재시도한다.
// 기대 결과: 11번째 활성 할당은 거부되지만 해제된 슬롯은 다시 사용할 수 있다.
#[test]
fn eleven_active_allocations_fail_and_released_slot_is_reusable() {
    let f = Fixture::new();
    f.client().deposit(&1000);
    let mut markets = std::vec::Vec::new();
    for _ in 0..11 {
        let m = f.env.register(Market, ());
        RegistryClient::new(&f.env, &f.registry).set_market(&m, &f.asset);
        markets.push(m);
    }
    for m in &markets[..10] {
        f.lock(m, 10);
    }
    assert_eq!(f.client().allocations().len(), 10);
    assert!(RouterClient::new(&f.env, &f.router)
        .try_lock(&f.vault, &markets[10], &f.owner, &10)
        .is_err());
    assert_eq!(f.client().allocation(&markets[10]), 0);
    assert_eq!(f.client().unencumbered(), 900);
    MarketClient::new(&f.env, &markets[0]).unlock(&f.vault, &markets[0]);
    f.lock(&markets[10], 10);
    assert_eq!(f.client().allocations().len(), 10);
    assert_eq!(f.client().allocation(&markets[0]), 0);
    assert_eq!(f.client().allocation(&markets[10]), 10);
    assert_eq!(f.client().total_assets(), 1000);
    f.assert_invariants();
}

// [유형: 계약 단위 · Mock 의존성]
// 검증 대상: 등록되지 않거나 지원하지 않는 시장·자산을 거부한다.
// 사전 조건: 등록된 담보와 정상 볼트를 준비한다.
// 실행: 미등록 마켓, 다른 자산을 받는 마켓, 계약이 아닌 주소에 잠금을 요청한다.
// 기대 결과: 모든 잘못된 연결이 거부되고 회계 불변식이 유지된다.
#[test]
fn unsupported_markets_and_assets_are_rejected() {
    let f = Fixture::new();
    f.client().deposit(&100);
    let unknown = f.env.register(Market, ());
    let r = RouterClient::new(&f.env, &f.router);
    assert!(r.try_lock(&f.vault, &unknown, &f.owner, &1).is_err());
    RegistryClient::new(&f.env, &f.registry).set_market(&unknown, &Address::generate(&f.env));
    assert!(r.try_lock(&f.vault, &unknown, &f.owner, &1).is_err());
    let not_contract = Address::generate(&f.env);
    RegistryClient::new(&f.env, &f.registry).set_market(&not_contract, &f.asset);
    assert!(r.try_lock(&f.vault, &not_contract, &f.owner, &1).is_err());
    f.assert_invariants();
}

// [유형: 계약 단위 · Mock 의존성 · 권한]
// 검증 대상: 예치와 Router 호출에 필요한 정확한 승인 트리가 요구되는지 검사한다.
// 사전 조건: 기본 승인 대역을 비워 정확한 호출 트리만 허용한다.
// 실행: 서명 없음·하위 전송 누락·Router 우회 잠금을 시도한 뒤 올바른 예치·잠금 트리를 제공한다.
// 기대 결과: 불완전한 승인은 거부되고 정확한 소유자 승인과 고정 Router 호출로만 성공한다.
#[test]
fn exact_deposit_auth_and_router_call_tree_are_required() {
    let f = Fixture::new();
    let c = f.client();
    f.env.mock_auths(&[]);
    assert!(c.try_deposit(&100).is_err());
    assert!(c
        .mock_auths(&[MockAuth {
            address: &f.owner,
            invoke: &MockAuthInvoke {
                contract: &f.vault,
                fn_name: "deposit",
                args: (100i128,).into_val(&f.env),
                sub_invokes: &[]
            }
        }])
        .try_deposit(&100)
        .is_err());
    c.mock_auths(&[MockAuth {
        address: &f.owner,
        invoke: &MockAuthInvoke {
            contract: &f.vault,
            fn_name: "deposit",
            args: (100i128,).into_val(&f.env),
            sub_invokes: &[MockAuthInvoke {
                contract: &f.asset,
                fn_name: "transfer",
                args: (&f.owner, &f.vault, 100i128).into_val(&f.env),
                sub_invokes: &[],
            }],
        },
    }])
    .deposit(&100);
    assert!(c
        .mock_auths(&[MockAuth {
            address: &f.owner,
            invoke: &MockAuthInvoke {
                contract: &f.vault,
                fn_name: "lock",
                args: (&f.m1, 10i128).into_val(&f.env),
                sub_invokes: &[]
            }
        }])
        .try_lock(&f.m1, &10)
        .is_err());
    RouterClient::new(&f.env, &f.router)
        .mock_auths(&[MockAuth {
            address: &f.owner,
            invoke: &MockAuthInvoke {
                contract: &f.router,
                fn_name: "lock",
                args: (&f.vault, &f.m1, &f.owner, 10i128).into_val(&f.env),
                sub_invokes: &[MockAuthInvoke {
                    contract: &f.vault,
                    fn_name: "lock",
                    args: (&f.m1, 10i128).into_val(&f.env),
                    sub_invokes: &[],
                }],
            },
        }])
        .lock(&f.vault, &f.m1, &f.owner, &10);
    f.assert_invariants();
}

// [유형: 계약 단위 · Mock 의존성 · 실패·롤백]
// 검증 대상: Router의 마지막 검사 실패가 예치·담보 잠금·포지션을 되돌리는지 확인한다.
// 사전 조건: 잔고가 있지만 아직 예치하지 않은 소유자와 최종 검사 실패용 Mock Router를 준비한다.
// 실행: 예치·잠금·모의 포지션 기록 후 마지막 검사에서 실패시킨다.
// 기대 결과: 볼트 잔고·할당·모의 포지션은 0으로 돌아가고 소유자의 토큰은 그대로 남는다.
#[test]
fn router_final_failure_reverts_deposit_lock_and_position() {
    let f = Fixture::new();
    let r = RouterClient::new(&f.env, &f.router);
    assert!(r.try_open(&f.vault, &f.m1, &f.owner, &100, &true).is_err());
    assert_eq!(f.client().total_assets(), 0);
    assert_eq!(f.client().total_supply(), 0);
    assert_eq!(f.client().free_shares(), 0);
    assert_eq!(f.client().allocation(&f.m1), 0);
    assert_eq!(r.position(&f.owner), 0);
    assert_eq!(
        token::Client::new(&f.env, &f.asset).balance(&f.owner),
        1_000_000
    );
    f.assert_invariants();
}

// [유형: 계약 단위 · Mock 의존성 · 실패·롤백]
// 검증 대상: 담보 전송 실패 시 현금 지급과 장부 변경도 되돌아가는지 확인한다.
// 사전 조건: 정상 할당과 현금 100을 가진 청산인, 담보 미승인 수령자를 준비한다.
// 실행: 현금 91 지급 후 미승인 수령자에게 담보 압류 전송을 시도한다.
// 기대 결과: 뒤의 담보 전송 실패가 앞의 현금 지급까지 취소해 현금과 할당이 보존된다.
#[test]
fn failed_collateral_transfer_reverts_cash_payment_and_accounting() {
    let f = Fixture::new();
    f.fund();
    let bad = Address::generate(&f.env);
    let cash = f
        .env
        .register_stellar_asset_contract_v2(Address::generate(&f.env))
        .address();
    let payer = Address::generate(&f.env);
    let lender = Address::generate(&f.env);
    token::StellarAssetClient::new(&f.env, &cash).mint(&payer, &100);
    assert!(MarketClient::new(&f.env, &f.m1)
        .try_liquidate(&f.vault, &bad, &91, &cash, &payer, &lender)
        .is_err());
    assert_eq!(token::Client::new(&f.env, &cash).balance(&payer), 100);
    assert_eq!(token::Client::new(&f.env, &cash).balance(&lender), 0);
    assert_eq!(f.client().allocation(&f.m1), 100);
    f.assert_invariants();
}

// [Vault Connector 08 · 인출] 입금 방향은 approved_deposit.rs에서 별도로 검증함
// 검증 대상: 동결 상태에서 장부 해제는 가능하고 승인 복구 후에만 실제 출금이 가능한지 확인한다.
// 사전 조건: 담보를 잠근 뒤 발행자가 볼트의 보유 승인을 철회한다.
// 실행: 마켓 할당을 해제하고 인출을 시도한 뒤 승인을 복원해 다시 인출한다.
// 기대 결과: 장부 해제는 가능하지만 동결 중 전송은 실패하고 복원 후 인출해도 다른 마켓 할당은 유지된다.
#[test]
fn frozen_collateral_can_be_released_but_only_withdrawn_after_restore() {
    let f = Fixture::new();
    f.fund();
    let a = token::StellarAssetClient::new(&f.env, &f.asset);
    let sac = token::Client::new(&f.env, &f.asset);
    let before = sac.balance(&f.owner);
    a.set_authorized(&f.vault, &false);
    MarketClient::new(&f.env, &f.m1).unlock(&f.vault, &f.m1);
    assert_eq!(f.client().unencumbered(), 150);
    assert!(f.client().try_withdraw(&150).is_err());
    assert_eq!(f.client().unencumbered(), 150);
    assert_eq!(sac.balance(&f.owner), before);
    assert_eq!(sac.balance(&f.vault), 300);
    a.set_authorized(&f.vault, &true);
    f.client().withdraw(&150);
    assert_eq!(sac.balance(&f.owner), before + 150);
    assert_eq!(sac.balance(&f.vault), 150);
    assert_eq!(f.client().allocation(&f.m5), 150);
    f.assert_invariants();
}

// [유형: 계약 단위 · Mock 의존성]
// 검증 대상: 출금 전 외부 손실을 동기화하고 잘못된 수량이나 잠긴 담보 인출을 거부한다.
// 사전 조건: 자유 잔고 50과 두 할당을 만든다.
// 실행: 0·음수·자유 잔고 초과 인출을 시도하고 외부 회수 후 다시 인출·명시적 동기화한다.
// 기대 결과: 잘못된 인출은 거부되고 실패한 호출의 동기화도 취소되며 별도 sync로 실제 손실을 반영한다.
#[test]
fn withdraw_syncs_external_loss_and_rejects_invalid_or_locked_amounts() {
    let f = Fixture::new();
    f.fund();
    for amount in [0, -1, 51] {
        assert!(f.client().try_withdraw(&amount).is_err());
    }
    token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &60);
    assert!(f.client().try_withdraw(&1).is_err());
    // 실패한 인출은 내부 동기화도 되돌린다. 별도 sync_balance를 호출해 회수 손실을 확정 반영한다.
    assert_eq!(f.client().recorded_total(), 300);
    assert_eq!(f.client().sync_balance(), (0, 60));
    assert_eq!(f.client().unencumbered(), 0);
    assert_eq!(f.client().allocation(&f.m1), 96);
    assert_eq!(f.client().allocation(&f.m5), 144);
    f.assert_invariants();
}

// [유형: TTL · 무권한 유지관리]
// 검증 대상: 별도 관리자 승인 없이 회계·인스턴스의 TTL을 연장할 수 있는지 확인한다.
// 사전 조건: 회계 항목을 만든 뒤 원장을 420,000개 진행해 TTL을 낮춘다.
// 실행: 모든 승인 대역을 제거하고 keep_alive를 호출한다.
// 기대 결과: 관리자 서명 없이 회계·인스턴스 TTL이 연장되고 마켓 할당은 변하지 않는다.
#[test]
fn permissionless_keeper_extends_accounting_and_instance_ttl() {
    use soroban_sdk::testutils::storage::{Instance, Persistent};
    let f = Fixture::new();
    f.fund();
    let before = f.env.as_contract(&f.vault, || {
        f.env.storage().persistent().get_ttl(&Key::Accounting)
    });
    f.env
        .ledger()
        .set_sequence_number(f.env.ledger().sequence() + 420_000);
    f.env.mock_auths(&[]);
    f.client().keep_alive();
    let after = f.env.as_contract(&f.vault, || {
        assert!(f.env.storage().instance().get_ttl() > 100_000);
        f.env.storage().persistent().get_ttl(&Key::Accounting)
    });
    assert!(after >= before);
    assert_eq!(f.client().allocation(&f.m1), 100);
}

// [유형: 속성·상태 전이]
// 검증 대상: 무작위 동작 시퀀스에서 동기화 후 실제 잔고·장부 합계·배정 불변식이 유지되는지 검사한다.
// 사전 조건: 서로 다른 고정 시드 1,000개에 대해 볼트와 두 할당을 새로 만든다.
// 실행: 각 시드에서 기부·회수·예치·인출·추가 잠금 중 12개 동작을 수행하고 매번 동기화한다.
// 기대 결과: 지분 보존·자산 환산 상한이 유지되고 재동기화는 추가 변화를 만들지 않음
#[test]
fn randomized_sequences_preserve_i1_and_i2_after_each_sync() {
    // 재현 가능한 시드 1,000개마다 독립 환경을 만들고 12번의 상태 변경을 검사한다.
    for seed in 1..=1000u64 {
        let f = Fixture::new();
        f.client().deposit(&1000);
        f.lock(&f.m1, 300);
        f.lock(&f.m5, 300);
        let mut rng = seed;
        for _ in 0..12 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let n = ((rng >> 32) % 13 + 1) as i128;
            match rng % 5 {
                0 => {
                    token::Client::new(&f.env, &f.asset).transfer(&f.owner, &f.vault, &n);
                }
                1 => {
                    let n = n.min(f.client().total_assets());
                    if n > 0 {
                        token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &n);
                    }
                }
                2 => {
                    f.client().deposit(&n);
                }
                3 => {
                    if f.client().unencumbered() >= n {
                        f.client().withdraw(&n);
                    }
                }
                _ => {
                    if f.client().unencumbered() >= n {
                        f.lock(&f.m1, n);
                    }
                }
            }
            f.client().sync_balance();
            f.assert_invariants();
            assert_eq!(f.client().sync_balance(), (0, 0));
        }
    }
}

#[contract]
// SAC가 아닌 지분 토큰 대역. 지분 경로가 SAC 전용 승인 함수를 잘못 호출하지 않는지 확인한다.
struct ShareToken;
#[contractimpl]
impl ShareToken {
    pub fn decimals(_env: Env) -> u32 {
        13
    }
    pub fn seed(env: Env, owner: Address, amount: i128) {
        env.storage().persistent().set(&owner, &amount);
    }
    pub fn balance(env: Env, id: Address) -> i128 {
        env.storage().persistent().get(&id).unwrap_or(0)
    }
    pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
        from.require_auth();
        assert!(amount >= 0);
        let from_balance = Self::balance(env.clone(), from.clone());
        assert!(from_balance >= amount);
        if from != to {
            let to_balance = Self::balance(env.clone(), to.clone());
            env.storage()
                .persistent()
                .set(&from, &(from_balance - amount));
            env.storage().persistent().set(&to, &(to_balance + amount));
        }
    }
}
// [유형: 계약 단위 · Mock 의존성 · 권한]
// 검증 대상: 지분 토큰의 출처와 수령 정책을 검사하며 지분 자체를 SAC로 오인하지 않는지 확인한다.
// 사전 조건: SAC가 아닌 Mock 지분 토큰을 등록해 별도 담보 볼트에 예치·잠금한다.
// 실행: 미승인 지분 수령자 압류를 거부한 뒤 수령 정책을 허용해 압류·인출한다.
// 기대 결과: 지분은 등록 출처와 수령 정책으로 처리되고 해당 볼트에 기초 SAC가 이동하지 않는다.
#[test]
fn lending_shares_use_registered_provenance_and_recipient_policy_not_sac_auth() {
    let f = Fixture::new();
    let share = f.env.register(ShareToken, ());
    let registry = RegistryClient::new(&f.env, &f.registry);
    registry.set_asset(
        &share,
        &AssetConfig {
            kind: AssetKind::LendingShare,
            base_asset: f.asset.clone(),
            depth: 1,
        },
    );
    let v = f.env.register(
        CollateralVault,
        (
            f.owner.clone(),
            share.clone(),
            f.router.clone(),
            f.registry.clone(),
        ),
    );
    let c = CollateralVaultClient::new(&f.env, &v);
    ShareTokenClient::new(&f.env, &share).seed(&f.owner, &100);
    c.deposit(&100);
    registry.set_market(&f.m1, &share);
    RouterClient::new(&f.env, &f.router).lock(&v, &f.m1, &f.owner, &90);
    let m = MarketClient::new(&f.env, &f.m1);
    assert!(m.try_seize(&v, &f.m1, &f.owner, &50).is_err());
    assert_eq!(c.allocation(&f.m1), 90);
    registry.allow_receive(&share, &f.owner);
    m.seize(&v, &f.m1, &f.owner, &50);
    assert_eq!(c.total_assets(), 50);
    assert_eq!(c.allocation(&f.m1), 40);
    assert_eq!(token::Client::new(&f.env, &f.asset).balance(&v), 0);
    c.withdraw(&10);
    assert_eq!(c.total_assets(), 40);
}
// [유형: 계약 단위 · Mock 의존성 · 회계·반올림]
// 검증 대상: 회계 상태가 사라지면 기존 자산을 0으로 재초기화하지 않고 실패하는지 확인한다.
// 사전 조건: 실제 자산 300을 보관한 볼트의 회계 키만 테스트에서 강제로 제거한다.
// 실행: 자유 잔고 조회·동기화·인출을 시도한다.
// 기대 결과: 자산을 0으로 재초기화하지 않고 실패하며 실제 토큰 300은 볼트에 남는다.
#[test]
fn missing_accounting_fails_closed_instead_of_reinitializing_balances() {
    let f = Fixture::new();
    f.fund();
    f.env.as_contract(&f.vault, || {
        f.env.storage().persistent().remove(&Key::Accounting)
    });
    assert!(f.client().try_unencumbered().is_err());
    assert!(f.client().try_sync_balance().is_err());
    assert!(f.client().try_withdraw(&1).is_err());
    assert_eq!(f.client().total_assets(), 300);
}

// 최소 예치도 6자리 offset 지분을 발행하며 자유 지분 환매 후 공급과 잔고가 0이 됨
#[test]
fn shares_mint_burn_and_metadata_match_underlying_plus_six() {
    let f = Fixture::new();
    let c = f.client();
    assert_eq!(c.decimals(), 13);
    assert_eq!(c.symbol(), String::from_str(&f.env, "rcVAULT"));
    assert_eq!(
        c.name(),
        String::from_str(&f.env, "Radius Collateral Vault")
    );
    assert_eq!(c.preview_deposit(&1), 1_000_000);
    c.deposit(&1);
    assert_eq!(c.balance(&f.owner), 1_000_000);
    assert_eq!(c.balance(&Address::generate(&f.env)), 0);
    assert_eq!(c.convert_to_assets(&1_000_000), 1);
    assert_eq!(c.preview_withdraw(&1), 1_000_000);
    c.redeem(&1_000_000);
    assert_eq!(c.total_assets(), 0);
    assert_eq!(c.total_supply(), 0);
}

// 잠금 지분은 전송·직접 환매로 우회할 수 없고 해제된 지분만 소각 가능함
#[test]
fn locked_shares_cannot_transfer_or_redeem_and_require_router_auth() {
    let f = Fixture::new();
    f.fund();
    let c = f.client();
    assert_eq!(c.allocated_shares(&f.m1), 100_000_000);
    assert!(c.try_redeem(&50_000_001).is_err());
    assert!(c
        .try_transfer(&f.owner, &Address::generate(&f.env), &1)
        .is_err());
    assert!(c
        .try_transfer_from(&f.owner, &f.owner, &f.owner, &1)
        .is_err());
    f.env.mock_auths(&[]);
    assert!(c.try_redeem(&1).is_err());
    f.env.mock_all_auths();
    c.redeem(&50_000_000);
    assert_eq!(c.total_supply(), 250_000_000);
    assert_eq!(c.allocation(&f.m1), 100);
    assert_eq!(c.allocation(&f.m5), 150);
}

// 기부 후 발행은 내림·출금 소각은 올림이며 가상 지분 몫이 전액 환매 후 남을 수 있음
#[test]
fn donation_reprices_locked_shares_and_full_redeem_retains_virtual_dust() {
    let f = Fixture::new();
    let c = f.client();
    c.deposit(&100);
    f.lock(&f.m1, 50);
    token::Client::new(&f.env, &f.asset).transfer(&f.owner, &f.vault, &101);
    assert_eq!(c.allocation(&f.m1), 100);
    assert_eq!(c.convert_to_shares(&1), 500_000);
    assert_eq!(c.preview_withdraw(&1), 500_000);
    MarketClient::new(&f.env, &f.m1).unlock(&f.vault, &f.m1);
    c.redeem(&c.total_supply());
    assert_eq!(c.total_supply(), 0);
    assert_eq!(c.total_assets(), 1);
    assert_eq!(c.unencumbered(), 0);
}

// 초기 기부로 환산 지분이 0이면 예치 자체를 거절하여 자산만 잃는 경우를 방지함
#[test]
fn donation_before_first_deposit_rejects_zero_shares() {
    let f = Fixture::new();
    token::Client::new(&f.env, &f.asset).transfer(&f.owner, &f.vault, &1_000_000);
    token::StellarAssetClient::new(&f.env, &f.asset).mint(&f.owner, &1);
    assert!(f.client().try_deposit(&1).is_err());
    assert_eq!(f.client().total_supply(), 0);
    assert_eq!(token::Client::new(&f.env, &f.asset).balance(&f.owner), 1);
}

// 공급량의 i128 경계를 넘는 발행은 토큰 전송까지 취소하며 U256 중간 곱셈은 안전하게 계산함
#[test]
fn share_supply_overflow_rejects_without_transferring_assets() {
    let f = Fixture::new();
    let amount = i128::MAX / SHARE_OFFSET;
    token::StellarAssetClient::new(&f.env, &f.asset).mint(&f.owner, &(amount - 1_000_000));
    f.client().deposit(&amount);
    assert!(f.client().total_supply() > 0);
    token::StellarAssetClient::new(&f.env, &f.asset).mint(&f.owner, &10);
    let before = f.client().total_assets();
    assert!(f.client().try_deposit(&10).is_err());
    assert_eq!(f.client().total_assets(), before);
    // 가상 지분을 더한 분모가 i128을 넘어도 U256 환산으로 기존 지분을 회수할 수 있음
    let all = f.client().total_supply();
    f.client().redeem(&all);
    assert_eq!(f.client().total_supply(), 0);
    assert_eq!(f.client().total_assets(), 0);
}

// 담보 전송 실패는 소각도 취소하며 전액 회수 후에는 0가치 지분을 해제·소각할 수 있음
#[test]
fn failed_redeem_rolls_back_shares_and_total_loss_shares_can_be_burned() {
    let f = Fixture::new();
    f.client().deposit(&100);
    let admin = token::StellarAssetClient::new(&f.env, &f.asset);
    admin.set_authorized(&f.owner, &false);
    assert!(f.client().try_redeem(&100_000_000).is_err());
    assert_eq!(f.client().total_supply(), 100_000_000);
    assert_eq!(f.client().total_assets(), 100);
    f.lock(&f.m1, 100);
    admin.clawback(&f.vault, &100);
    MarketClient::new(&f.env, &f.m1).unlock(&f.vault, &f.m1);
    f.client().redeem(&100_000_000);
    assert_eq!(f.client().total_supply(), 0);
}

// 나누어떨어지지 않는 환산에서 예치 내림·출금 올림을 독립 정수식으로 검증함
#[test]
fn non_integral_share_conversion_rounding_protects_locked_balance() {
    let f = Fixture::new();
    let c = f.client();
    c.deposit(&100);
    token::Client::new(&f.env, &f.asset).transfer(&f.owner, &f.vault, &1);
    assert_eq!(c.preview_deposit(&1), 101_000_000 / 102);
    assert_eq!(c.preview_withdraw(&1), (101_000_000 + 101) / 102);
    f.lock(&f.m1, 50);
    let locked = c.allocated_shares(&f.m1);
    let before = c.total_supply();
    let burned = c.preview_withdraw(&1);
    c.withdraw(&1);
    assert_eq!(c.total_supply(), before - burned);
    assert_eq!(c.allocated_shares(&f.m1), locked);
    f.assert_invariants();
}

// 기부로 지분 환율이 바뀐 뒤에는 회수 전 환율로 소각량을 올림하고, 손실을 한 번만 기록함
#[test]
fn clawback_burns_free_shares_at_pre_loss_rate_once() {
    use soroban_sdk::{testutils::Events as _, Event};
    let f = Fixture::new();
    f.fund();
    let cv = f.client();
    token::Client::new(&f.env, &f.asset).transfer(&f.owner, &f.vault, &7);
    assert_eq!(cv.sync_balance(), (7, 0));
    let before = cv.allocations();
    let burn = (40 * 301 * SHARE_OFFSET + 307) / 308;
    let issuer = token::StellarAssetClient::new(&f.env, &f.asset);
    issuer.clawback(&f.vault, &40);
    assert_eq!(cv.free_shares(), 50 * SHARE_OFFSET - burn);
    assert_eq!(cv.allocations(), before);
    assert_eq!(cv.sync_balance(), (0, 40));
    assert_eq!(
        f.env.events().all(),
        std::vec![
            ShareBurned {
                owner: f.owner.clone(),
                assets: 40,
                shares: burn
            }
            .to_xdr(&f.env, &f.vault),
            Synced {
                surplus: 0,
                shortfall: 40
            }
            .to_xdr(&f.env, &f.vault)
        ]
    );
    assert_eq!(cv.sync_balance(), (0, 0));
    assert!(f.env.events().all().events().is_empty());
    assert_eq!(cv.allocations(), before);
    f.assert_invariants();
}

// 별도 sync 없이 인출하면 먼저 자유 지분에서 손실을 정산하고 남은 수량만 전송함
#[test]
fn withdraw_after_clawback_can_only_use_remaining_free_collateral() {
    let f = Fixture::new();
    f.fund();
    let cv = f.client();
    token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &40);
    assert!(cv.try_withdraw(&11).is_err());
    assert_eq!(cv.recorded_total(), 300);
    cv.withdraw(&10);
    assert_eq!(cv.unencumbered(), 0);
    assert_eq!(cv.total_assets(), 250);
    assert_eq!(cv.allocation(&f.m1), 100);
    assert_eq!(cv.allocation(&f.m5), 150);
    assert_eq!(cv.sync_balance(), (0, 0));
    f.assert_invariants();
}

// 잠금이 없는 볼트가 전액 회수되면 자유 지분도 소진되고 새 예치는 초기 환율로 처리함
#[test]
fn full_clawback_without_allocations_resets_free_supply() {
    let f = Fixture::new();
    let cv = f.client();
    cv.deposit(&300);
    token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &300);
    assert_eq!(cv.sync_balance(), (0, 300));
    assert_eq!(cv.total_supply(), 0);
    cv.deposit(&1);
    assert_eq!(cv.free_shares(), SHARE_OFFSET);
    assert_eq!(cv.unencumbered(), 1);
    f.assert_invariants();
}
