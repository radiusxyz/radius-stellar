//! Keeper가 읽은 값과 실제 WASM의 상태를 대조함. 계약 호출은 SDK, CLI 응답 형식 변환만 대역임.
use super::*;
use radius_keepers::{Job, Keeper, Ledger as KeeperLedger, Result as KeeperResult};
use radius_repo_types::{Error, LiquidationRequest, Trigger};
use serde_json::{json, Value};
use std::string::{String, ToString};

fn id(a: &Address) -> String {
    a.to_string().to_string()
}

struct Wasm<'a> {
    f: &'a F,
    market: Address,
    vault: Address,
    writes: usize,
    revoke_before_send: bool,
}

impl<'a> Wasm<'a> {
    fn new(f: &'a F) -> Self {
        Self {
            f,
            market: f.m.clone(),
            vault: f.lv.clone(),
            writes: 0,
            revoke_before_send: false,
        }
    }
    fn keeper(&self, actor: &Address, cash: &str, shares: &str, min: &str) -> Keeper {
        let f = self.f;
        let state = json!({"network":"local","ready":true,"version":2,
            "networkId":"baefd734b8d3e48472cff83912375fedbc7573701912fe308af730180f97d74a",
            "contracts":{"market_factory":id(&f.factory),"repo_router":id(&f.router)}});
        let policy = json!({"source":"keeper","account":id(actor),"markets":[{
            "market":id(&self.market),"fees":true,"liquidation":{"holder":id(&f.a),
            "recipient":id(actor),"max_cash":cash,"max_shares":shares,"min_seized":min}}]});
        Keeper::new(&state, serde_json::from_value(policy).unwrap()).unwrap()
    }
}

impl KeeperLedger for Wasm<'_> {
    fn invoke(
        &mut self,
        contract: &str,
        method: &str,
        args: Value,
        submit: bool,
    ) -> KeeperResult<Value> {
        let f = self.f;
        let e = &f.e;
        let m = radius_repo_market::RepoMarketClient::new(e, &self.market);
        let r = RepoRouterClient::new(e, &f.router);
        let addr = |k: &str| Address::from_str(e, args[k].as_str().unwrap());
        assert_eq!(submit, matches!(method, "liquidate" | "collect_fees"));
        if submit {
            self.writes += 1
        }
        let value = match method {
            "market_info" => {
                assert_eq!(contract, id(&f.factory));
                let info = MarketFactoryClient::new(e, &f.factory)
                    .market_info(&addr("market"))
                    .unwrap();
                json!({"cash":id(&info.cash),"lending_vault":id(&info.lending_vault)})
            }
            "config" => {
                assert_eq!(contract, id(&self.market));
                let c = m.config();
                json!({"market_factory":id(&c.market_factory),"router":id(&c.router),
                    "lending_vault":id(&c.lending_vault),"params":{"asset":id(&c.params.asset)},
                    "protocol_policy":{"fee_recipient":c.protocol_policy.fee_recipient.as_ref().map(id)}})
            }
            "deferred_fees" => {
                assert_eq!(contract, id(&self.vault));
                json!(
                    radius_lending_vault::LendingVaultClient::new(e, &self.vault)
                        .deferred_fees()
                        .to_string()
                )
            }
            "authorized" => {
                assert_eq!(contract, id(&f.cash));
                json!(token::StellarAssetClient::new(e, &f.cash).authorized(&addr("id")))
            }
            "collect_fees" => {
                assert_eq!(contract, id(&self.market));
                json!(m.collect_fees().to_string())
            }
            "borrower" => json!(m.borrower().as_ref().map(id)),
            "position" => json!(m
                .position(&addr("holder"))
                .map(|p| json!({"due":p.due.to_string()}))),
            "liquidate" | "preview_liquidation" => {
                assert_eq!(contract, id(&f.router));
                let req = &args["request"];
                let who = |k: &str| Address::from_str(e, req[k].as_str().unwrap());
                let units = |k: &str| req[k].as_str().unwrap().parse::<i128>().unwrap();
                let request = LiquidationRequest {
                    holder: who("holder"),
                    liquidator: who("liquidator"),
                    recipient: who("recipient"),
                    max_cash: units("max_cash"),
                    max_shares: units("max_shares"),
                    min_seized: units("min_seized"),
                };
                let res = if submit {
                    if self.revoke_before_send {
                        token::StellarAssetClient::new(e, &f.coll)
                            .set_authorized(&request.recipient, &false);
                    }
                    r.try_liquidate(&addr("market"), &request)
                } else {
                    r.try_preview_liquidation(&addr("market"), &request)
                };
                let q = match res {
                    Ok(Ok(q)) => q,
                    Err(Ok(err)) if err == Error::Priority.into() => return Err("Priority".into()),
                    Err(Ok(err)) if err == Error::NotLiquidatable.into() => {
                        return Err("NotLiquidatable".into())
                    }
                    _ => return Err("Router rejected".into()),
                };
                json!({"trigger":match q.trigger{Trigger::Margin=>"Margin",Trigger::Maturity=>"Maturity"},
                    "due":q.due.to_string(),"cash":q.cash.to_string(),"seized":q.seized.to_string(),
                    "shares_burned":q.shares_burned.to_string(),"share_payment":q.share_payment.to_string(),
                    "lower_cash":q.lower_cash.to_string()})
            }
            _ => panic!("unexpected call"),
        };
        Ok(value)
    }
}

// 수령 거부 중에는 제출하지 않고 복원 뒤 한 번만 보류 수수료를 정산함.
#[test]
fn fee_keeper_waits_for_sac_restoration_and_collects_once() {
    let f = F::wasm();
    let mut host = Wasm::new(&f);
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&1000, &Some(f.third.clone()));
    let terms = f.market().config().params;
    (host.market, host.vault) = f.create(&terms);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &host.market);
    let v = radius_lending_vault::LendingVaultClient::new(&f.e, &host.vault);
    let keeper = host.keeper(&f.b, "9090", "0", "1");
    v.deposit(&20000, &f.b, &f.b, &f.b);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &host.market,
        &10000,
        &10000,
        &9000,
        &terms.maturity,
    );
    f.e.ledger().set_timestamp(terms.maturity);
    let sac = token::StellarAssetClient::new(&f.e, &f.cash);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.third);
    sac.set_authorized(&f.third, &false);
    m.repay(&f.a, &f.a);
    assert_eq!(
        keeper.scan(&mut host, Job::Fee, true)[0]["status"],
        "frozen"
    );
    assert_eq!(v.deferred_fees(), 9);
    assert_eq!(v.available_cash(), 20081);
    assert_eq!(
        CollateralClient::new(&f.e, &f.cv).allocation(&host.market),
        0
    );
    sac.set_authorized(&f.third, &true);
    assert_eq!(
        keeper.scan(&mut host, Job::Fee, false)[0]["status"],
        "ready"
    );
    assert_eq!(host.writes, 0);
    assert_eq!(keeper.scan(&mut host, Job::Fee, true)[0]["paid"], "9");
    assert_eq!(
        keeper.scan(&mut host, Job::Fee, true)[0]["status"],
        "no_fees"
    );
    assert_eq!(host.writes, 1);
    assert_eq!(v.deferred_fees(), 0);
    assert_eq!(cash.balance(&f.third), before + 9);
    assert_eq!(v.available_cash(), 20081);
}

// 유예·우선 기간이 끝날 때까지 제3자가 기다리고, 조회 전용 검증 후 한 번만 현금을 납입함.
#[test]
fn liquidation_keeper_observes_both_deadlines_and_never_replays() {
    let f = F::wasm();
    let mut host = Wasm::new(&f);
    f.open();
    let k = host.keeper(&f.third, "10000", "0", "9000");
    let m = f.market();
    f.e.ledger().set_timestamp(m.liquidation_opens_at() - 1);
    assert_eq!(
        k.scan(&mut host, Job::Liquidation, true)[0]["reason"],
        "NotLiquidatable"
    );
    f.e.ledger().set_timestamp(m.liquidation_opens_at());
    assert_eq!(
        k.scan(&mut host, Job::Liquidation, true)[0]["reason"],
        "Priority"
    );
    f.e.ledger().set_timestamp(m.public_liquidation_opens_at());
    let preview = k.scan(&mut host, Job::Liquidation, false);
    assert_eq!(preview[0]["quote"]["trigger"], "Maturity");
    assert_eq!(host.writes, 0);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.third);
    let result = k.scan(&mut host, Job::Liquidation, true);
    assert_eq!(result[0]["receipt"], preview[0]["quote"]);
    assert_eq!(cash.balance(&f.third), before - 9090);
    assert_eq!(
        k.scan(&mut host, Job::Liquidation, true)[0]["status"],
        "no_position"
    );
    assert_eq!(host.writes, 1);
}

// 담보 부족 상태에서도 납부 한도·최소 수령량을 넘어서는 호출은 거절하고 지분과 현금을 함께 정산함.
#[test]
fn liquidation_keeper_obeys_limits_and_uses_shares_on_margin() {
    let f = F::wasm();
    let mut host = Wasm::new(&f);
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1000);
    for (cash, min) in [("9089", "0"), ("9090", "9001")] {
        let k = host.keeper(&f.b, cash, "0", min);
        assert_eq!(
            k.scan(&mut host, Job::Liquidation, true)[0]["status"],
            "error"
        );
    }
    assert_eq!(host.writes, 0);
    let k = host.keeper(&f.b, "8090", "1000000000", "9000");
    let result = k.scan(&mut host, Job::Liquidation, true);
    assert_eq!(result[0]["receipt"]["trigger"], "Margin");
    assert_eq!(result[0]["receipt"]["share_payment"], "1000");
    assert_eq!(result[0]["receipt"]["cash"], "8090");
    assert_eq!(result[0]["receipt"]["seized"], "9000");
    assert!(f.market().position(&f.a).is_none());
}

// 견적 직후 수령자 승인이 철회되면 실행 실패와 잔액 보존을 확인함.
#[test]
fn liquidation_keeper_reports_revocation_after_quote() {
    let f = F::wasm();
    let mut host = Wasm::new(&f);
    f.open();
    f.e.ledger()
        .set_timestamp(f.market().public_liquidation_opens_at());
    let k = host.keeper(&f.third, "9090", "0", "9000");
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.third);
    host.revoke_before_send = true;
    assert_eq!(
        k.scan(&mut host, Job::Liquidation, true)[0]["status"],
        "error"
    );
    assert_eq!(host.writes, 1);
    assert_eq!(cash.balance(&f.third), before);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
}

// 동일한 만기 장부를 두 번 정산함. 두 번째는 SDK 호스트에서 모든 TTL을 지난 뒤
// 첫 접근으로 영속 항목을 복원함. 실제 Testnet 복원 거래 증거는 별도 문서에 기록함
#[test]
fn archived_maturity_and_deferred_fee_match_live_redemption() {
    fn settle(expire: bool) -> [i128; 8] {
        let f = F::wasm();
        let e = &f.e;
        radius_protocol_config::ProtocolConfigClient::new(e, &f.protocol_config)
            .set_fee(&1000, &Some(f.third.clone()));
        let terms = f.market().config().params;
        let (market, lv) = f.create(&terms);
        let m = radius_repo_market::RepoMarketClient::new(e, &market);
        let v = radius_lending_vault::LendingVaultClient::new(e, &lv);
        let router = RepoRouterClient::new(e, &f.router);
        let cv = CollateralClient::new(e, &f.cv);
        let cash = token::Client::new(e, &f.cash);
        let sac = token::StellarAssetClient::new(e, &f.cash);
        let shares = v.deposit(&20000, &f.b, &f.b, &f.b);
        assert_eq!((v.decimals(), shares), (13, 20000 * SHARE_SCALE));
        router.open(&f.a, &market, &10000, &10000, &9000, &terms.maturity);
        // 외부에서 직접 보낸 현금은 복원 후에도 환매 재원에 포함되지 않아야 함
        cash.transfer(&f.a, &lv, &7);
        sac.set_authorized(&f.third, &false);
        e.ledger().set_timestamp(terms.maturity);
        let idle = || {
            let snapshot = e.to_ledger_snapshot();
            let last = snapshot
                .ledger_entries
                .iter()
                .filter_map(|(_, (_, ttl))| *ttl)
                .max()
                .unwrap();
            assert!(last >= e.ledger().sequence());
            e.ledger().set_sequence_number(last + 1);
            e.ledger().set_timestamp(e.ledger().timestamp() + 180 * DAY);
            e.cost_estimate().budget().reset_unlimited();
        };
        let books = || {
            [
                m.position(&f.a).unwrap().due,
                v.outstanding(),
                v.position_due(&f.a),
                v.available_cash(),
                cash.balance(&lv),
                v.accruedFees(),
                v.balance(&f.b),
                v.total_supply(),
                cv.allocation(&market),
                v.preview_redeem(&shares),
            ]
        };
        let before = books();
        if expire {
            idle();
        }
        assert_eq!(books(), before);
        assert_eq!(
            (before[0], before[3], before[4], before[5], before[8]),
            (9090, 11000, 11007, 9, 10000)
        );
        assert_eq!(m.repay(&f.a, &f.a), 9090);
        assert_eq!((v.outstanding(), cv.allocation(&market)), (0, 0));
        let pending = || {
            [
                v.deferred_fees(),
                v.available_cash(),
                cash.balance(&lv),
                v.balance(&f.b),
                v.preview_redeem(&shares),
            ]
        };
        let deferred = pending();
        if expire {
            idle();
        }
        assert_eq!(pending(), deferred);
        assert_eq!((deferred[0], deferred[1], deferred[2]), (9, 20081, 20097));
        router.withdraw(&f.a, &market, &10000);
        sac.set_authorized(&f.third, &true);
        assert_eq!(m.collect_fees(), 9);
        assert_eq!(m.collect_fees(), 0);
        let paid = v.redeem(&shares, &f.b, &f.b, &f.b);
        assert_eq!(paid, deferred[4]);
        assert_eq!((v.total_supply(), v.deferred_fees()), (0, 0));
        [
            paid,
            cash.balance(&lv),
            cash.balance(&f.a),
            cash.balance(&f.b),
            cash.balance(&f.third),
            token::Client::new(e, &f.coll).balance(&f.a),
            v.available_cash(),
            v.outstanding(),
        ]
    }
    assert_eq!(settle(false), settle(true));
}
