//! 온체인 KYC 기록·만료·철회·갱신 권한을 검증한다. 외부 API 동기화 검증은 아니다.
use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger, MockAuth, MockAuthInvoke},
    IntoVal,
};

fn setup() -> (Env, Address, Address, Address, Address) {
    let e = Env::default();
    e.mock_all_auths();
    e.ledger().set_timestamp(1000);
    let updater = Address::generate(&e);
    let who = Address::generate(&e);
    let asset = e
        .register_stellar_asset_contract_v2(Address::generate(&e))
        .address();
    let id = e.register(PermissionAdapter, (updater.clone(),));
    (e, updater, who, asset, id)
}
// 만료 직전까지 허용하고 정확한 만료 시각부터 거절한다. 재승인·철회도 즉시 반영한다.
#[test]
fn missing_expiry_renewal_and_revocation() {
    let (e, _, who, asset, id) = setup();
    let c = PermissionAdapterClient::new(&e, &id);
    assert!(!c.is_approved(&who, &asset));
    c.set_approval(&who, &asset, &1100);
    assert!(!c.is_approved(&Address::generate(&e), &asset));
    assert!(!c.is_approved(&who, &Address::generate(&e)));
    e.ledger().set_timestamp(1099);
    assert!(c.is_approved(&who, &asset));
    e.ledger().set_timestamp(1100);
    assert!(!c.is_approved(&who, &asset));
    c.set_approval(&who, &asset, &1200);
    assert!(c.is_approved(&who, &asset));
    c.revoke(&who, &asset);
    assert!(!c.is_approved(&who, &asset));
}
// 승인·철회 모두 고정 updater의 정확한 서명을 요구한다. 조회는 서명 없이 가능하다.
#[test]
fn writes_require_updater_auth() {
    let (e, updater, who, asset, id) = setup();
    let c = PermissionAdapterClient::new(&e, &id);
    e.mock_auths(&[]);
    assert!(c.try_set_approval(&who, &asset, &1100).is_err());
    assert!(!c.is_approved(&who, &asset));
    e.mock_auths(&[MockAuth {
        address: &updater,
        invoke: &MockAuthInvoke {
            contract: &id,
            fn_name: "set_approval",
            args: (who.clone(), asset.clone(), 1100u64).into_val(&e),
            sub_invokes: &[],
        },
    }]);
    c.set_approval(&who, &asset, &1100);
    e.mock_auths(&[]);
    assert!(c.try_revoke(&who, &asset).is_err());
    assert!(c.is_approved(&who, &asset));
}
// 과거·현재 만료값과 SAC가 아닌 자산은 등록하지 않는다.
#[test]
fn invalid_records_are_rejected() {
    let (e, _, who, asset, id) = setup();
    let c = PermissionAdapterClient::new(&e, &id);
    assert_eq!(
        c.try_set_approval(&who, &asset, &1000),
        Err(Ok(Error::InvalidConfig.into()))
    );
    assert_eq!(
        c.try_set_approval(&who, &asset, &999),
        Err(Ok(Error::InvalidConfig.into()))
    );
    assert_eq!(
        c.try_set_approval(&who, &id, &1100),
        Err(Ok(Error::UnsupportedAsset.into()))
    );
    assert!(!c.is_approved(&who, &asset));
}
// TTL 연장 후에도 KYC 만료 시각은 바뀌지 않는다.
#[test]
fn storage_retention_does_not_extend_kyc_validity() {
    use soroban_sdk::testutils::storage::Persistent;
    let (e, _, who, asset, id) = setup();
    let c = PermissionAdapterClient::new(&e, &id);
    c.set_approval(&who, &asset, &1100);
    e.ledger()
        .set_sequence_number(e.ledger().sequence() + 420000);
    assert!(c.is_approved(&who, &asset));
    e.as_contract(&id, || {
        assert_eq!(
            e.storage()
                .persistent()
                .get_ttl(&Key::Approval(who.clone(), asset.clone())),
            500000
        )
    });
    e.ledger().set_timestamp(1100);
    assert!(!c.is_approved(&who, &asset));
}
