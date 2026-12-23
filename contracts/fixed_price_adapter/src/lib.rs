#![no_std]

// 설계 2.1: 배포 시 명시한 SAC만 1:1로 평가한다. 외부 피드와 가격 변경 권한은 없다.
// 지분은 팩토리 등록을 확인한 뒤 직하위 LendingVault의 현금 수량으로 환산한다.
use radius_repo_types::{bump, require, AssetKind, Error, FactoryClient, LendingClient};
use soroban_sdk::{contract, contractimpl, contracttype, token, Address, Env, Executable, Vec};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixedAdapterConfig {
    pub factory: Address,
    pub assets: Vec<Address>,
}

#[contracttype]
#[derive(Clone)]
enum Key {
    Config,
}

fn config(e: &Env) -> FixedAdapterConfig {
    bump(e);
    e.storage().instance().get(&Key::Config).unwrap()
}

// 현금과 기초 자산 모두 배포 시 고정된 목록에 있어야 한다.
fn exchange(e: &Env, c: &FixedAdapterConfig, from: &Address, to: &Address, amount: i128) -> i128 {
    require(
        e,
        c.assets.contains(from) && c.assets.contains(to),
        Error::UnsupportedAsset,
    );
    let df = token::Client::new(e, from).decimals();
    let dt = token::Client::new(e, to).decimals();
    // 기초 자산과 현금 SAC의 소수점 정밀도는 7자리다.
    require(e, df == 7 && dt == 7, Error::InvalidConfig);
    radius_repo_types::mul_div(e, amount, 10i128.pow(dt), 10i128.pow(df), false)
}

fn kind(e: &Env, c: &FixedAdapterConfig, asset: &Address) -> AssetKind {
    FactoryClient::new(e, &c.factory)
        .asset_config(asset)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::UnsupportedAsset))
        .kind
}

#[contract]
pub struct FixedPriceAdapter;

#[contractimpl]
impl FixedPriceAdapter {
    pub fn __constructor(e: Env, config: FixedAdapterConfig) {
        require(
            &e,
            !config.assets.is_empty() && config.assets.len() <= 16,
            Error::InvalidConfig,
        );
        for (i, asset) in config.assets.iter().enumerate() {
            require(
                &e,
                asset.executable() == Some(Executable::StellarAsset),
                Error::UnsupportedAsset,
            );
            for previous in config.assets.iter().take(i) {
                require(&e, asset != previous, Error::InvalidConfig);
            }
        }
        e.storage().instance().set(&Key::Config, &config);
        bump(&e);
    }

    pub fn config(e: Env) -> FixedAdapterConfig {
        config(&e)
    }

    // 기초 SAC와 현금 SAC의 소수 자릿수는 모두 7자리임
    pub fn base_ratio(e: Env, asset: Address, cash: Address) -> (i128, i128) {
        let c = config(&e);
        require(
            &e,
            kind(&e, &c, &asset) == AssetKind::BaseSac,
            Error::UnsupportedAsset,
        );
        exchange(&e, &c, &asset, &cash, 1);
        (1, 1)
    }

    pub fn quote(e: Env, asset: Address, cash: Address, amount: i128) -> i128 {
        require(&e, amount >= 0, Error::InvalidAmount);
        let c = config(&e);
        match kind(&e, &c, &asset) {
            AssetKind::BaseSac => exchange(&e, &c, &asset, &cash, amount),
            AssetKind::LendingShare => {
                let vault = LendingClient::new(&e, &asset);
                exchange(
                    &e,
                    &c,
                    &vault.query_asset(),
                    &cash,
                    vault.convert_to_assets(&amount),
                )
            }
        }
    }

    // 청산 시 지급하는 담보는 내림한다. 지분 역시 quote가 현금 가치 상한을 넘지 않게 한다.
    pub fn amount_for_value(e: Env, asset: Address, cash: Address, value: i128) -> i128 {
        require(&e, value >= 0, Error::InvalidAmount);
        let c = config(&e);
        match kind(&e, &c, &asset) {
            AssetKind::BaseSac => exchange(&e, &c, &cash, &asset, value),
            AssetKind::LendingShare => {
                let vault = LendingClient::new(&e, &asset);
                let underlying = exchange(&e, &c, &cash, &vault.query_asset(), value);
                let shares = vault.convert_to_shares(&underlying);
                require(
                    &e,
                    Self::quote(e.clone(), asset, cash, shares) <= value,
                    Error::InvalidAmount,
                );
                shares
            }
        }
    }
}

#[cfg(test)]
mod test;
