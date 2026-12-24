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
    let id = e.register(PermissionAdapter, (updater.clone(), Address::generate(&e)));
    (e, updater, who, asset, id)
}
// 만료 직전까지 허용하고 정확한 만료 시각부터 거절한다. 재승인·철회도 즉시 반영한다.
#[test]
fn missing_expiry_renewal_and_revocation() {
    let (e, _, who, asset, id) = setup();
    let c = PermissionAdapterClient::new(&e, &id);
    let check = |expected| {
        assert_eq!(c.is_address_whitelisted(&who, &asset), expected);
        assert_eq!(c.is_approved(&who, &asset), expected);
    };
    check(false);
    c.set_approval(&who, &asset, &1100);
    e.ledger().set_timestamp(1099);
    check(true);
    e.ledger().set_timestamp(1100);
    check(false);
    c.set_approval(&who, &asset, &1200);
    check(true);
    c.revoke(&who, &asset);
    check(false);
}
// 같은 참여자의 서로 다른 SAC 승인과 같은 SAC의 서로 다른 참여자 승인은 독립적임
#[test]
fn whitelist_is_scoped_to_participant_and_sac() {
    let (e, _, who, asset, id) = setup();
    let other = Address::generate(&e);
    let second = e
        .register_stellar_asset_contract_v2(Address::generate(&e))
        .address();
    let c = PermissionAdapterClient::new(&e, &id);
    c.set_approval(&who, &asset, &1100);
    assert!(!c.is_address_whitelisted(&other, &asset));
    assert!(!c.is_address_whitelisted(&who, &second));
    assert!(!c.is_address_whitelisted(&who, &id));
    c.set_approval(&who, &second, &1200);
    c.set_approval(&other, &asset, &1200);
    c.revoke(&who, &asset);
    e.mock_auths(&[]);
    assert!(!c.is_address_whitelisted(&who, &asset));
    assert!(c.is_address_whitelisted(&who, &second));
    assert!(c.is_address_whitelisted(&other, &asset));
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
    assert!(c.is_address_whitelisted(&who, &asset));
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
