#![no_std]

// 불변 조건의 RepoMarket과 LendingVault를 한 쌍으로 배포하고 출처를 기록한다.
// 기초 SAC와 LendingVault 지분을 구분하여 재담보 깊이·만기·수령 정책을 검사한다.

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
    ProtocolConfig,
    MarketRegistry,
    MarketHash,
    VaultHash,
    Asset(Address),
    ShareLender(Address),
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
        protocol_config: Address,
        market_registry: Address,
        market_hash: BytesN<32>,
        vault_hash: BytesN<32>,
        base_assets: Vec<Address>,
    ) {
        require(
            &e,
            base_assets.len() > 0 && base_assets.len() <= 16,
            Error::InvalidConfig,
        );
        e.storage().instance().set(&Key::Router, &router);
        e.storage().instance().set(&Key::Registry, &registry);
        e.storage()
            .instance()
            .set(&Key::VaultFactory, &vault_factory);
        e.storage().instance().set(&Key::Controller, &controller);
        e.storage()
            .instance()
            .set(&Key::ProtocolConfig, &protocol_config);
        e.storage()
            .instance()
            .set(&Key::MarketRegistry, &market_registry);
        e.storage().instance().set(&Key::MarketHash, &market_hash);
        e.storage().instance().set(&Key::VaultHash, &vault_hash);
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
        MarketRegistryClient::new(&e, &addr(&e, Key::MarketRegistry)).market_info(&market)
    }
    // 중앙 마켓 등록소 주소. ParticipantRegistry와 별개다.
    pub fn market_registry(e: Env) -> Address {
        addr(&e, Key::MarketRegistry)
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
        // 고정 대여자는 담보 보유 승인 없이도 자기 시장의 현금 청구권을 받을 수 있다.
        // Market을 재호출하지 않고 등록 정보를 읽어 청산 중 재진입을 피한다.
        if cfg.kind == AssetKind::LendingShare {
            let k = Key::ShareLender(asset.clone());
            if let Some((lender, cash)) = e.storage().persistent().get::<_, (Address, Address)>(&k)
            {
                e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
                if recipient == lender && r.is_eligible(&lender, &cash) {
                    return true;
                }
            }
        }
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
    // 재담보는 동일 Router·자산·만기·기초 담보 출처와 하위보다 낮은 LTV를 요구한다.
    pub fn create_market(e: Env, request: MarketRequest) -> (Address, Address) {
        // 고정 대여자가 생성 요청과 하위 호출을 승인해야 한다.
        request.lender.require_auth();
        // 미승인 Factory는 배포 전에 차단하고, Registry 등록 시에도 재검사한다.
        let market_registry = addr(&e, Key::MarketRegistry);
        require(
            &e,
            MarketRegistryClient::new(&e, &market_registry)
                .is_factory(&e.current_contract_address()),
            Error::InvalidConfig,
        );
        let asset = Self::asset_config(e.clone(), request.collateral.clone())
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnsupportedAsset));
        // 지정한 하위 마켓이 담보 LV 지분의 실제 출처와 일치해야 한다.
        match asset.kind {
            AssetKind::BaseSac => require(
                &e,
                request.collateral_market.is_none(),
                Error::InvalidConfig,
            ),
            AssetKind::LendingShare => {
                let lower = Self::share_market(e.clone(), request.collateral.clone())
                    .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnknownMarket));
                require(
                    &e,
                    request.collateral_market == Some(lower),
                    Error::InvalidConfig,
                );
            }
        }
        let config_client = ProtocolConfigClient::new(&e, &addr(&e, Key::ProtocolConfig));
        let policy = config_client.policy();
        // Future TODO: 수수료는 설정만 보관하며 현재 배포·정산에는 적용하지 않는다.
        let lending = config_client
            .lending_policy(&request.asset)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnsupportedAsset));
        let profile = config_client
            .collateral_profile(&asset.base_asset)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnsupportedAsset));
        let depth = asset.depth + 1;
        require(
            &e,
            depth <= policy.max_rehypothecation_depth && depth <= 3,
            Error::Depth,
        );
        let ltv = config_client
            .borrow_ltv(&asset.base_asset, &depth)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::InvalidConfig));
        // 현재 Router의 공통 연결과 다른 프로필은 아직 지원하지 않으므로 명시적으로 거부한다.
        require(
            &e,
            profile.participants == addr(&e, Key::Registry)
                && profile.collateral_vault_factory == addr(&e, Key::VaultFactory)
                && matches!(lending.day_count_basis, 360 | 365)
                && lending.min_debt > 0,
            Error::InvalidConfig,
        );
        let params = MarketTerms {
            lender: request.lender,
            collateral: request.collateral,
            asset: request.asset,
            adapter: profile.price_adapter,
            maturity: request.maturity,
            apr: request.apr,
            grace_period: request.grace_period,
            collateral_market: request.collateral_market,
            designated_borrower: request.designated_borrower,
            year_basis_days: lending.day_count_basis,
            borrow_ltv: request.borrow_ltv,
            min_first_draw_bps: request.min_first_draw_bps,
        };
        // 가격 평가는 대출 시 수행한다. 여기서 quote를 호출하면 Adapter → Factory 재진입이 발생한다.
        let registry = addr(&e, Key::Registry);
        let r = RegistryClient::new(&e, &registry);
        // [담보 등록] Factory에 등록되지 않은 담보는 UnsupportedAsset으로 거부한다.
        let collateral = Self::asset_config(e.clone(), params.collateral.clone())
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnsupportedAsset));
        // [2: UnsupportedAsset] 현금 주소가 실제 Stellar Asset Contract(SAC)인지 검사한다.
        // 일반 WASM 토큰 계약이나 계정 주소는 이 시장의 현금으로 허용하지 않는다.
        require(
            &e,
            params.asset.executable() == Some(Executable::StellarAsset),
            Error::UnsupportedAsset,
        );
        // [3: Ineligible] 대여자는 현금 SAC 보유 자격만 요구한다.
        // 담보 SAC 보유 승인은 요구하지 않으며, 실제 담보 수령 시 별도로 검사한다.
        // 중지 여부와 대여자의 현금 자격을 Registry에서 함께 검사한다.
        r.can_enter(&params.lender, &params.asset);
        // 지정 차입자는 생성 시에도 담보 자격을 확인한다. None이면 생략한다.
        // 이미 확인한 기초 SAC를 전달해 Registry → Factory 재진입을 피한다.
        if let Some(borrower) = &params.designated_borrower {
            // 공통 owner 매핑은 없으므로 동일 주소의 자기 대여를 금지한다.
            require(&e, borrower != &params.lender, Error::InvalidConfig);
            r.can_enter(borrower, &collateral.base_asset);
        }
        let depth = collateral.depth + 1;
        let max = policy.max_rehypothecation_depth;
        // [4: Depth] 새 시장 깊이(담보 깊이 + 1)가 Factory의 최대 재담보 깊이를 넘으면 거부한다.
        require(&e, depth <= max, Error::Depth);
        // [5: InvalidConfig] 아래 시장 조건 중 하나라도 맞지 않으면 생성을 거부한다.
        require(
            &e,
            // 가격 어댑터는 ProtocolConfig에서 읽는다. 만기는 실행 원장 시각보다 미래여야 한다.
            params.maturity > e.ledger().timestamp()
                && policy.max_term > 0
                && params.maturity - e.ledger().timestamp() <= policy.max_term
                && params.borrow_ltv > 0
                && params.borrow_ltv <= ltv
                && params.borrow_ltv <= 10000
                && params.min_first_draw_bps > 0
                && params.min_first_draw_bps <= 10000
                && params.apr > 0
                && params.apr <= policy.max_apr
                && matches!(params.year_basis_days, 360 | 365),
            Error::InvalidConfig,
        );
        // 유예 종료 시각이 u64 범위를 넘으면 배포 전에 거부한다.
        let _ = time_add(&e, params.maturity, params.grace_period);
        if collateral.kind == AssetKind::LendingShare {
            // 하위 마켓의 실제 조건과 기초 담보 출처를 비교한다.
            let lower = Self::share_market(e.clone(), params.collateral.clone()).unwrap();
            let lower_config = MarketClient::new(&e, &lower).config();
            let lower_asset = Self::asset_config(e.clone(), lower_config.params.collateral.clone())
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnknownMarket));
            require(
                &e,
                params.maturity == lower_config.params.maturity,
                Error::Maturity,
            );
            require(
                &e,
                lower_config.router == addr(&e, Key::Router)
                    && params.asset == lower_config.params.asset
                    && collateral.base_asset == lower_asset.base_asset
                    && params.borrow_ltv < lower_config.params.borrow_ltv,
                Error::InvalidConfig,
            );
        }
        // 모든 재담보 단계는 최하단 마켓의 NAV 어댑터·floor를 그대로 사용한다.
        let nav_policy = match &params.collateral_market {
            Some(lower) => {
                let lv = Self::market_info(e.clone(), lower.clone())
                    .unwrap()
                    .lending_vault;
                LendingClient::new(&e, &lv).nav_policy()
            }
            None => config_client
                .nav_policy(&collateral.base_asset)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::InvalidConfig)),
        };
        require(
            &e,
            nav_policy.floor > 0
                && NavClient::new(&e, &nav_policy.adapter).collateral() == collateral.base_asset,
            Error::InvalidConfig,
        );
        let salt: BytesN<32> = e
            .crypto()
            .sha256(
                &(
                    params.clone(),
                    policy.clone(),
                    lending.min_debt,
                    nav_policy.clone(),
                )
                    .to_xdr(&e),
            )
            .into();
        let market = e
            .deployer()
            .with_current_contract(salt.clone())
            .deployed_address();
        // [7: AlreadyCreated] 같은 Factory와 동일 params로 계산한 시장이 이미 등록됐으면 거부한다.
        // UI 시장 이름을 바꾸는 것만으로는 params나 계산 주소가 달라지지 않는다.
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
            protocol_policy: policy.clone(),
            min_debt: lending.min_debt,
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
        let msalt: BytesN<32> = e
            .crypto()
            .sha256(
                &(
                    params.clone(),
                    policy.clone(),
                    lending.min_debt,
                    nav_policy.clone(),
                )
                    .to_xdr(&e),
            )
            .into();
        let deployed = e
            .deployer()
            .with_current_contract(msalt)
            .deploy_contract(ContractExecutable::Wasm(mh), (config,));
        // [8: InvalidConfig] 실제 배포 주소가 사전에 계산해 config에 연결한 시장 주소와 같아야 한다.
        require(&e, deployed == market, Error::InvalidConfig);
        e.deployer().with_current_contract(vsalt).deploy_contract(
            ContractExecutable::Wasm(vh),
            (
                params.lender.clone(),
                params.asset.clone(),
                market.clone(),
                e.current_contract_address(),
                params.maturity,
                nav_policy,
            ),
        );
        // 배포된 Market/LV를 Registry가 읽어 등록한다. 실패하면 배포도 원자적으로 취소된다.
        MarketRegistryClient::new(&e, &market_registry)
            .register(&e.current_contract_address(), &market);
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
        let k = Key::ShareLender(lv.clone());
        e.storage()
            .persistent()
            .set(&k, &(params.lender.clone(), params.asset.clone()));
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
    // LendingVault 지분을 발행한 원래 시장 주소를 조회한다.
    pub fn share_market(e: Env, share: Address) -> Option<Address> {
        MarketRegistryClient::new(&e, &addr(&e, Key::MarketRegistry)).share_market(&share)
    }
}

#[cfg(test)]
mod test;
