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
    pub discovery: Option<super::discovery::Discovery>,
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
    #[serde(default)]
    nav: bool,
    #[serde(default)]
    lltv_cap: bool,
}

#[derive(Clone)]
pub(super) struct Target {
    pub label: String,
    pub key: String,
    pub args: Vec<String>,
}

pub(super) fn contract(id: &str) -> Result<ScAddress> {
    match id.parse::<ScAddress>() {
        Ok(a @ ScAddress::Contract(_)) => Ok(a),
        _ => Err("계약 C 주소 확인 필요".into()),
    }
}

pub(super) fn policy(tag: &str, asset: &str, depth: Option<u32>) -> Result<ScVal> {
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

pub(super) fn limits() -> Limits {
    Limits {
        depth: 64,
        len: 1024 * 1024,
    }
}
pub(super) fn encode(v: &impl WriteXdr) -> Result<String> {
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
        if let Some(d) = &self.discovery {
            d.validate()?;
        }
        let mut targets = Vec::new();
        let mut seen = HashSet::new();
        for c in &self.contracts {
            let id = &c.id;
            let mut hash = [0; 32];
            hex::decode_to_slice(&c.wasm_hash, &mut hash).map_err(|_| "WASM 해시 오류")?;
            targets.push(Target::code(id, Hash(hash))?);
            targets.push(Target::data(id, ScVal::LedgerKeyContractInstance)?);
            let mut persistent = |key| -> Result<()> {
                targets.push(Target::data(id, key)?);
                Ok(())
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
                if p.nav {
                    persistent(policy("Nav", &p.asset, None)?)?;
                }
                // 명시된 상한이 없는 배포는 할인율에서 계산하므로 저장 키가 없음
                if p.lltv_cap {
                    persistent(policy("LltvCap", &p.asset, None)?)?;
                }
                for &depth in &p.depths {
                    persistent(policy("Ltv", &p.asset, Some(depth))?)?
                }
            }
        }
        targets.retain(|t| seen.insert(t.key.clone()));
        Ok(targets)
    }
}

impl Target {
    pub fn code(id: &str, hash: Hash) -> Result<Self> {
        let args = vec!["--wasm-hash".into(), hex::encode(hash.0)];
        let key = encode(&LedgerKey::ContractCode(LedgerKeyContractCode { hash }))?;
        Ok(Self {
            label: format!("{id}:code"),
            key,
            args,
        })
    }

    pub fn data(id: &str, value: ScVal) -> Result<Self> {
        let mut args = vec!["--id".into(), id.to_owned()];
        let name = if value == ScVal::LedgerKeyContractInstance {
            "instance".into()
        } else {
            let xdr = encode(&value)?;
            args.extend([
                "--key-xdr".into(),
                xdr.clone(),
                "--durability".into(),
                "persistent".into(),
            ]);
            format!("key:{xdr}")
        };
        let key = encode(&LedgerKey::ContractData(LedgerKeyContractData {
            contract: contract(id)?,
            key: value,
            durability: ContractDataDurability::Persistent,
        }))?;
        Ok(Self {
            label: format!("{id}:{name}"),
            key,
            args,
        })
    }
}
