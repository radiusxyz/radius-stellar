use radius_keepers::Result;
use serde::Deserialize;
use std::collections::HashSet;
use stellar_xdr::{
    ContractDataDurability, Hash, LedgerKey, LedgerKeyContractCode, LedgerKeyContractData, Limits,
    ReadXdr, ScAddress, ScSymbol, ScVal, ScVec, WriteXdr,
};

#[derive(Deserialize)]
pub(super) struct Config {
    pub rpc_url: String,
    pub network_passphrase: String,
    pub threshold: u32,
    pub extend_to: u32,
    contracts: Vec<Contract>,
}
#[derive(Deserialize)]
struct Contract {
    id: String,
    wasm_hash: String,
    #[serde(default)]
    keys_xdr: Vec<String>,
    #[serde(default)]
    lending_assets: Vec<String>,
    #[serde(default)]
    collateral_assets: Vec<Collateral>,
}
#[derive(Deserialize)]
struct Collateral {
    asset: String,
    depths: Vec<u32>,
}

pub(super) struct Target {
    pub label: String,
    pub key: String,
    pub args: Vec<String>,
}

fn contract(id: &str) -> Result<ScAddress> {
    match id.parse::<ScAddress>() {
        Ok(a @ ScAddress::Contract(_)) => Ok(a),
        _ => Err("계약 C 주소 확인 필요".into()),
    }
}

fn policy(tag: &str, asset: &str, depth: Option<u32>) -> Result<ScVal> {
    let tag = ScSymbol(tag.try_into().map_err(|_| "정책 이름 오류")?);
    let mut parts = vec![ScVal::Symbol(tag), ScVal::Address(contract(asset)?)];
    if let Some(n) = depth {
        if !(1..=3).contains(&n) {
            return Err("LTV 단계는 1~3임".into());
        }
        parts.push(ScVal::U32(n));
    }
    Ok(ScVal::Vec(Some(ScVec(
        parts.try_into().map_err(|_| "정책 키 오류")?,
    ))))
}

fn limits() -> Limits {
    Limits {
        depth: 64,
        len: 1024 * 1024,
    }
}
fn encode(v: &impl WriteXdr) -> Result<String> {
    v.to_xdr_base64(limits())
        .map_err(|_| "XDR 인코딩 오류".into())
}

impl Config {
    pub fn inventory(&self) -> Result<Vec<Target>> {
        if self.network_passphrase.trim().is_empty()
            || self.rpc_url.trim().is_empty()
            || self.contracts.is_empty()
        {
            return Err("네트워크·계약 설정 누락".into());
        }
        if self.threshold == 0 || self.threshold >= self.extend_to {
            return Err("0 < threshold < extend_to 조건 확인 필요".into());
        }
        let mut targets = Vec::new();
        let mut seen = HashSet::new();
        let mut add = |label: String, key: LedgerKey, args: Vec<String>| -> Result<()> {
            let key = encode(&key)?;
            if seen.insert(key.clone()) {
                targets.push(Target { label, key, args })
            }
            Ok(())
        };
        for c in &self.contracts {
            let id = &c.id;
            let address = contract(id)?;
            let data = |key| {
                LedgerKey::ContractData(LedgerKeyContractData {
                    contract: address.clone(),
                    key,
                    durability: ContractDataDurability::Persistent,
                })
            };
            let mut hash = [0; 32];
            hex::decode_to_slice(&c.wasm_hash, &mut hash).map_err(|_| "WASM 해시 오류")?;
            add(
                format!("{id}:code"),
                LedgerKey::ContractCode(LedgerKeyContractCode { hash: Hash(hash) }),
                vec!["--wasm-hash".into(), c.wasm_hash.clone()],
            )?;
            add(
                format!("{id}:instance"),
                data(ScVal::LedgerKeyContractInstance),
                vec!["--id".into(), id.clone()],
            )?;
            let mut persistent = |key: ScVal| -> Result<()> {
                let xdr = encode(&key)?;
                add(
                    format!("{id}:key:{xdr}"),
                    data(key),
                    vec![
                        "--id".into(),
                        id.clone(),
                        "--key-xdr".into(),
                        xdr,
                        "--durability".into(),
                        "persistent".into(),
                    ],
                )
            };
            for raw in &c.keys_xdr {
                persistent(
                    ScVal::from_xdr_base64(raw, limits())
                        .map_err(|_| "keys_xdr에 유효한 ScVal 필요")?,
                )?;
            }
            for asset in &c.lending_assets {
                persistent(policy("Lending", asset, None)?)?
            }
            for p in &c.collateral_assets {
                persistent(policy("Collateral", &p.asset, None)?)?;
                for &depth in &p.depths {
                    persistent(policy("Ltv", &p.asset, Some(depth))?)?
                }
            }
        }
        Ok(targets)
    }
}
