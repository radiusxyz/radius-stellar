//! 등록된 마켓과 볼트의 실제 원장 키를 매 회차 다시 확인함.
//! 이벤트는 후보 주소를 찾는 데만 사용하고 Factory와 Registry의 연결 정보로 검증함.
use super::config::{contract, limits, Target};
use radius_keepers::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use stellar_xdr::{ContractExecutable, LedgerEntryData, ReadXdr, ScMap, ScSymbol, ScVal, ScVec};

#[derive(Deserialize, Serialize, PartialEq, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Discovery {
    pub market_registry: String,
    pub market_factory: String,
    pub vault_factory: String,
    pub from_ledger: u32,
    pub max_markets: u32,
    pub max_targets: usize,
}

impl Discovery {
    pub fn validate(&self) -> Result<()> {
        for id in [
            &self.market_registry,
            &self.market_factory,
            &self.vault_factory,
        ] {
            contract(id)?;
        }
        if self.from_ledger == 0 || self.max_markets == 0 || self.max_targets == 0 {
            return Err("자동 탐색의 시작 원장과 관리 한도는 양수여야 함".into());
        }
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct History {
    pub next: u32,
    #[serde(default)]
    last_live: BTreeMap<String, u32>,
    #[serde(default)]
    approvals: BTreeSet<(String, String)>,
    #[serde(skip)]
    created: BTreeSet<(String, String)>,
    pub vaults: BTreeSet<(String, String)>,
    pub holders: BTreeMap<String, BTreeSet<String>>,
}

pub(super) trait Reader {
    fn call(&self, method: &str, params: Value) -> Result<Value>;
}

fn symbol(name: &str) -> Result<ScVal> {
    Ok(ScVal::Symbol(ScSymbol(
        name.try_into().map_err(|_| "심볼 오류")?,
    )))
}

fn key(name: &str, args: &[ScVal]) -> Result<ScVal> {
    let mut v = vec![symbol(name)?];
    v.extend_from_slice(args);
    Ok(ScVal::Vec(Some(ScVec(
        v.try_into().map_err(|_| "키 오류")?,
    ))))
}

fn address(id: &str) -> Result<ScVal> {
    Ok(ScVal::Address(id.parse().map_err(|_| "주소 오류")?))
}

fn id(v: &ScVal) -> Result<String> {
    match v {
        ScVal::Address(a) => Ok(a.to_string()),
        _ => Err("주소 값 누락".into()),
    }
}

fn map_value<'a>(map: &'a ScMap, k: &ScVal) -> Result<&'a ScVal> {
    map.iter()
        .find(|v| &v.key == k)
        .map(|v| &v.val)
        .ok_or_else(|| "저장 필드 누락".into())
}

fn field<'a>(v: &'a ScVal, name: &str) -> Result<&'a ScVal> {
    match v {
        ScVal::Map(Some(m)) => {
            map_value(m, &symbol(name)?).map_err(|_| format!("필드 누락 {name}"))
        }
        _ => Err(format!("객체 오류 {name}")),
    }
}

fn entry<'a>(v: &'a ScVal, name: &str) -> Result<&'a ScVal> {
    match v {
        ScVal::ContractInstance(i) => map_value(
            i.storage.as_ref().ok_or("인스턴스 저장소 누락")?,
            &key(name, &[])?,
        )
        .map_err(|_| format!("인스턴스 키 누락 {name}")),
        _ => Err("인스턴스 오류".into()),
    }
}

fn data(owner: &str, name: &str, args: &[ScVal]) -> Result<Target> {
    let mut t = Target::data(owner, key(name, args)?)?;
    t.label = format!("{owner}:{name}");
    for v in args {
        match v {
            ScVal::Address(a) => t.label.push_str(&format!(":{a}")),
            ScVal::U32(n) => t.label.push_str(&format!(":{n}")),
            _ => return Err("지원하지 않는 인자".into()),
        }
    }
    Ok(t)
}

// 응답 순서는 보장되지 않음. 요청에 없는 키와 중복 응답은 거부함
pub(super) fn entries(
    r: &impl Reader,
    targets: &[Target],
) -> Result<HashMap<String, (i64, String)>> {
    let mut found = HashMap::new();
    for group in targets.chunks(200) {
        let keys: Vec<_> = group.iter().map(|t| &t.key).collect();
        let res = r.call("getLedgerEntries", json!({"keys":keys}))?;
        let latest = ledger(&res["latestLedger"])?;
        for row in res["entries"].as_array().ok_or("원장 entries 누락")? {
            let k = row["key"].as_str().ok_or("원장 key 누락")?;
            let remaining = i64::from(ledger(&row["liveUntilLedgerSeq"])?) - i64::from(latest);
            let xdr = row["xdr"].as_str().ok_or("원장 XDR 누락")?;
            if !keys.iter().any(|s| s.as_str() == k)
                || remaining < 0
                || found
                    .insert(k.to_owned(), (remaining, xdr.to_owned()))
                    .is_some()
            {
                return Err("원장 응답이 요청과 일치하지 않음".into());
            }
        }
    }
    Ok(found)
}

fn ledger(v: &Value) -> Result<u32> {
    v.as_u64()
        .and_then(|n| n.try_into().ok())
        .ok_or_else(|| "원장 번호 오류".into())
}

fn decode(raw: &str) -> Result<ScVal> {
    ScVal::from_xdr_base64(raw, limits()).map_err(|_| "이벤트 XDR 오류".into())
}

fn process_event(h: &mut History, d: &Discovery, event: &Value) -> Result<()> {
    let contract_id = event["contractId"].as_str().ok_or("이벤트 주소 누락")?;
    let topics = event["topic"].as_array().ok_or("이벤트 주제 누락")?;
    let topic = |n: usize| decode(topics.get(n).and_then(Value::as_str).ok_or("주제 누락")?);
    let tag = topic(0)?;
    if contract_id == d.market_factory && tag == symbol("market_created")? {
        let event_data = decode(event["value"].as_str().ok_or("마켓 이벤트 값 누락")?)?;
        h.created.insert((
            id(field(&event_data, "market")?)?,
            id(field(&event_data, "lending_vault")?)?,
        ));
    }
    if tag == symbol("approval_updated")? {
        let event_data = decode(event["value"].as_str().ok_or("승인 이벤트 값 누락")?)?;
        let pair = (
            id(field(&event_data, "participant")?)?,
            id(field(&event_data, "asset")?)?,
        );
        match field(&event_data, "valid_until")? {
            ScVal::U64(0) => {
                h.approvals.remove(&pair);
            }
            ScVal::U64(_) => {
                h.approvals.insert(pair);
            }
            _ => return Err("승인 만료 시각 오류".into()),
        }
    }
    if contract_id == d.vault_factory && tag == symbol("vault_deployed")? {
        h.vaults.insert((id(&topic(1)?)?, id(&topic(2)?)?));
    } else if let Some(holders) = h.holders.get_mut(contract_id) {
        if tag == symbol("transfer")? || tag == symbol("deposit")? || tag == symbol("mint")? {
            for n in 1..topics.len() {
                if let ScVal::Address(a) = topic(n)? {
                    holders.insert(a.to_string());
                }
            }
        }
    }
    Ok(())
}

// 시작 원장 포함, 끝 원장 제외. 응답 한도에 도달하면 범위를 나눠 누락을 방지함
fn events(
    r: &impl Reader,
    d: &Discovery,
    h: &mut History,
    ids: &[String],
    start: u32,
    end: u32,
) -> Result<()> {
    let res = r.call(
        "getEvents",
        json!({"startLedger":start,"endLedger":end,
        "filters":[{"type":"contract","contractIds":ids}],"pagination":{"limit":1000}}),
    )?;
    let rows = res["events"].as_array().ok_or("이벤트 응답 누락")?;
    if ledger(&res["latestLedger"])? < end - 1 {
        return Err("이벤트 원장 동기화 대기".into());
    }
    if rows.len() >= 1000 {
        if end - start <= 1 {
            return Err("단일 원장 이벤트 한도 초과".into());
        }
        let mid = start + (end - start) / 2;
        events(r, d, h, ids, start, mid)?;
        return events(r, d, h, ids, mid, end);
    }
    for row in rows {
        let source = row["contractId"].as_str().ok_or("이벤트 발행 주소 누락")?;
        if !ids.iter().any(|s| s == source) || !(start..end).contains(&ledger(&row["ledger"])?) {
            return Err("이벤트 범위 오류".into());
        }
        process_event(h, d, row)?;
    }
    Ok(())
}

fn lookup(r: &impl Reader, targets: &[Target]) -> Result<Vec<ScVal>> {
    let found = entries(r, targets)?;
    targets.iter().map(|t| decode_entry(t, &found)).collect()
}
fn decode_entry(t: &Target, found: &HashMap<String, (i64, String)>) -> Result<ScVal> {
    let raw = &found
        .get(&t.key)
        .ok_or_else(|| format!("필수 키 미조회 · 보관 여부 확인 {}", t.label))?
        .1;
    match LedgerEntryData::from_xdr_base64(raw, limits()).map_err(|_| "저장 데이터 XDR 오류")?
    {
        LedgerEntryData::ContractData(v) => {
            if Target::data(&v.contract.to_string(), v.key)?.key != t.key
                || v.durability != stellar_xdr::ContractDataDurability::Persistent
            {
                return Err("응답 데이터 키 불일치".into());
            }
            Ok(v.val)
        }
        _ => Err("계약 데이터 형식 오류".into()),
    }
}

fn instances(r: &impl Reader, targets: &mut Vec<Target>, ids: &[String]) -> Result<Vec<ScVal>> {
    let keys = ids
        .iter()
        .map(|a| Target::data(a, ScVal::LedgerKeyContractInstance))
        .collect::<Result<Vec<_>>>()?;
    let values = lookup(r, &keys)?;
    for (a, v) in ids.iter().zip(&values) {
        if let ScVal::ContractInstance(i) = v {
            if let ContractExecutable::Wasm(hash) = &i.executable {
                targets.push(Target::code(a, hash.clone())?);
                continue;
            }
        }
        return Err(format!("Wasm 인스턴스 확인 실패 {a}"));
    }
    targets.extend(keys);
    Ok(values)
}

fn same(v: &ScVal, expected: &str) -> Result<()> {
    if id(v)? != expected {
        return Err(format!("등록된 연결 주소 불일치 {expected}"));
    }
    Ok(())
}

// 시작 원장은 마켓 수를 읽기 전에 고정함. 조회 중 신규 등록된 마켓의 이벤트를
// 다음 회차에 다시 읽을 수 있도록 처리 완료 구간만 체크포인트에 저장함
pub(super) fn discover(
    r: &impl Reader,
    d: &Discovery,
    h: &mut History,
    targets: &mut Vec<Target>,
) -> Result<Value> {
    let end = ledger(&r.call("getLatestLedger", json!({}))?["sequence"])?;
    let start = h.next.max(d.from_ledger);
    if end < start {
        return Err("시작 원장 또는 네트워크 초기화 확인 필요".into());
    }
    let (reg, mf, vf) = (&d.market_registry, &d.market_factory, &d.vault_factory);
    let roots = instances(r, targets, &[reg.clone(), mf.clone(), vf.clone()])?;
    same(entry(&roots[1], "MarketRegistry")?, reg)?;
    same(entry(&roots[1], "VaultFactory")?, vf)?;
    same(entry(&roots[2], "MarketFactory")?, mf)?;
    // 기존 Factory에는 ActiveCode와 마켓별 배포 이력이 없음
    let active = entry(&roots[1], "ActiveCode").ok();
    if let Some(code) = active {
        // 아직 신규 마켓이 없는 버전의 실행 코드도 유지함
        for field_name in ["market_hash", "vault_hash"] {
            let ScVal::Bytes(bytes) = field(code, field_name)? else {
                return Err(format!("Factory WASM 해시 형식 오류 {field_name}"));
            };
            let hash = stellar_xdr::Hash(
                bytes
                    .as_slice()
                    .try_into()
                    .map_err(|_| format!("Factory WASM 해시 길이 오류 {field_name}"))?,
            );
            let mut target = Target::code(mf, hash)?;
            target.label = format!("{mf}:{field_name}:code");
            targets.push(target);
        }
    }
    let pr = id(entry(&roots[1], "Registry")?)?;
    let participant = instances(r, targets, &[pr])?;
    let permission = id(entry(&participant[0], "PermissionAdapter")?)?;
    let ScVal::U32(count) = *entry(&roots[0], "Count")? else {
        return Err("마켓 수 형식 오류".into());
    };
    if count > d.max_markets {
        return Err("마켓 수가 관리 한도를 초과함".into());
    }
    let indexes = (0..count)
        .map(|n| data(reg, "Index", &[ScVal::U32(n)]))
        .collect::<Result<Vec<_>>>()?;
    let markets = lookup(r, &indexes)?;
    targets.extend(indexes);
    let records = markets
        .iter()
        .map(|m| data(reg, "Market", std::slice::from_ref(m)))
        .collect::<Result<Vec<_>>>()?;
    let values = lookup(r, &records)?;
    targets.extend(records);
    let mut pairs = Vec::new();
    let mut shares = Vec::new();
    for (market, record) in markets.iter().zip(values) {
        if id(field(&record, "factory")?)? != *mf {
            continue;
        }
        let lv = field(field(&record, "info")?, "lending_vault")?;
        let vault = id(lv)?;
        let args = std::slice::from_ref(lv);
        shares.push(data(reg, "Share", args)?);
        targets.push(data(mf, "Asset", args)?);
        targets.push(data(mf, "ShareLender", args)?);
        if active.is_some() {
            targets.push(data(mf, "DeployedCode", std::slice::from_ref(market))?);
        }
        pairs.push((id(market)?, vault));
    }
    let reverse = lookup(r, &shares)?;
    targets.extend(shares);
    let mut optional = Vec::new();
    let mut borrowers = BTreeSet::new();
    let ids: Vec<_> = pairs
        .iter()
        .flat_map(|(m, v)| [m.clone(), v.clone()])
        .collect();
    let configs = instances(r, targets, &ids)?;
    let mut sources = vec![vf.clone(), mf.clone(), permission.clone()];
    h.created.clear();
    optional.push(data(reg, "Factory", &[address(mf)?])?);
    let policy = id(entry(&roots[1], "ProtocolConfig")?)?;
    instances(r, targets, &[permission.clone(), policy.clone()])?;
    let mut base_assets = BTreeSet::new();
    let mut nav_adapters = BTreeSet::new();
    let debts = pairs
        .iter()
        .map(|(_, lv)| data(lv, "Debt", &[]))
        .collect::<Result<Vec<_>>>()?;
    let debts = lookup(r, &debts)?;
    let mut open_positions = 0;

    for (i, (((market, lv), back), pair)) in pairs
        .iter()
        .zip(&reverse)
        .zip(configs.chunks_exact(2))
        .enumerate()
    {
        let outstanding = match &debts[i] {
            ScVal::I128(n) if n.hi >= 0 => n.hi != 0 || n.lo != 0,
            _ => return Err("부채 원장 형식 오류".into()),
        };
        same(back, market)?;
        let cfg = entry(&pair[0], "Config")?;
        same(field(cfg, "market_factory")?, mf)?;
        same(field(cfg, "vault_factory")?, vf)?;
        same(field(cfg, "lending_vault")?, lv)?;
        same(entry(&pair[1], "Market")?, market)?;
        if active.is_some() {
            let nav = entry(&pair[1], "NavPolicy")?;
            nav_adapters.insert(id(field(nav, "adapter")?)?);
        }
        let params = field(cfg, "params")?;
        let collateral = id(field(params, "collateral")?)?;
        if field(cfg, "depth")? == &ScVal::U32(1) {
            base_assets.insert(collateral.clone());
        }
        let lender = id(field(params, "lender")?)?;
        same(entry(&pair[1], "Lender")?, &lender)?;
        h.holders.entry(lv.clone()).or_default().insert(lender);
        sources.push(lv.clone());
        for name in ["Cash", "Debt", "Accrual"] {
            targets.push(data(lv, name, &[])?)
        }
        for name in ["TotalSupply", "DeferredFee"] {
            optional.push(data(lv, name, &[])?)
        }
        let holder = match field(params, "designated_borrower")? {
            ScVal::Void => entry(&pair[0], "FirstBorrower").ok(),
            v => Some(v),
        };
        if let Some(who) = holder {
            borrowers.insert((id(who)?, collateral));
        }
        // 미상환 채무가 있는 동안만 채권 키를 필수 등록함. 상환된 키는 복원하지 않음
        if outstanding {
            open_positions += 1;
            let who = holder.ok_or("채무가 있는 마켓에 차입자 누락")?;
            for (owner, tags) in [
                (market, &["Position", "PrincipalTimesStart", "LastDraw"][..]),
                (lv, &["Position", "HolderAccrual"][..]),
            ] {
                for tag in tags {
                    targets.push(data(owner, tag, std::slice::from_ref(who))?)
                }
            }
        }
    }
    // 같은 Oracle 주소에서 교체된 코드의 해시를 원장으로부터 다시 읽음
    if !nav_adapters.is_empty() {
        instances(r, targets, &nav_adapters.into_iter().collect::<Vec<_>>())?;
    }
    for asset in base_assets {
        for tag in ["LltvCap", "Nav"] {
            optional.push(data(&policy, tag, &[address(&asset)?])?)
        }
    }
    for group in sources.chunks(5) {
        let mut at = start;
        while at < end {
            let stop = end.min(at.saturating_add(10000));
            events(r, d, h, group, at, stop)?;
            at = stop;
        }
    }
    if !h.created.iter().all(|pair| pairs.contains(pair)) {
        return Err("생성 이벤트와 등록된 마켓·볼트 불일치".into());
    }
    for (who, asset) in &h.approvals {
        optional.push(data(
            &permission,
            "Approval",
            &[address(who)?, address(asset)?],
        )?);
    }
    // 자산을 예치하기 전 배포한 볼트도 이벤트로 발견함. 기존 주소는 매번 Factory와 대조함
    let mut known = h.vaults.clone();
    known.extend(borrowers);
    let forward = known
        .iter()
        .map(|(who, asset)| data(vf, "Vault", &[address(who)?, address(asset)?]))
        .collect::<Result<Vec<_>>>()?;
    let active = entries(r, &forward)?;
    let mut vault_ids = Vec::new();
    let mut expected_owners = Vec::new();
    for ((who, asset), t) in known.into_iter().zip(forward) {
        let args = [address(&who)?, address(&asset)?];
        optional.push(data(&permission, "Approval", &args)?);
        if !active.contains_key(&t.key) && !h.vaults.contains(&(who.clone(), asset.clone())) {
            continue;
        }
        let v = decode_entry(&t, &active)?;
        let vault = id(&v)?;
        let inverse = data(vf, "Identity", &[v])?;
        let identity = lookup(r, std::slice::from_ref(&inverse))?.remove(0);
        if !matches!(identity, ScVal::Vec(Some(ref parts)) if parts.as_slice() == args) {
            return Err("담보 볼트 소유자·자산 불일치".into());
        }
        if let Some(owners) = h.holders.get_mut(&asset) {
            owners.insert(vault.clone());
        }
        expected_owners.push((who.clone(), asset.clone()));
        h.vaults.insert((who, asset));
        targets.extend([t, inverse, data(&vault, "Accounting", &[])?]);
        vault_ids.push(vault);
    }
    let vaults = instances(r, targets, &vault_ids)?;
    for (v, (who, asset)) in vaults.iter().zip(&expected_owners) {
        same(entry(v, "MarketFactory")?, mf)?;
        same(entry(v, "Owner")?, who)?;
        same(entry(v, "Asset")?, asset)?;
    }
    for (_, lv) in &pairs {
        for who in &h.holders[lv] {
            optional.push(data(lv, "Balance", &[address(who)?])?)
        }
    }
    // 아직 발행되지 않은 지분, 상환으로 삭제된 포지션, 철회된 승인을 임의 복원하지 않음
    let mut seen = HashSet::new();
    targets.retain(|t| seen.insert(t.key.clone()));
    optional.retain(|t| seen.insert(t.key.clone()));
    if targets.len() + optional.len() > d.max_targets {
        return Err("관리 대상 한도 초과".into());
    }
    let present = entries(r, &optional)?;
    // 직전 점검 후 수명 경계를 넘긴 키는 보관과 삭제를 구분할 수 없으므로
    // 추측으로 복원하거나 정상 처리하지 않고 상태 보고서에서 구분함
    let mut unresolved = Vec::new();
    let mut live = BTreeMap::new();
    for t in &optional {
        if let Some((ttl, _)) = present.get(&t.key) {
            live.insert(t.label.clone(), end.saturating_add(*ttl as u32));
        } else if let Some(&until) = h.last_live.get(&t.label) {
            if until <= end {
                unresolved.push(t.label.clone());
                live.insert(t.label.clone(), until);
            }
        }
    }
    h.last_live = live;
    let missing = optional.len() - present.len();
    targets.extend(
        optional
            .into_iter()
            .filter(|t| present.contains_key(&t.key)),
    );
    h.next = end;
    Ok(
        json!({"start_ledger":start,"end_exclusive":end,"markets":pairs.len(),"lending_vaults":pairs.len(),
        "review_missing":unresolved,"market_events":h.created.len(),"open_positions":open_positions,"collateral_vaults":vault_ids.len(),"optional_missing":missing,"targets":targets.len()}),
    )
}

#[cfg(test)]
mod tests;
