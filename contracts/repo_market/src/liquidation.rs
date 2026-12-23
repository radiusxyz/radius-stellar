// 미리보기에서는 지급과 담보 이전 없이 최신 원장으로 한도와 자격을 대조함
use super::*;

pub(super) fn quote(e: &Env, c: &MarketConfig, r: &LiquidationRequest) -> LiquidationQuote {
    require(
        e,
        r.max_cash >= 0 && r.max_shares >= 0 && r.min_seized >= 0,
        Error::InvalidAmount,
    );
    require(e, r.holder != r.liquidator, Error::Ineligible);
    let p = read(e, &r.holder)
        .filter(|p| p.due > 0)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoDebt));
    let cv = vault(e, c, &r.holder);
    require(
        e,
        cv != r.recipient && r.recipient != c.lending_vault,
        Error::InvalidRecipient,
    );
    let amount = CollateralClient::new(e, &cv).allocation(&e.current_contract_address());
    let t = &c.params;
    let registry = RegistryClient::new(e, &c.registry);
    let lv = LendingClient::new(e, &c.lending_vault);
    require(
        e,
        lv.market() == e.current_contract_address()
            && lv.outstanding() == p.due
            && lv.position_due(&r.holder) == p.due,
        Error::MissingState,
    );
    let past = e.ledger().timestamp() >= t.liquidation_opens_at().unwrap();
    let mut lower_cash = 0;
    let mut lower_shares = 0;
    if let Some(lower) = &t.collateral_market {
        let l = LendingClient::new(e, &t.collateral);
        require(
            e,
            l.market() == *lower && l.query_asset() == t.asset,
            Error::InvalidConfig,
        );
        lower_cash = l
            .available_cash()
            .min(l.convert_to_assets(&amount))
            .min(p.due);
        lower_shares = l.preview_withdraw(&lower_cash);
        require(e, lower_shares <= amount, Error::InvalidAmount);
    }
    let rest = p.due - lower_cash;
    // 유예가 끝났고 하위 현금만으로 전액 정산되면 가격이나 할인율이 필요 없음
    let (trigger, seized) = if past && rest == 0 {
        (Trigger::Maturity, 0)
    } else if amount == 0 {
        (Trigger::Margin, 0)
    } else {
        let value = valuation::valuation(e, c, amount);
        let trigger = if value.compare(e, p.due, t.liquidation_ltv).is_gt() {
            Trigger::Margin
        } else {
            require(e, past, Error::NotLiquidatable);
            Trigger::Maturity
        };
        (
            trigger,
            value.seizure(
                e,
                amount - lower_shares,
                rest,
                t.liquidation_discount_bps,
                lower_cash,
                lower_shares,
            ),
        )
    };
    if trigger == Trigger::Maturity
        && e.ledger().timestamp() < t.public_liquidation_opens_at().unwrap()
    {
        require(e, r.liquidator == t.lender, Error::Priority);
    }
    require(
        e,
        registry.is_lender_eligible(&r.liquidator, &t.asset)
            && registry.is_lender_eligible(&c.lending_vault, &t.asset),
        Error::Ineligible,
    );
    if seized > 0 {
        require(
            e,
            FactoryClient::new(e, &c.market_factory).can_receive(&t.collateral, &r.recipient),
            Error::InvalidRecipient,
        );
        if t.collateral_market.is_none() {
            require_vault_authorized(e, &c.registry, &cv, &t.collateral);
        }
    }
    let (shares_burned, share_payment) =
        lv.preview_liquidation_payment(&r.liquidator, &rest, &r.max_shares);
    let cash = rest - share_payment;
    require(
        e,
        cash >= 0 && cash <= r.max_cash && seized >= r.min_seized,
        Error::InvalidAmount,
    );
    let fee = mul_div(
        e,
        p.due - p.principal,
        c.protocol_policy.fee_bps as i128,
        10000,
        false,
    );
    LiquidationQuote {
        trigger,
        due: p.due,
        lower_cash,
        lower_shares,
        shares_burned,
        share_payment,
        cash,
        seized,
        fee,
    }
}
