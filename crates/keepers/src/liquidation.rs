use super::{amount, Keeper, Ledger, Limits, Result};
use serde_json::{json, Value};

impl Keeper {
    pub(super) fn liquidate(
        &self,
        ledger: &mut impl Ledger,
        m: &str,
        l: &Limits,
        execute: bool,
    ) -> Result<Value> {
        let holder = ledger.invoke(m, "borrower", json!({}), false)?;
        if holder.is_null() {
            return Ok(json!({"status":"no_position"}));
        }
        if holder != l.holder {
            return Err("차입자 불일치".into());
        }
        let pos = ledger.invoke(m, "position", json!({"holder":holder}), false)?;
        if pos.is_null() || amount(&pos["due"])? == 0 {
            return Ok(json!({"status":"no_position"}));
        }
        let request = json!({"holder":holder,"liquidator":self.policy.account,"recipient":l.recipient,
            "max_cash":l.max_cash,"max_shares":l.max_shares,"min_seized":l.min_seized});
        let args = json!({"market":m,"request":request});
        // 시각과 가격, 대여자 우선 기간은 원장의 Router가 판정함. 조회 실패 시 제출하지 않음.
        let quote = match ledger.invoke(&self.router, "preview_liquidation", args.clone(), false) {
            Ok(q) => q,
            Err(e) if e == "NotLiquidatable" || e == "Priority" => {
                return Ok(json!({"status":"waiting","reason":e}))
            }
            Err(e) => return Err(e),
        };
        let due = amount(&quote["due"])?;
        let cash = amount(&quote["cash"])?;
        let shares = amount(&quote["shares_burned"])?;
        let seized = amount(&quote["seized"])?;
        let share_payment = amount(&quote["share_payment"])?;
        let trigger = match &quote["trigger"] {
            Value::Array(v) if v.len() == 1 => v[0].as_str(),
            tag => tag.as_str(),
        };
        if !matches!(trigger, Some("Margin" | "Maturity"))
            || due != amount(&pos["due"])?
            || cash
                .checked_add(amount(&quote["lower_cash"])?)
                .and_then(|v| v.checked_add(share_payment))
                != Some(due)
            || cash > amount(&request["max_cash"])?
            || shares > amount(&request["max_shares"])?
            || seized < amount(&request["min_seized"])?
        {
            return Err("견적의 채무·납부액·수령량을 확인할 수 없음".into());
        }
        if !execute {
            return Ok(json!({"status":"ready","quote":quote}));
        }
        // 시뮬레이션보다 더 지불하거나 덜 받는 거래까지 서명하지 않음.
        let mut signed = args;
        signed["request"]["max_cash"] = json!(cash.to_string());
        signed["request"]["max_shares"] = json!(shares.to_string());
        signed["request"]["min_seized"] = json!(seized.to_string());
        let receipt = ledger.invoke(&self.router, "liquidate", signed, true)?;
        if amount(&receipt["due"])? == 0
            || amount(&receipt["cash"])? > cash
            || amount(&receipt["shares_burned"])? > shares
            || amount(&receipt["seized"])? < seized
        {
            return Err("청산 결과 확인 필요".into());
        }
        Ok(json!({"status":"liquidated","receipt":receipt}))
    }
}
