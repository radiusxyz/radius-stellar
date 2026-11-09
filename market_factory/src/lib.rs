#![no_std]

// 불변 조건의 RepoMarket과 DebtVault를 한 쌍으로 배포하고 출처를 기록한다.
// 기초 SAC와 DebtVault 지분을 구분하여 재담보 깊이·만기·수령 정책을 검사한다.

use radius_repo_types::*;
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, xdr::ToXdr, Address, BytesN,
    ContractExecutable, Env, Executable, Vec,
};
#[contracttype]
#[derive(Clone)]
enum Key {
    Router,
    Registry,
    VaultFactory,
    Controller,
    Adapter,
    MarketHash,
    VaultHash,
    MaxDepth,
    Asset(Address),
    Market(Address),
}
#[contractevent]
pub struct MarketCreated {
    pub market: Address,
    pub lender: Address,
    pub collateral: Address,
    pub depth: u32,
    pub maturity: u64,
    pub lending_vault: Address,
}
// 저장 키에 대응하는 고정 컨트랙트 주소를 읽는다.
fn addr(e: &Env, k: Key) -> Address {
    bump(e);
    e.storage().instance().get(&k).unwrap()
}
#[contract]
pub struct MarketFactory;
#[contractimpl]
impl MarketFactory {
    #[allow(clippy::too_many_arguments)]
    // 공용 연결 주소와 배포 코드 해시를 저장한다. 기초 자산은 실제 SAC여야 하며 깊이 상한은 최대 3이다.
    pub fn __constructor(
        e: Env,
        router: Address,
        registry: Address,
        vault_factory: Address,
        controller: Address,
        adapter: Address,
        market_hash: BytesN<32>,
        vault_hash: BytesN<32>,
        base_assets: Vec<Address>,
        max_depth: u32,
    ) {
        require(
            &e,
            max_depth > 0 && max_depth <= 3 && base_assets.len() > 0 && base_assets.len() <= 16,
            Error::InvalidConfig,
        );
        e.storage().instance().set(&Key::Router, &router);
        e.storage().instance().set(&Key::Registry, &registry);
        e.storage()
            .instance()
            .set(&Key::VaultFactory, &vault_factory);
        e.storage().instance().set(&Key::Controller, &controller);
        e.storage().instance().set(&Key::Adapter, &adapter);
        e.storage().instance().set(&Key::MarketHash, &market_hash);
        e.storage().instance().set(&Key::VaultHash, &vault_hash);
        e.storage().instance().set(&Key::MaxDepth, &max_depth);
        for asset in base_assets.iter() {
            require(
                &e,
                asset.executable() == Some(Executable::StellarAsset),
                Error::UnsupportedAsset,
            );
            e.storage().instance().set(
                &Key::Asset(asset.clone()),
                &AssetConfig {
                    kind: AssetKind::BaseSac,
                    base_asset: asset,
                    depth: 0,
                },
            );
        }
        bump(&e);
    }
    // 자산 종류, 기초 SAC, 재담보 깊이 등의 등록 정보를 조회한다.
    pub fn asset_config(e: Env, asset: Address) -> Option<AssetConfig> {
        let k = Key::Asset(asset);
        bump(&e);
        if let Some(c) = e.storage().instance().get(&k) {
            return Some(c);
        }
        if e.storage().persistent().has(&k) {
            e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
        }
        e.storage().persistent().get(&k)
    }
    // 팩토리에 등록된 시장의 담보·현금·만기·깊이 정보를 조회한다.
    pub fn market_info(e: Env, market: Address) -> Option<MarketRecord> {
        let k = Key::Market(market);
        if e.storage().persistent().has(&k) {
            e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
        }
        bump(&e);
        e.storage().persistent().get(&k)
    }
    // 등록된 시장이 받는 담보 자산 주소를 조회한다.
    pub fn market_asset(e: Env, market: Address) -> Option<Address> {
        Self::market_info(e, market).map(|r| r.collateral)
    }
    // 시장에 등록된 대출 현금 자산을 조회한다.
    pub fn market_cash_asset(e: Env, market: Address) -> Option<Address> {
        Self::market_info(e, market).map(|r| r.cash)
    }
    // 등록 시장의 재담보 깊이를 반환한다.
    pub fn depth_of(e: Env, market: Address) -> u32 {
        Self::market_info(e, market).unwrap().depth
    }
    // 수령자의 자격 또는 등록된 지분 담보 볼트 여부를 확인한다.
    pub fn can_receive(e: Env, asset: Address, recipient: Address) -> bool {
        let cfg = match Self::asset_config(e.clone(), asset.clone()) {
            Some(c) => c,
            None => return false,
        };
        let r = RegistryClient::new(&e, &addr(&e, Key::Registry));
        if r.is_eligible(&recipient, &cfg.base_asset) {
            return true;
        }
        // Only factory-created CollateralVaults of this exact share token qualify.
        if cfg.kind != AssetKind::LendingShare {
            return false;
        }
        let vf = VaultFactoryClient::new(&e, &addr(&e, Key::VaultFactory));
        match vf.vault_identity(&recipient) {
            Some((owner, held)) => held == asset && vf.vault_of(&owner, &asset) == Some(recipient),
            None => false,
        }
    }
    // 대여자 승인과 자격을 검사하고 조건으로 주소를 계산해 시장·현금 볼트를 배포한다.
    // 상위 만기가 하위 시장보다 늦거나 깊이 상한을 넘으면 거부하고 지분의 기초 자산 출처를 기록한다.
    pub fn create_market(e: Env, params: MarketParams) -> (Address, Address) {
        params.lender.require_auth();
        let registry = addr(&e, Key::Registry);
        let r = RegistryClient::new(&e, &registry);
        require(&e, !r.openings_paused(), Error::Paused);
        let collateral = Self::asset_config(e.clone(), params.collateral.clone())
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnsupportedAsset));
        require(
            &e,
            params.cash.executable() == Some(Executable::StellarAsset),
            Error::UnsupportedAsset,
        );
        require(
            &e,
            r.is_eligible(&params.lender, &collateral.base_asset)
                && r.is_eligible(&params.lender, &params.cash),
            Error::Ineligible,
        );
        let depth = collateral.depth + 1;
        let max: u32 = e.storage().instance().get(&Key::MaxDepth).unwrap();
        require(&e, depth <= max, Error::Depth);
        require(
            &e,
            params.adapter == addr(&e, Key::Adapter)
                && params.maturity > e.ledger().timestamp()
                && params.borrow_ltv > 0
                && params.borrow_ltv <= params.liquidation_ltv
                && params.liquidation_ltv <= 10000
                && params.max_discount < 10000
                && params.rate_bps <= 10000
                && params.year_basis_days > 0
                && params.ladder > 0
                && params.cure > 0
                && params.min_principal > 0,
            Error::InvalidConfig,
        );
        let _ = time_add(&e, params.maturity, params.notice);
        let _ = time_add(&e, params.maturity, params.priority);
        let _ = time_add(&e, params.maturity, params.ladder);
        if collateral.kind == AssetKind::LendingShare {
            // The lower market maturity is immutable and stored with the share's source.
            let lower = Self::share_market(e.clone(), params.collateral.clone()).unwrap();
            require(
                &e,
                params.maturity <= Self::market_info(e.clone(), lower).unwrap().maturity,
                Error::Maturity,
            );
        }
        let salt: BytesN<32> = e.crypto().sha256(&params.clone().to_xdr(&e)).into();
        let market = e
            .deployer()
            .with_current_contract(salt.clone())
            .deployed_address();
        require(
            &e,
            Self::market_info(e.clone(), market.clone()).is_none(),
            Error::AlreadyCreated,
        );
        let vsalt: BytesN<32> = e.crypto().sha256(&(salt, 1u32).to_xdr(&e)).into();
        let lv = e
            .deployer()
            .with_current_contract(vsalt.clone())
            .deployed_address();
        let config = MarketConfig {
            params: params.clone(),
            lending_vault: lv.clone(),
            router: addr(&e, Key::Router),
            vault_factory: addr(&e, Key::VaultFactory),
            market_factory: e.current_contract_address(),
            registry,
            controller: addr(&e, Key::Controller),
            depth,
        };
        let mh: BytesN<32> = e.storage().instance().get(&Key::MarketHash).unwrap();
        let vh: BytesN<32> = e.storage().instance().get(&Key::VaultHash).unwrap();
        let msalt: BytesN<32> = e.crypto().sha256(&params.clone().to_xdr(&e)).into();
        let deployed = e
            .deployer()
            .with_current_contract(msalt)
            .deploy_contract(ContractExecutable::Wasm(mh), (config,));
        require(&e, deployed == market, Error::InvalidConfig);
        e.deployer().with_current_contract(vsalt).deploy_contract(
            ContractExecutable::Wasm(vh),
            (
                params.lender.clone(),
                params.cash.clone(),
                market.clone(),
                e.current_contract_address(),
            ),
        );
        let k = Key::Market(market.clone());
        e.storage().persistent().set(
            &k,
            &MarketRecord {
                lending_vault: lv.clone(),
                collateral: params.collateral.clone(),
                cash: params.cash.clone(),
                depth,
                maturity: params.maturity,
            },
        );
        e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
        let k = Key::Asset(lv.clone());
        e.storage().persistent().set(
            &k,
            &AssetConfig {
                kind: AssetKind::LendingShare,
                base_asset: collateral.base_asset,
                depth,
            },
        );
        e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
        let k = ("share_market", lv.clone());
        e.storage().persistent().set(&k, &market);
        e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
        MarketCreated {
            market: market.clone(),
            lender: params.lender,
            collateral: params.collateral,
            depth,
            maturity: params.maturity,
            lending_vault: lv.clone(),
        }
        .publish(&e);
        (market, lv)
    }
    // DebtVault 지분을 발행한 원래 시장 주소를 조회한다.
    pub fn share_market(e: Env, share: Address) -> Option<Address> {
        let k = ("share_market", share);
        if e.storage().persistent().has(&k) {
            e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
        }
        e.storage().persistent().get(&k)
    }
}
