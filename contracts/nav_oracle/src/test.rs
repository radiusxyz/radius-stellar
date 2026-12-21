use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events as _, Ledger, MockAuth, MockAuthInvoke},
    Event, IntoVal,
};
#[contract]
struct Feed;
#[contractimpl]
impl Feed {
    pub fn __constructor(e: Env, collateral: Address, price: i128) {
        e.storage().instance().set(&0u32, &collateral);
        e.storage().instance().set(&1u32, &price);
    }
    pub fn collateral(e: Env) -> Address {
        e.storage().instance().get(&0u32).unwrap()
    }
    pub fn get_price(e: Env) -> i128 {
        let price: i128 = e.storage().instance().get(&1u32).unwrap();
        assert!(price >= 0, "피드 장애");
        price
    }
    pub fn set(e: Env, price: i128) {
        e.storage().instance().set(&1u32, &price);
    }
}
struct F {
    e: Env,
    owner: Address,
    asset: Address,
    initial: Address,
    id: Address,
}
impl F {
    fn new() -> Self {
        let e = Env::default();
        e.mock_all_auths();
        e.ledger().set_timestamp(100);
        let owner = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(owner.clone())
            .address();
        let initial = e.register(Feed, (asset.clone(), -1i128));
        let id = e.register(
            NavOracle,
            (owner.clone(), asset.clone(), initial.clone(), 60u64),
        );
        Self {
            e,
            owner,
            asset,
            initial,
            id,
        }
    }
    fn c(&self) -> NavOracleClient<'_> {
        NavOracleClient::new(&self.e, &self.id)
    }
    fn feed(&self, price: i128) -> Address {
        self.e.register(Feed, (self.asset.clone(), price))
    }
}
// 초기 피드 장애는 배포를 막지 않으며, 읽기 실패·0·floor 경계를 안전하게 처리한다.
#[test]
fn bootstrap_and_floor_failure_boundaries() {
    let f = F::new();
    let c = f.c();
    assert!(c.is_approved(&f.initial));
    assert_eq!(c.source_delay(), 60);
    assert!(!c.is_above_floor(&1));
    assert!(c.try_get_price().is_err());
    let feed = FeedClient::new(&f.e, &f.initial);
    feed.set(&0);
    assert!(!c.is_above_floor(&0));
    assert_eq!(c.try_get_price(), Err(Ok(Error::InvalidPrice.into())));
    feed.set(&9500000);
    assert!(c.is_above_floor(&9500000));
    assert!(!c.is_above_floor(&9500001));
}
// 제안·승인은 분리되며 대기 직전 거부, 정확한 경계 승인, 승인된 피드 즉시 전환을 검증한다.
#[test]
fn delayed_approval_separate_activation_and_events() {
    let f = F::new();
    let c = f.c();
    let source = f.feed(10000000);
    c.propose_source(&source);
    assert_eq!(
        f.e.events().all(),
        std::vec![SourceProposed {
            source: source.clone(),
            ready_at: 160
        }
        .to_xdr(&f.e, &f.id)]
    );
    assert_eq!(c.proposed_ready_at(&source), Some(160));
    assert_eq!(
        c.try_propose_source(&source),
        Err(Ok(Error::AlreadyProposed.into()))
    );
    assert_eq!(
        c.try_set_active_source(&source),
        Err(Ok(Error::NotApproved.into()))
    );
    f.e.ledger().set_timestamp(159);
    assert_eq!(
        c.try_approve_source(&source),
        Err(Ok(Error::NotReady.into()))
    );
    assert_eq!(c.proposed_ready_at(&source), Some(160));
    f.e.ledger().set_timestamp(160);
    c.approve_source(&source);
    assert_eq!(
        f.e.events().all(),
        std::vec![SourceApproved {
            source: source.clone()
        }
        .to_xdr(&f.e, &f.id)]
    );
    assert_eq!(c.active_source(), f.initial);
    assert_eq!(c.proposed_ready_at(&source), None);
    assert_eq!(
        c.try_propose_source(&source),
        Err(Ok(Error::AlreadyApproved.into()))
    );
    c.set_active_source(&source);
    assert_eq!(
        f.e.events().all(),
        std::vec![ActiveSourceSet {
            source: source.clone()
        }
        .to_xdr(&f.e, &f.id)]
    );
    assert_eq!(c.get_price(), 10000000);
    c.set_active_source(&f.initial);
    assert!(c.try_get_price().is_err());
}
// 승인 때 가격을 재검사하지 않는 Ethereum 정책과 활성 가격원 삭제 금지를 확인한다.
#[test]
fn removal_and_outage_switch_policy() {
    let f = F::new();
    let c = f.c();
    let s = f.feed(1);
    c.propose_source(&s);
    FeedClient::new(&f.e, &s).set(&-1);
    f.e.ledger().set_timestamp(160);
    c.approve_source(&s);
    c.set_active_source(&s);
    assert!(!c.is_above_floor(&1));
    assert_eq!(c.try_remove_source(&s), Err(Ok(Error::SourceActive.into())));
    c.set_active_source(&f.initial);
    c.remove_source(&s);
    assert_eq!(
        f.e.events().all(),
        std::vec![SourceRemoved { source: s.clone() }.to_xdr(&f.e, &f.id)]
    );
    assert!(!c.is_approved(&s));
    assert_eq!(
        c.try_set_active_source(&s),
        Err(Ok(Error::NotApproved.into()))
    );
    FeedClient::new(&f.e, &s).set(&1);
    c.propose_source(&s);
    c.remove_source(&s);
    assert_eq!(c.proposed_ready_at(&s), None);
    assert_eq!(c.try_approve_source(&s), Err(Ok(Error::NotProposed.into())));
}
// 잘못된 계약·담보·가격과 시간 오버플로는 제안 상태를 남기지 않는다.
#[test]
fn invalid_proposals_leave_no_state() {
    let f = F::new();
    let c = f.c();
    let wrong = f.e.register(Feed, (Address::generate(&f.e), 1i128));
    for s in [
        Address::generate(&f.e),
        f.asset.clone(),
        f.id.clone(),
        wrong,
    ] {
        assert_eq!(
            c.try_propose_source(&s),
            Err(Ok(Error::InvalidSource.into()))
        );
        assert_eq!(c.proposed_ready_at(&s), None);
    }
    for price in [0, -1] {
        let s = f.feed(price);
        assert_eq!(
            c.try_propose_source(&s),
            Err(Ok(Error::InvalidPrice.into()))
        );
        assert_eq!(c.proposed_ready_at(&s), None);
    }
    let s = f.feed(1);
    f.e.ledger().set_timestamp(u64::MAX);
    assert_eq!(c.try_propose_source(&s), Err(Ok(Error::Overflow.into())));
    assert_eq!(c.proposed_ready_at(&s), None);
}
// 무서명 관리 호출은 모두 실패하며 정확한 소유자 승인 트리만 제안을 허용한다.
#[test]
fn management_requires_owner_auth() {
    let f = F::new();
    let c = f.c();
    let s = f.feed(1);
    let next = Address::generate(&f.e);
    f.e.mock_auths(&[]);
    assert!(c.try_propose_source(&s).is_err());
    assert!(c.try_approve_source(&s).is_err());
    assert!(c.try_set_active_source(&s).is_err());
    assert!(c.try_remove_source(&s).is_err());
    assert!(c.try_transfer_ownership(&Some(next)).is_err());
    assert!(c.try_renounce_ownership().is_err());
    f.e.mock_auths(&[MockAuth {
        address: &f.owner,
        invoke: &MockAuthInvoke {
            contract: &f.id,
            fn_name: "propose_source",
            args: (s.clone(),).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    c.propose_source(&s);
    assert_eq!(f.e.auths().len(), 1);
}
// 소유권은 새 관리자의 수락 전까지 이전되지 않으며 취소·포기 금지를 검증한다.
#[test]
fn two_step_ownership_and_cancellation() {
    let f = F::new();
    let c = f.c();
    let next = Address::generate(&f.e);
    c.transfer_ownership(&Some(next.clone()));
    assert_eq!(c.owner(), f.owner);
    c.transfer_ownership(&None);
    assert_eq!(
        c.try_accept_ownership(),
        Err(Ok(Error::NoPendingOwner.into()))
    );
    c.transfer_ownership(&Some(next.clone()));
    f.e.mock_auths(&[]);
    assert!(c.try_accept_ownership().is_err());
    f.e.mock_auths(&[MockAuth {
        address: &next,
        invoke: &MockAuthInvoke {
            contract: &f.id,
            fn_name: "accept_ownership",
            args: ().into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    c.accept_ownership();
    assert_eq!(c.owner(), next);
    assert_eq!(c.pending_owner(), None);
    f.e.mock_all_auths();
    assert_eq!(
        c.try_renounce_ownership(),
        Err(Ok(Error::RenounceDisabled.into()))
    );
}
// TTL 갱신은 승인·제안 내용이나 대기 마감 시각을 바꾸지 않는다.
#[test]
fn keep_alive_preserves_source_policy() {
    use soroban_sdk::testutils::storage::Persistent;
    let f = F::new();
    let c = f.c();
    let s = f.feed(1);
    c.propose_source(&s);
    c.keep_alive(&soroban_sdk::vec![&f.e, s.clone()]);
    assert_eq!(c.proposed_ready_at(&s), Some(160));
    assert_eq!(c.active_source(), f.initial);
    f.e.as_contract(&f.id, || {
        assert!(f.e.storage().persistent().get_ttl(&Key::Source(s)) >= 500000)
    });
}
// 대기 시간 0은 생성 시 거부한다.
#[test]
#[should_panic(expected = "Error(Contract, #2)")]
fn zero_delay_rejected() {
    let f = F::new();
    f.e.register(NavOracle, (f.owner, f.asset, f.initial, 0u64));
}
extern crate std;
