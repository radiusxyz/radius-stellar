//! 수수료·청산 마켓 정책과 실행 판단. 저장소 유지보수는 같은 실행 파일에서 별도 설정을 사용함
mod fee;
mod liquidation;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use stellar_strkey::Strkey;

pub type Result<T> = std::result::Result<T, String>;
pub const PASSPHRASE: &str = "Standalone Network ; February 2017";
const LOCAL_ID: &str = "baefd734b8d3e48472cff83912375fedbc7573701912fe308af730180f97d74a";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    Fee,
    Liquidation,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub source: String,
    pub account: String,
    markets: Vec<Target>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    market: String,
    fees: bool,
    liquidation: Option<Limits>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    holder: String,
    recipient: String,
    max_cash: String,
    max_shares: String,
    min_seized: String,
}

pub struct Keeper {
    factory: String,
    router: String,
    policy: Policy,
}

// 조회·제출의 구분을 호출마다 명시함. 실제 실행과 로컬 WASM 테스트에서 같은 판단 코드를 사용함.
pub trait Ledger {
    fn invoke(&mut self, id: &str, method: &str, args: Value, submit: bool) -> Result<Value>;
}

fn address(value: &str, contract: bool) -> Result<()> {
    match value.parse::<Strkey>() {
        Ok(Strkey::Contract(_)) if contract => Ok(()),
        Ok(Strkey::PublicKeyEd25519(_)) if !contract => Ok(()),
        _ => Err("잘못된 Stellar 주소 유형 또는 체크섬".into()),
    }
}

fn amount(v: &Value) -> Result<i128> {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return Err("금액 누락".into()),
    };
    s.parse::<i128>()
        .ok()
        .filter(|a| *a >= 0 && a.to_string() == s)
        .ok_or_else(|| "음수가 아닌 정수 최소 단위가 필요함".into())
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().ok_or_else(|| format!("{key} 누락"))
}

pub fn validate_alias(alias: &str) -> Result<()> {
    if alias.is_empty()
        || alias.len() > 50
        || alias.starts_with('-')
        || !alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err("source에는 Stellar CLI 키 별칭만 지정함".into());
    }
    Ok(())
}

impl Keeper {
    pub fn new(state: &Value, policy: Policy) -> Result<Self> {
        if state["network"] != "local"
            || state["networkId"] != LOCAL_ID
            || state["ready"] != true
            || state["version"] != 2
        {
            return Err("배포 완료된 Standalone v2 state.json만 지원함".into());
        }
        let factory = field(&state["contracts"], "market_factory")?.to_owned();
        let router = field(&state["contracts"], "repo_router")?.to_owned();
        address(&factory, true)?;
        address(&router, true)?;
        address(&policy.account, policy.account.starts_with('C'))?;
        validate_alias(&policy.source)?;
        let mut seen = HashSet::new();
        if policy.markets.is_empty() {
            return Err("마켓 목록이 비어 있음".into());
        }
        for target in &policy.markets {
            address(&target.market, true)?;
            if !seen.insert(&target.market) {
                return Err("중복 마켓".into());
            }
            if let Some(l) = &target.liquidation {
                for id in [&l.holder, &l.recipient] {
                    address(id, id.starts_with('C'))?;
                }
                if l.holder == policy.account {
                    return Err("자기 청산 금지".into());
                }
                for s in [&l.max_cash, &l.max_shares, &l.min_seized] {
                    amount(&json!(s))?;
                }
            }
        }
        Ok(Self {
            factory,
            router,
            policy,
        })
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    pub fn scan(&self, ledger: &mut impl Ledger, job: Job, execute: bool) -> Vec<Value> {
        self.policy
            .markets
            .iter()
            .filter(|t| match job {
                Job::Fee => t.fees,
                Job::Liquidation => t.liquidation.is_some(),
            })
            .map(|t| {
                let mut row = self
                    .inspect(ledger, t, job, execute)
                    .unwrap_or_else(|e| json!({"status":"error","reason":e}));
                row["market"] = json!(t.market);
                row
            })
            .collect()
    }

    fn inspect(
        &self,
        ledger: &mut impl Ledger,
        t: &Target,
        job: Job,
        execute: bool,
    ) -> Result<Value> {
        let m = &t.market;
        let info = ledger.invoke(&self.factory, "market_info", json!({"market":m}), false)?;
        if info.is_null() {
            return Err("미등록 마켓".into());
        }
        let cfg = ledger.invoke(m, "config", json!({}), false)?;
        let lv = field(&info, "lending_vault")?;
        let cash = field(&info, "cash")?;
        address(lv, true)?;
        address(cash, true)?;
        if cfg["market_factory"] != self.factory
            || cfg["router"] != self.router
            || cfg["lending_vault"] != lv
            || cfg["params"]["asset"] != cash
        {
            return Err("등록 정보와 마켓 설정 불일치".into());
        }
        match job {
            Job::Fee => fee::collect(ledger, m, lv, cash, &cfg, execute),
            Job::Liquidation => self.liquidate(
                ledger,
                m,
                t.liquidation.as_ref().ok_or("청산 정책 누락")?,
                execute,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stellar_strkey::{ed25519::PublicKey, Contract};

    fn contract(n: u8) -> String {
        Contract([n; 32]).to_string().as_str().to_owned()
    }
    fn config() -> (Value, Value) {
        let account = PublicKey([1; 32]).to_string().as_str().to_owned();
        (
            json!({"network":"local","networkId":LOCAL_ID,"version":2,"ready":true,
            "contracts":{"market_factory":contract(1),"repo_router":contract(2)}}),
            json!({"account":account,"source":"keeper","markets":[{
               "market":contract(3),"fees":true,"liquidation":{"holder":contract(4),
               "recipient":account,"max_cash":"9000","max_shares":"0","min_seized":"9001"}
            }]}),
        )
    }

    #[test]
    fn reject_wrong_network_or_unready_deployment() {
        let (state, policy) = config();
        for (key, val) in [
            ("network", json!("testnet")),
            ("networkId", json!("wrong")),
            ("ready", json!(false)),
            ("version", json!(1)),
        ] {
            let mut invalid = state.clone();
            invalid[key] = val;
            assert!(
                Keeper::new(&invalid, serde_json::from_value(policy.clone()).unwrap()).is_err()
            );
        }
    }
    #[test]
    fn reject_duplicate_markets_self_liquidation_and_ambiguous_units() {
        let (state, policy) = config();
        let check = |p| Keeper::new(&state, serde_json::from_value(p).unwrap()).is_err();
        let mut dup = policy.clone();
        dup["markets"]
            .as_array_mut()
            .unwrap()
            .push(policy["markets"][0].clone());
        assert!(check(dup));
        let mut own = policy.clone();
        own["markets"][0]["liquidation"]["holder"] = policy["account"].clone();
        assert!(check(own));
        for bad in [
            "-1",
            "1.0",
            "1e7",
            "01",
            "170141183460469231731687303715884105728",
        ] {
            let mut invalid = policy.clone();
            invalid["markets"][0]["liquidation"]["max_cash"] = json!(bad);
            assert!(check(invalid));
        }
        assert_eq!(amount(&json!(i128::MAX.to_string())), Ok(i128::MAX));
    }

    struct Fixture {
        bad_quote: bool,
    }
    impl Ledger for Fixture {
        fn invoke(&mut self, _: &str, method: &str, args: Value, submit: bool) -> Result<Value> {
            assert!(!submit, "unverified submission");
            match method {
                "market_info" if args["market"] == contract(9) => Err("RPC unavailable".into()),
                "market_info" => Ok(json!({"lending_vault":contract(6),"cash":contract(7)})),
                "config" => Ok(json!({"market_factory":contract(1),"router":contract(2),
                    "lending_vault":contract(6),"params":{"asset":contract(7)}})),
                "deferred_fees" => Ok(json!("0")),
                "borrower" => Ok(json!(contract(4))),
                "position" => Ok(json!({"due":"9000"})),
                "preview_liquidation" if self.bad_quote => {
                    Ok(json!({"trigger":"Margin","cash":"9000",
                    "due":"9000","shares_burned":"0","lower_cash":"1","share_payment":"0","seized":"9100"}))
                }
                "preview_liquidation" => Err("price missing".into()),
                _ => panic!("unexpected method {method}"),
            }
        }
    }

    #[test]
    fn malformed_or_unavailable_quote_never_submits() {
        let (state, policy) = config();
        let k = Keeper::new(&state, serde_json::from_value(policy).unwrap()).unwrap();
        for bad_quote in [true, false] {
            let rows = k.scan(&mut Fixture { bad_quote }, Job::Liquidation, true);
            assert_eq!(rows[0]["status"], "error");
        }
    }

    #[test]
    fn isolated_errors_and_per_market_opt_in() {
        let (state, mut policy) = config();
        let markets = policy["markets"].as_array_mut().unwrap();
        markets.insert(0, json!({"market":contract(9),"fees":true}));
        let k = Keeper::new(&state, serde_json::from_value(policy).unwrap()).unwrap();
        let mut rpc = Fixture { bad_quote: false };
        let rows = k.scan(&mut rpc, Job::Fee, true);
        assert_eq!(rows[0]["status"], "error");
        assert_eq!(rows[1]["status"], "no_fees");
        assert_eq!(k.scan(&mut rpc, Job::Liquidation, false).len(), 1);
    }
}
