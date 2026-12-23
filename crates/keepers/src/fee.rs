use super::{amount, field, Ledger, Result};
use serde_json::{json, Value};

pub(super) fn collect(
    ledger: &mut impl Ledger,
    m: &str,
    lv: &str,
    cash: &str,
    cfg: &Value,
    execute: bool,
) -> Result<Value> {
    let pending = amount(&ledger.invoke(lv, "deferred_fees", json!({}), false)?)?;
    if pending == 0 {
        return Ok(json!({"status":"no_fees"}));
    }
    let recipient = field(&cfg["protocol_policy"], "fee_recipient")?;
    let approved = ledger.invoke(cash, "authorized", json!({"id":recipient}), false)?;
    let mut row = json!({"recipient":recipient,"pending":pending.to_string()});
    row["status"] = match approved.as_bool().ok_or("SAC 승인 조회 실패")? {
        false => json!("frozen"),
        true if !execute => json!("ready"),
        true => {
            let paid = amount(&ledger.invoke(m, "collect_fees", json!({}), true)?)?;
            row["paid"] = json!(paid.to_string());
            if paid == 0 {
                json!("no_fees")
            } else {
                json!("collected")
            }
        }
    };
    Ok(row)
}
