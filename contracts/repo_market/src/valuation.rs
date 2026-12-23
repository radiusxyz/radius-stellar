// 가격이 최소 단위로 나누어떨어지지 않아도 한도 판정까지 나머지를 보존함
use super::*;
use core::cmp::Ordering;

pub(super) struct Value {
    unit: U256,
    scale: U256,
    numerator: U256,
    denominator: U256,
}
fn u(e: &Env, x: i128) -> U256 {
    require(e, x >= 0, Error::InvalidAmount);
    U256::from_u128(e, x as u128)
}
pub(super) fn valuation(e: &Env, c: &MarketConfig, amount: i128) -> Value {
    if amount == 0 {
        return Value {
            unit: u(e, 0),
            scale: u(e, 1),
            numerator: u(e, 0),
            denominator: u(e, 1),
        };
    }
    let (unit, scale, supply) = if let Some(lower) = &c.params.collateral_market {
        lower_value(e, c, lower)
    } else {
        let (n, d) = AdapterClient::new(e, &c.params.adapter)
            .base_ratio(&c.params.collateral, &c.params.asset);
        require(e, n > 0 && d > 0, Error::PriceUnavailable);
        (u(e, n), u(e, 1), u(e, d))
    };
    Value {
        numerator: product(e, &u(e, amount), &unit),
        denominator: product(e, &supply, &scale),
        unit,
        scale,
    }
}

fn product(e: &Env, a: &U256, b: &U256) -> U256 {
    a.checked_mul(b)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::Overflow))
}

// 마켓마다 단일 차입자와 한 종류의 현금을 사용함. 지분 환매 장부는 변경하지 않음
fn lower_value(e: &Env, c: &MarketConfig, lower: &Address) -> (U256, U256, U256) {
    let lv = LendingClient::new(e, &c.params.collateral);
    let record = FactoryClient::new(e, &c.market_factory)
        .market_info(lower)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::UnknownMarket));
    require(
        e,
        (2..=3).contains(&c.depth)
            && record.depth == c.depth - 1
            && record.lending_vault == c.params.collateral
            && record.cash == c.params.asset
            && record.maturity == c.params.maturity
            && lv.market() == *lower,
        Error::InvalidConfig,
    );
    let supply = lv.total_supply();
    if supply == 0 {
        return (u(e, 0), u(e, 1), u(e, 1));
    }
    let shares = u(e, add(e, supply, VIRTUAL_SHARES));
    let cash = lv.available_cash();
    let debt = lv.outstanding();
    if debt == 0 {
        return (u(e, add(e, cash, 1)), u(e, 1), shares);
    }
    let market = MarketClient::new(e, lower);
    let holder = market
        .borrower()
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::MissingState));
    let health = market.position_health(&holder);
    require(e, health.status.due == debt, Error::MissingState);
    let net = lv.total_assets() - cash;
    require(e, net >= 0, Error::InvalidAmount);
    if net <= health.status.collateral_value {
        return (u(e, add(e, add(e, cash, net), 1)), u(e, 1), shares);
    }
    // 회수 한도가 적용되는 경우에만 하위 담보의 소수 부분을 다음 단계로 넘김
    let scale = health.value_den;
    let value = product(e, &u(e, add(e, cash, 1)), &scale)
        .checked_add(&health.value_num)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::Overflow));
    (value, scale, shares)
}

impl Value {
    // 하위 현금 회수 뒤 지분 가치와 공급량을 함께 차감하고 잔여 채무에만 할인을 적용함
    pub(super) fn seizure(
        &self,
        e: &Env,
        available: i128,
        due: i128,
        discount: u32,
        lower_cash: i128,
        lower_shares: i128,
    ) -> i128 {
        if available == 0 || due == 0 {
            return 0;
        }
        let cash = product(e, &u(e, lower_cash), &self.scale);
        let burned = product(e, &u(e, lower_shares), &self.scale);
        require(
            e,
            self.unit >= cash && self.denominator > burned,
            Error::InvalidAmount,
        );
        let unit = self.unit.sub(&cash);
        if unit == u(e, 0) {
            return available;
        }
        let supply = self.denominator.sub(&burned);
        // 곱에 bps를 먼저 곱하면 최대 i128 조합에서 256비트를 넘을 수 있음
        let n = product(e, &u(e, due), &supply);
        let d = product(e, &unit, &u(e, 10_000 - discount as i128));
        let q = n.div(&d);
        let rest = n.sub(&q.mul(&d));
        let scale = u(e, 10_000);
        if q > u(e, available).div(&scale) {
            return available;
        }
        q.mul(&scale)
            .add(&product(e, &rest, &scale).div(&d))
            .min(u(e, available))
            .to_u128()
            .unwrap() as i128
    }
    pub(super) fn ratio(&self, e: &Env) -> (U256, U256) {
        let (mut a, mut b) = (self.numerator.clone(), self.denominator.clone());
        while b != u(e, 0) {
            let rem = a.rem_euclid(&b);
            a = b;
            b = rem;
        }
        (self.numerator.div(&a), self.denominator.div(&a))
    }
    pub(super) fn health(&self, e: &Env, due: i128, bps: u32) -> Option<U256> {
        if due == 0 {
            return None;
        }
        // 정수부와 나머지로 분리해 큰 원금에서도 중간 곱셈 범위를 줄임
        let q = self.numerator.div(&self.denominator);
        let r = self.numerator.rem_euclid(&self.denominator);
        let b = u(e, bps.into());
        let scaled = product(e, &q, &b)
            .checked_add(&product(e, &r, &b).div(&self.denominator))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::Overflow));
        Some(scaled.div(&u(e, due)))
    }
    pub(super) fn is_zero(&self, e: &Env) -> bool {
        self.numerator == u(e, 0)
    }
    pub(super) fn floor(&self, e: &Env) -> i128 {
        self.numerator
            .div(&self.denominator)
            .to_u128()
            .and_then(|v| i128::try_from(v).ok())
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::Overflow))
    }
    // P2 × 10000 / 한도와 담보 가치의 정수부가 같을 때만 나머지끼리 교차 비교함
    pub(super) fn compare(&self, e: &Env, due: i128, bps: u32) -> Ordering {
        let n = u(e, due).mul(&u(e, 10000));
        let d = u(e, bps.into());
        let left = n.div(&d);
        let right = self.numerator.div(&self.denominator);
        left.cmp(&right).then_with(|| {
            let r1 = n.sub(&left.mul(&d));
            let r2 = self.numerator.sub(&right.mul(&self.denominator));
            product(e, &r1, &self.denominator).cmp(&product(e, &r2, &d))
        })
    }
    pub(super) fn displayed(&self, e: &Env, due: i128) -> U256 {
        let debt = product(e, &u(e, due), &self.denominator);
        let whole = debt.div(&self.numerator);
        let remainder = debt.sub(&whole.mul(&self.numerator));
        let scale = u(e, 10_000);
        let scaled = whole
            .checked_mul(&scale)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::Overflow));
        // 큰 금액에서 나머지 × 10,000이 넘치면 표시값의 마지막 네 자리만 이분 탐색함
        let tail = if let Some(rest) = remainder.checked_mul(&scale) {
            let fraction = rest.div(&self.numerator);
            if rest == fraction.mul(&self.numerator) {
                fraction
            } else {
                fraction.add(&u(e, 1))
            }
        } else {
            let base = self.numerator.div(&scale);
            let rem = self.numerator.sub(&base.mul(&scale));
            let (mut lo, mut hi) = (0, 10_000);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let k = u(e, mid);
                if remainder <= base.mul(&k).add(&rem.mul(&k).div(&scale)) {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            u(e, lo)
        };
        scaled
            .checked_add(&tail)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::Overflow))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn max_ratio_avoids_intermediate_overflow() {
        let e = Env::default();
        let max = i128::MAX;
        let v = Value {
            unit: u(&e, max),
            scale: u(&e, 1),
            numerator: u(&e, max).mul(&u(&e, max)),
            denominator: u(&e, max),
        };
        assert_eq!(v.displayed(&e, max - 1), u(&e, 10000));
        assert_eq!(v.seizure(&e, max, max, 200, 0, 0), max);
        assert_eq!(
            v.seizure(&e, max, max / 2, 200, 0, 0),
            (max / 2 / 98) * 100 + (max / 2 % 98) * 100 / 98
        );
    }
}
