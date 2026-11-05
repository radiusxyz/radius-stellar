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
struct Market;
#[contractimpl]
impl Market {
    pub fn release(env: Env, vault: Address, market: Address) {
        CollateralVaultClient::new(&env, &vault).release(&market);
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
    fn fund(&self) {
        self.client().deposit(&300);
        self.lock(&self.m1, 100);
        self.lock(&self.m5, 150);
    }
    fn assert_invariants(&self) {
        let c = self.client();
        let sum: i128 = c
            .allocations()
            .iter()
            .map(|a| {
                assert!(a.amount > 0);
                a.amount
            })
            .sum();
        assert!(c.unencumbered() >= 0);
        assert_eq!(c.unencumbered() + sum, c.recorded_total());
        assert_eq!(c.recorded_total(), c.total_assets());
        assert!(c.allocations().len() <= MAX_ALLOCATIONS);
    }
}

// 검증: 시장별 배정분이 분리되어 해제가 자기 시장에만 영향을 주는지 확인한다.
#[test]
fn allocations_are_isolated_and_release_only_affects_own_market() {
    let f = Fixture::new();
    f.fund();
    assert_eq!(f.client().unencumbered(), 50);
    f.env.mock_auths(&[]);
    MarketClient::new(&f.env, &f.m1).release(&f.vault, &f.m1);
    assert_eq!(f.client().unencumbered(), 150);
    assert_eq!(f.client().allocation(&f.m5), 150);
    assert_eq!(f.client().allocation(&f.m1), 0);
    f.assert_invariants();
}

// 검증: 시장 권한으로 다른 시장의 담보나 자기 배정 한도 초과 수량을 압류할 수 없는지 확인한다.
#[test]
fn controller_cannot_take_other_market_or_exceed_allocation() {
    let f = Fixture::new();
    f.fund();
    f.env.mock_auths(&[]);
    let m = MarketClient::new(&f.env, &f.m1);
    assert!(m.try_seize(&f.vault, &f.m5, &f.owner, &1).is_err());
    assert!(m.try_release(&f.vault, &f.m5).is_err());
    assert!(m.try_seize(&f.vault, &f.m1, &f.owner, &101).is_err());
    assert!(f.client().try_seize(&f.m1, &f.owner, &1).is_err());
    assert!(f.client().try_release(&f.m1).is_err());
    assert!(m.try_seize(&f.vault, &f.m1, &f.vault, &1).is_err());
    assert_eq!(f.client().allocation(&f.m5), 150);
    assert_eq!(f.client().allocation(&f.m1), 100);
    m.seize(&f.vault, &f.m1, &f.owner, &91);
    assert_eq!(f.client().allocation(&f.m1), 9);
    f.assert_invariants();
}

// 검증: 회수 손실을 자유 잔액부터 차감한 뒤 비례 배분하며 재동기화가 추가 손실을 만들지 않는지 확인한다.
#[test]
fn clawback_free_first_then_pro_rata_and_sync_idempotent() {
    let f = Fixture::new();
    f.fund();
    token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &80);
    f.env.mock_auths(&[]);
    assert_eq!(f.client().sync_balance(), (0, 80));
    assert_eq!(f.client().unencumbered(), 0);
    assert_eq!(f.client().allocation(&f.m1), 88);
    assert_eq!(f.client().allocation(&f.m5), 132);
    assert_eq!(f.client().sync_balance(), (0, 0));
    f.assert_invariants();
}

// 검증: 직접 기부와 전액 회수 후 자유 잔액·배정분·실제 잔고의 정합성을 확인한다.
#[test]
fn donations_and_full_clawback_preserve_exact_accounting() {
    let f = Fixture::new();
    f.fund();
    token::Client::new(&f.env, &f.asset).transfer(&f.owner, &f.vault, &7);
    assert_eq!(f.client().sync_balance(), (7, 0));
    assert_eq!(f.client().unencumbered(), 57);
    token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &307);
    f.client().sync_balance();
    assert_eq!(f.client().allocations().len(), 0);
    f.assert_invariants();
    f.env.mock_auths(&[]);
    MarketClient::new(&f.env, &f.m1).release(&f.vault, &f.m1);
}

// 검증: 손실 배분 반올림 동률을 시장 순서로 결정하고 잔여 최소 단위가 유실되지 않는지 확인한다.
#[test]
fn rounding_ties_use_market_order_and_do_not_create_dust() {
    let f = Fixture::new();
    f.client().deposit(&3);
    f.lock(&f.m5, 1);
    f.lock(&f.m1, 1);
    token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &2);
    f.client().sync_balance();
    let first = if f.m1 < f.m5 { &f.m1 } else { &f.m5 };
    assert_eq!(f.client().allocation(first), 0);
    f.assert_invariants();
}

// 검증: 11번째 활성 배정을 거부하고 해제된 슬롯은 새 시장에 재사용할 수 있는지 검사한다.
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
    assert!(RouterClient::new(&f.env, &f.router)
        .try_lock(&f.vault, &markets[10], &f.owner, &10)
        .is_err());
    MarketClient::new(&f.env, &markets[0]).release(&f.vault, &markets[0]);
    f.lock(&markets[10], 10);
    f.assert_invariants();
}

// 검증: 등록되지 않거나 지원하지 않는 시장·자산을 거부한다.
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

// 검증: 예치와 Router 호출에 필요한 정확한 승인 트리가 요구되는지 검사한다.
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

// 검증: Router의 마지막 검사 실패가 예치·담보 잠금·포지션을 되돌리는지 확인한다.
#[test]
fn router_final_failure_reverts_deposit_lock_and_position() {
    let f = Fixture::new();
    let r = RouterClient::new(&f.env, &f.router);
    assert!(r.try_open(&f.vault, &f.m1, &f.owner, &100, &true).is_err());
    assert_eq!(f.client().total_assets(), 0);
    assert_eq!(f.client().allocation(&f.m1), 0);
    assert_eq!(r.position(&f.owner), 0);
    assert_eq!(
        token::Client::new(&f.env, &f.asset).balance(&f.owner),
        1_000_000
    );
    f.assert_invariants();
}

// 검증: 담보 전송 실패 시 현금 지급과 장부 변경도 되돌아가는지 확인한다.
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

// 검증: 동결 상태에서 장부 해제는 가능하고 승인 복구 후에만 실제 출금이 가능한지 확인한다.
#[test]
fn frozen_collateral_can_be_released_but_only_withdrawn_after_restore() {
    let f = Fixture::new();
    f.fund();
    let a = token::StellarAssetClient::new(&f.env, &f.asset);
    a.set_authorized(&f.vault, &false);
    MarketClient::new(&f.env, &f.m1).release(&f.vault, &f.m1);
    assert_eq!(f.client().unencumbered(), 150);
    assert!(f.client().try_withdraw(&150).is_err());
    assert_eq!(f.client().unencumbered(), 150);
    a.set_authorized(&f.vault, &true);
    f.client().withdraw(&150);
    assert_eq!(f.client().allocation(&f.m5), 150);
    f.assert_invariants();
}

// 검증: 출금 전 외부 손실을 동기화하고 잘못된 수량이나 잠긴 담보 인출을 거부한다.
#[test]
fn withdraw_syncs_external_loss_and_rejects_invalid_or_locked_amounts() {
    let f = Fixture::new();
    f.fund();
    for amount in [0, -1, 51] {
        assert!(f.client().try_withdraw(&amount).is_err());
    }
    token::StellarAssetClient::new(&f.env, &f.asset).clawback(&f.vault, &60);
    assert!(f.client().try_withdraw(&1).is_err());
    // Failed withdraw rolls back the sync too; an explicit sync then reconciles.
    f.client().sync_balance();
    assert_eq!(f.client().unencumbered(), 0);
    f.assert_invariants();
}

// 검증: 별도 관리자 승인 없이 회계·인스턴스의 TTL을 연장할 수 있는지 확인한다.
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

// 검증: 무작위 동작 시퀀스에서 동기화 후 실제 잔고·장부 합계·배정 불변식이 유지되는지 검사한다.
#[test]
fn randomized_sequences_preserve_i1_and_i2_after_each_sync() {
    // 1,000 reproducible independent sequences, 12 state transitions each.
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
struct ShareToken;
#[contractimpl]
impl ShareToken {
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
// 검증: 지분 토큰의 출처와 수령 정책을 검사하며 지분 자체를 SAC로 오인하지 않는지 확인한다.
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
// 검증: 회계 상태가 사라지면 기존 자산을 0으로 재초기화하지 않고 실패하는지 확인한다.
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
