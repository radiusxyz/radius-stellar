use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger, MockAuth, MockAuthInvoke},
    IntoVal,
};
#[contract]
struct FactoryMock;
#[contractimpl]
impl FactoryMock {
    pub fn ping() {}
}
struct F {
    e: Env,
    admin: Address,
    id: Address,
    factory: Address,
}
impl F {
    fn new() -> Self {
        let e = Env::default();
        e.mock_all_auths();
        e.ledger().set_timestamp(100);
        let admin = Address::generate(&e);
        let id = e.register(MarketRegistry, (admin.clone(), 60u64));
        let factory = e.register(FactoryMock, ());
        Self {
            e,
            admin,
            id,
            factory,
        }
    }
    fn c(&self) -> MarketRegistryClient<'_> {
        MarketRegistryClient::new(&self.e, &self.id)
    }
}
// 최초 승인은 한 번뿐이며 취소 후에도 우회하여 재승인할 수 없다.
#[test]
fn bootstrap_once_and_revoke() {
    let f = F::new();
    let c = f.c();
    assert!(!c.is_factory(&f.factory));
    assert!(c.try_bootstrap_factory(&Address::generate(&f.e)).is_err());
    c.bootstrap_factory(&f.factory);
    assert!(c.is_factory(&f.factory));
    c.revoke_factory(&f.factory);
    assert!(!c.is_factory(&f.factory));
    assert!(c.try_bootstrap_factory(&f.factory).is_err());
    assert!(c.try_revoke_factory(&f.factory).is_err());
}
// 제안 취소·중복·대기 직전 거부·정확한 경계 승인과 재승인 대기를 검사한다.
#[test]
fn proposal_delay_cancel_and_readmission() {
    let f = F::new();
    let c = f.c();
    c.propose_factory(&f.factory);
    assert_eq!(c.proposed_ready_at(&f.factory), Some(160));
    assert!(c.try_propose_factory(&f.factory).is_err());
    c.cancel_factory_proposal(&f.factory);
    assert!(c.try_accept_factory(&f.factory).is_err());
    c.propose_factory(&f.factory);
    f.e.ledger().set_timestamp(159);
    assert!(c.try_accept_factory(&f.factory).is_err());
    f.e.ledger().set_timestamp(160);
    c.accept_factory(&f.factory);
    assert_eq!(c.proposed_ready_at(&f.factory), None);
    c.revoke_factory(&f.factory);
    c.propose_factory(&f.factory);
    assert_eq!(c.proposed_ready_at(&f.factory), Some(220));
    assert!(c.try_accept_factory(&f.factory).is_err());
}
// 모든 관리 변경은 관리자 인증이 필요하며 정확한 승인 트리로만 성공한다.
#[test]
fn administration_requires_auth() {
    let f = F::new();
    let c = f.c();
    f.e.mock_auths(&[]);
    assert!(c.try_bootstrap_factory(&f.factory).is_err());
    assert!(c.try_propose_factory(&f.factory).is_err());
    assert!(c.try_accept_factory(&f.factory).is_err());
    assert!(c.try_cancel_factory_proposal(&f.factory).is_err());
    assert!(c.try_revoke_factory(&f.factory).is_err());
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &f.id,
            fn_name: "bootstrap_factory",
            args: (f.factory.clone(),).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    c.bootstrap_factory(&f.factory);
    assert!(c.is_factory(&f.factory));
}
// 조회는 공개이며 미등록 주소와 빈 페이지를 안전하게 반환한다. 시간 덧셈은 오버플로를 거부한다.
#[test]
fn empty_reads_and_timestamp_overflow() {
    let f = F::new();
    let c = f.c();
    assert_eq!(c.market_count(), 0);
    assert_eq!(c.market_at(&0), None);
    assert!(c.markets_slice(&u32::MAX, &u32::MAX).is_empty());
    assert_eq!(c.record(&f.factory), None);
    assert!(!c.is_market(&f.factory));
    assert!(c.try_register(&f.factory, &f.factory).is_err());
    f.e.ledger().set_timestamp(u64::MAX);
    assert!(c.try_propose_factory(&f.factory).is_err());
    assert_eq!(c.proposed_ready_at(&f.factory), None);
}
