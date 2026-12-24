use super::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

const CONTRACT: &str = "CAAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQC526";
const ASSET: &str = "CABAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAFNSZ";

fn settings() -> Value {
    json!({"rpc_url":"https://example.invalid","network_passphrase":"test","threshold":100,"extend_to":500,
        "contracts":[{"id":CONTRACT,"wasm_hash":"11".repeat(32),"lending_assets":[ASSET],
            "collateral_assets":[{"asset":ASSET,"depths":[1,2,3]}]}]})
}
fn config() -> Config {
    serde_json::from_value(settings()).unwrap()
}

struct Mock {
    ttl: RefCell<HashMap<String, Option<i64>>>,
    calls: RefCell<Vec<Action>>,
    fail_once: Cell<bool>,
    unchanged: bool,
}
impl Mock {
    fn new(initial: Option<i64>) -> Self {
        let targets = config().inventory().unwrap();
        Self {
            ttl: RefCell::new(targets.into_iter().map(|t| (t.key, initial)).collect()),
            calls: RefCell::new(vec![]),
            fail_once: Cell::new(false),
            unchanged: false,
        }
    }
    fn scan(&self, execute: bool) -> Value {
        let c = config();
        maintain(self, &c, &c.inventory().unwrap(), execute).unwrap()
    }
}
impl Backend for Mock {
    fn passphrase(&self) -> Result<String> {
        Ok("test".into())
    }
    fn remaining(&self, t: &Target) -> Result<Option<i64>> {
        Ok(self.ttl.borrow()[&t.key])
    }
    fn submit(&self, action: Action, t: &Target) -> Result<()> {
        self.calls.borrow_mut().push(action);
        if self.fail_once.replace(false) {
            return Err("잔액 부족".into());
        }
        if !self.unchanged {
            self.ttl.borrow_mut().insert(
                t.key.clone(),
                Some(if action == Action::Restore { 10 } else { 500 }),
            );
        }
        Ok(())
    }
}

#[test]
fn inventory_matches_javascript_xdr_and_deduplicates_keys() {
    let mut v = settings();
    let contracts = v["contracts"].as_array_mut().unwrap();
    contracts.push(contracts[0].clone());
    let c: Config = serde_json::from_value(v).unwrap();
    let targets = c.inventory().unwrap();
    assert_eq!(targets.len(), 7);
    // 교체 전 @stellar/stellar-sdk로 생성한 코드·인스턴스 LedgerKey 및 Ltv(asset, 2) ScVal
    assert_eq!(
        targets[0].key,
        "AAAABxERERERERERERERERERERERERERERERERERERERERER"
    );
    assert_eq!(
        targets[1].key,
        "AAAABgAAAAEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQAAABQAAAAB"
    );
    assert_eq!(targets[5].args[3],"AAAAEAAAAAEAAAADAAAADwAAAANMdHYAAAAAEgAAAAECAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgAAAAMAAAAC");
}
#[test]
fn missing_in_check_mode_never_submits() {
    let m = Mock::new(None);
    let report = m.scan(false);
    assert_eq!(report["ok"], false);
    assert!(report["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["status"] == "restore_required_or_missing"));
    assert!(m.calls.borrow().is_empty());
}
#[test]
fn healthy_entries_need_no_transaction() {
    let m = Mock::new(Some(101));
    assert_eq!(m.scan(true)["ok"], true);
    assert!(m.calls.borrow().is_empty());
}
#[test]
fn restore_before_extend_and_recheck_at_threshold() {
    for initial in [None, Some(50), Some(100)] {
        let m = Mock::new(initial);
        let report = m.scan(true);
        assert_eq!(report["ok"], true);
        assert_eq!(report["results"][0]["ttl"], 500);
        let expected = if initial.is_none() {
            vec![Action::Restore, Action::Extend]
        } else {
            vec![Action::Extend]
        };
        assert_eq!(*m.calls.borrow(), expected.repeat(7));
        assert_eq!(m.scan(false)["results"][0]["status"], "healthy");
    }
}
#[test]
fn failed_restore_does_not_block_other_entries() {
    let m = Mock::new(None);
    m.fail_once.set(true);
    let report = m.scan(true);
    assert_eq!(report["ok"], false);
    let results = report["results"].as_array().unwrap();
    assert_eq!(results[0]["status"], "failed");
    assert_eq!(
        results
            .iter()
            .filter(|r| r["status"] == "maintained")
            .count(),
        6
    );
}
#[test]
fn successful_cli_without_ttl_change_fails_verification() {
    let mut m = Mock::new(Some(50));
    m.unchanged = true;
    assert_eq!(m.scan(true)["ok"], false);
}
#[test]
fn reject_wrong_network_or_invalid_inventory_before_signing() {
    let m = Mock::new(Some(50));
    let mut c = config();
    c.network_passphrase = "other".into();
    assert!(maintain(&m, &c, &c.inventory().unwrap(), true).is_err());
    assert!(m.calls.borrow().is_empty());
    c.threshold = c.extend_to;
    assert!(c.inventory().is_err());
    for (key, val) in [
        ("id", json!("bad")),
        ("wasm_hash", json!("aaa")),
        ("keys_xdr", json!(["bad"])),
        ("collateral_assets", json!([{"asset":ASSET,"depths":[4]}])),
    ] {
        let mut v = settings();
        v["contracts"][0][key] = val;
        let c: Config = serde_json::from_value(v).unwrap();
        assert!(c.inventory().is_err());
    }
}
#[test]
fn malformed_response_is_not_a_missing_key() {
    for invalid in [
        json!({}),
        json!({"latestLedger":1}),
        json!({"latestLedger":1,"entries":[{"key":"a"}]}),
        json!({"latestLedger":1,"entries":[{"key":"other","liveUntilLedgerSeq":20}]}),
    ] {
        assert!(network::ttl(&invalid, "a").is_err());
    }
    assert_eq!(
        network::ttl(&json!({"latestLedger":2,"entries":[]}), "a"),
        Ok(None)
    );
    assert_eq!(
        network::ttl(
            &json!({"latestLedger":2,"entries":[{"key":"a","liveUntilLedgerSeq":42}]}),
            "a"
        ),
        Ok(Some(40))
    );
}
#[test]
fn lock_rejects_overlap_and_releases_after_scan() {
    let name = env::temp_dir().join(format!("keeper-test-{}", std::process::id()));
    let path = name.to_str().unwrap();
    let guard = Lock::acquire(path).unwrap();
    assert!(Lock::acquire(path).is_err());
    drop(guard);
    assert!(Lock::acquire(path).is_ok());
}

#[test]
fn nav_and_explicit_lltv_are_opt_in_policy_keys() {
    let mut v = settings();
    let p = &mut v["contracts"][0]["collateral_assets"][0];
    p["nav"] = json!(true);
    p["lltv_cap"] = json!(true);
    let c: Config = serde_json::from_value(v).unwrap();
    let targets = c.inventory().unwrap();
    assert_eq!(targets.len(), 9);
    for name in ["LltvCap", "Nav"] {
        let val = super::config::policy(name, ASSET, None).unwrap();
        assert!(targets
            .iter()
            .any(|t| t.key == Target::data(CONTRACT, val.clone()).unwrap().key));
    }
}
