use super::*;
use crate::storage::config::encode;
use stellar_xdr::{
    ContractDataDurability, ContractDataEntry, ContractId, Hash, Int128Parts, ScAddress,
    ScContractInstance, ScMapEntry,
};

fn addr(n: u8) -> ScVal {
    ScVal::Address(ScAddress::Contract(ContractId(Hash([n; 32]))))
}
fn name(n: u8) -> String {
    id(&addr(n)).unwrap()
}
fn map(fields: &[(&str, ScVal)], instance: bool) -> ScVal {
    let items: Vec<_> = fields
        .iter()
        .map(|(s, v)| ScMapEntry {
            key: if instance {
                key(s, &[]).unwrap()
            } else {
                symbol(s).unwrap()
            },
            val: v.clone(),
        })
        .collect();
    let values = Some(ScMap(items.try_into().unwrap()));
    if instance {
        ScVal::ContractInstance(ScContractInstance {
            executable: ContractExecutable::Wasm(Hash([42; 32])),
            storage: values,
        })
    } else {
        ScVal::Map(values)
    }
}
#[derive(Default)]
struct Fixture {
    rows: HashMap<String, String>,
    events: Vec<Value>,
}
impl Reader for Fixture {
    fn call(&self, method: &str, args: Value) -> Result<Value> {
        match method {
            "getLatestLedger" => Ok(json!({"sequence":80})),
            "getLedgerEntries" => {
                let mut result = vec![];
                for k in args["keys"].as_array().unwrap().iter().rev() {
                    if let Some(raw) = self.rows.get(k.as_str().unwrap()) {
                        result.push(json!({"key":k,"xdr":raw,"liveUntilLedgerSeq":900}));
                    }
                }
                Ok(json!({"entries":result,"latestLedger":80}))
            }
            "getEvents" => Ok(json!({"events":self.events,"latestLedger":80})),
            _ => panic!("조회만 허용함"),
        }
    }
}

impl Fixture {
    fn put(&mut self, n: u8, k: ScVal, v: ScVal) {
        let row = LedgerEntryData::ContractData(ContractDataEntry {
            contract: contract(&name(n)).unwrap(),
            key: k.clone(),
            val: v,
            durability: ContractDataDurability::Persistent,
            ..Default::default()
        });
        self.rows.insert(
            Target::data(&name(n), k).unwrap().key,
            encode(&row).unwrap(),
        );
    }
    fn instance(&mut self, n: u8, fields: &[(&str, ScVal)]) {
        self.put(n, ScVal::LedgerKeyContractInstance, map(fields, true));
    }
    fn set_debt(&mut self, lo: u64) {
        self.put(
            8,
            key("Debt", &[]).unwrap(),
            ScVal::I128(Int128Parts { hi: 0, lo }),
        );
    }
}

fn setup() -> (Fixture, Discovery) {
    let mut r = Fixture::default();
    let d = Discovery {
        market_registry: name(1),
        market_factory: name(2),
        vault_factory: name(3),
        from_ledger: 50,
        max_markets: 2,
        max_targets: 100,
    };
    r.instance(1, &[("Count", ScVal::U32(1))]);
    r.instance(
        2,
        &[
            ("MarketRegistry", addr(1)),
            ("VaultFactory", addr(3)),
            ("Registry", addr(4)),
            ("ProtocolConfig", addr(6)),
        ],
    );
    r.instance(3, &[("MarketFactory", addr(2))]);
    r.instance(4, &[("PermissionAdapter", addr(5))]);
    r.instance(5, &[]);
    r.instance(6, &[]);
    r.put(1, key("Index", &[ScVal::U32(0)]).unwrap(), addr(7));
    r.put(
        1,
        key("Market", &[addr(7)]).unwrap(),
        map(
            &[
                ("factory", addr(2)),
                ("info", map(&[("lending_vault", addr(8))], false)),
            ],
            false,
        ),
    );
    r.put(1, key("Share", &[addr(8)]).unwrap(), addr(7));
    let params = map(
        &[
            ("lender", addr(9)),
            ("designated_borrower", ScVal::Void),
            ("collateral", addr(11)),
        ],
        false,
    );
    let cfg = map(
        &[
            ("market_factory", addr(2)),
            ("vault_factory", addr(3)),
            ("lending_vault", addr(8)),
            ("depth", ScVal::U32(1)),
            ("params", params),
        ],
        false,
    );
    r.instance(7, &[("Config", cfg), ("FirstBorrower", addr(10))]);
    r.instance(8, &[("Market", addr(7)), ("Lender", addr(9))]);
    r.set_debt(1);
    r.put(3, key("Vault", &[addr(10), addr(11)]).unwrap(), addr(12));
    r.put(
        3,
        key("Identity", &[addr(12)]).unwrap(),
        ScVal::Vec(Some(ScVec(vec![addr(10), addr(11)].try_into().unwrap()))),
    );
    r.instance(
        12,
        &[
            ("Owner", addr(10)),
            ("Asset", addr(11)),
            ("MarketFactory", addr(2)),
        ],
    );
    r.events.push(json!({"contractId":name(8),"ledger":60,"topic":[encode(&symbol("transfer").unwrap()).unwrap(),encode(&addr(9)).unwrap(),encode(&addr(13)).unwrap()]}));
    r.put(8, key("Balance", &[addr(13)]).unwrap(), ScVal::U32(1));
    (r, d)
}

#[test]
fn discovers_active_position_and_transferred_shares_then_reconciles_repayment() {
    let (mut r, d) = setup();
    let mut h = History::default();
    let mut targets = vec![];
    let first = discover(&r, &d, &mut h, &mut targets).unwrap();
    assert_eq!(first["open_positions"], 1);
    assert_eq!(first["collateral_vaults"], 1);
    assert_eq!(
        targets
            .iter()
            .filter(|t| t.label.ends_with(":code"))
            .count(),
        1
    );
    for tag in [
        "Position",
        "PrincipalTimesStart",
        "LastDraw",
        "HolderAccrual",
        "Accounting",
        "Balance",
    ] {
        assert!(
            targets
                .iter()
                .any(|t| t.label.split(':').nth(1) == Some(tag)),
            "{tag}"
        );
    }
    assert!(!targets
        .iter()
        .any(|t| t.label.contains("Allowance") || t.label.contains("DeferredFee")));
    let mut saved: History = serde_json::from_value(serde_json::to_value(h).unwrap()).unwrap();
    r.set_debt(0);
    targets.clear();
    let second = discover(&r, &d, &mut saved, &mut targets).unwrap();
    assert_eq!(second["start_ledger"], 80);
    assert_eq!(second["open_positions"], 0);
    assert!(!targets.iter().any(|t| t.label.contains("Position")));
    assert!(targets
        .iter()
        .any(|t| t.label == format!("{}:Balance:{}", name(8), name(13))));
}

#[test]
fn rejects_mismatched_reverse_mapping_and_excess_targets() {
    let (mut r, mut d) = setup();
    let mut h = History::default();
    d.max_targets = 1;
    assert!(discover(&r, &d, &mut h, &mut vec![]).is_err());
    assert_eq!(h.next, 0);
    d.max_targets = 100;
    r.put(1, key("Share", &[addr(8)]).unwrap(), addr(99));
    assert!(discover(&r, &d, &mut h, &mut vec![]).is_err());
    assert_eq!(h.next, 0);
}
#[test]
fn rejects_events_outside_requested_range() {
    let (mut r, d) = setup();
    r.events[0]["ledger"] = json!(80);
    assert!(discover(&r, &d, &mut History::default(), &mut vec![]).is_err());
}

#[test]
fn previously_seen_balance_missing_at_expiry_requires_review() {
    let (mut r, d) = setup();
    let mut h = History::default();
    discover(&r, &d, &mut h, &mut vec![]).unwrap();
    let balance = data(&name(8), "Balance", &[addr(13)]).unwrap();
    r.rows.remove(&balance.key);
    h.last_live.insert(balance.label.clone(), 80);
    let report = discover(&r, &d, &mut h, &mut vec![]).unwrap();
    assert_eq!(report["review_missing"], json!([balance.label]));
}

#[test]
fn approval_revocation_drops_candidate_and_forged_market_event_stops_discovery() {
    let (mut r, d) = setup();
    let mut h = History::default();
    for until in [500u64, 0] {
        let value = map(
            &[
                ("participant", addr(10)),
                ("asset", addr(11)),
                ("valid_until", ScVal::U64(until)),
            ],
            false,
        );
        let event = json!({"contractId":name(5),"topic":[encode(&symbol("approval_updated").unwrap()).unwrap()],"value":encode(&value).unwrap()});
        process_event(&mut h, &d, &event).unwrap();
        assert_eq!(h.approvals.is_empty(), until == 0);
    }
    let value = map(&[("market", addr(7)), ("lending_vault", addr(99))], false);
    r.events.push(json!({"contractId":name(2),"ledger":65,"topic":[encode(&symbol("market_created").unwrap()).unwrap()],"value":encode(&value).unwrap()}));
    assert!(discover(&r, &d, &mut h, &mut vec![]).is_err());
    assert_eq!(h.next, 0);
}

#[test]
fn keeps_active_code_before_first_use_and_old_market_history() {
    let (mut r, d) = setup();
    r.instance(
        8,
        &[
            ("Market", addr(7)),
            ("Lender", addr(9)),
            ("NavPolicy", map(&[("adapter", addr(22))], false)),
        ],
    );
    let mut nav = map(&[], true);
    if let ScVal::ContractInstance(ref mut i) = nav {
        i.executable = ContractExecutable::Wasm(Hash([88; 32]));
    }
    r.put(22, ScVal::LedgerKeyContractInstance, nav);
    let hash = |byte| ScVal::Bytes(vec![byte; 32].try_into().unwrap());
    let active = map(
        &[
            ("market_hash", hash(10)),
            ("vault_hash", hash(11)),
            ("version", ScVal::U32(2)),
        ],
        false,
    );
    r.instance(
        2,
        &[
            ("MarketRegistry", addr(1)),
            ("VaultFactory", addr(3)),
            ("Registry", addr(4)),
            ("ProtocolConfig", addr(6)),
            ("ActiveCode", active),
        ],
    );
    let mut targets = vec![];
    discover(&r, &d, &mut History::default(), &mut targets).unwrap();
    for expected in [
        Target::code(&name(22), Hash([88; 32])).unwrap(),
        Target::code(&name(2), Hash([10; 32])).unwrap(),
        Target::code(&name(2), Hash([11; 32])).unwrap(),
        data(&name(2), "DeployedCode", &[addr(7)]).unwrap(),
    ] {
        assert!(targets.iter().any(|t| t.key == expected.key));
    }
}
