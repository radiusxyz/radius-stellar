//! 관리 대상 전체를 검증한 후에만 RPC를 조회하고, 명시적으로 요청할 때만 거래를 제출함
mod config;
mod discovery;
mod network;
#[cfg(test)]
mod tests;

use config::{Config, Target};
use network::Network;
use radius_keepers::{validate_alias, Result};
use serde_json::{json, Value};
use std::{env, fs, path::PathBuf};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Restore,
    Extend,
}

trait Backend {
    fn passphrase(&self) -> Result<String>;
    fn remaining(&self, target: &Target) -> Result<Option<i64>>;
    fn scan(&self, targets: &[Target]) -> Result<Vec<Result<Option<i64>>>> {
        Ok(targets.iter().map(|t| self.remaining(t)).collect())
    }
    fn submit(&self, action: Action, target: &Target) -> Result<()>;
}

pub(crate) struct Storage {
    config: Config,
    targets: Vec<Target>,
    path: String,
    execute: bool,
}

// 이전 스크립트와 같은 잠금 파일을 사용해 전환 중 중복 제출도 방지함
struct Lock(PathBuf);
impl Lock {
    fn acquire(path: &str) -> Result<Self> {
        let lock = PathBuf::from(format!("{path}.lock"));
        fs::File::create_new(&lock).map_err(|_| "잠금 생성 실패 · 중복 실행과 경로 권한 확인")?;
        Ok(Self(lock))
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Storage {
    pub(crate) fn load(path: &str, execute: bool) -> Result<Self> {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let config: Config =
            serde_json::from_slice(&bytes).map_err(|_| "Storage 설정 JSON 오류")?;
        let targets = config.inventory()?;
        Ok(Self {
            config,
            targets,
            path: path.to_owned(),
            execute,
        })
    }

    pub(crate) fn run(&self) -> Result<()> {
        let _lock = Lock::acquire(&self.path)?;
        let source = if self.execute {
            let alias = env::var("KEEPER_SOURCE")
                .map_err(|_| "KEEPER_SOURCE에 Stellar CLI 키 별칭을 지정함")?;
            validate_alias(&alias)?;
            Some(alias)
        } else {
            None
        };
        let backend = Network::new(&self.config, source)?;
        let mut targets = self.targets.clone();
        let mut discovery_report = Value::Null;
        if let Some(d) = &self.config.discovery {
            if backend.passphrase()? != self.config.network_passphrase {
                return Err("RPC 네트워크와 설정 불일치".into());
            }
            let checkpoint = format!("{}.discovery.json", self.path);
            let mut history = match fs::read(&checkpoint) {
                Ok(raw) => {
                    let (net, previous, h): (String, discovery::Discovery, discovery::History) =
                        serde_json::from_slice(&raw).map_err(|_| "탐색 기록 형식 오류")?;
                    if net != self.config.network_passphrase
                        || previous.market_registry != d.market_registry
                        || previous.market_factory != d.market_factory
                        || previous.vault_factory != d.vault_factory
                        || previous.from_ledger != d.from_ledger
                    {
                        return Err("탐색 기록의 네트워크 또는 설정 불일치".into());
                    }
                    h
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => discovery::History::default(),
                Err(e) => return Err(e.to_string()),
            };
            discovery_report = discovery::discover(&backend, d, &mut history, &mut targets)?;
            let tmp = format!("{checkpoint}.tmp");
            let raw = serde_json::to_vec_pretty(&(&self.config.network_passphrase, d, &history))
                .map_err(|e| e.to_string())?;
            fs::write(&tmp, raw)
                .and_then(|_| fs::rename(&tmp, &checkpoint))
                .map_err(|e| e.to_string())?;
        }
        let mut report = maintain(&backend, &self.config, &targets, self.execute)?;
        if !discovery_report.is_null() {
            if discovery_report["review_missing"]
                .as_array()
                .is_some_and(|v| !v.is_empty())
            {
                report["ok"] = json!(false);
            }
            report["discovery"] = discovery_report;
        }
        let path = format!("{}.status.json", self.path);
        let tmp = format!("{path}.tmp");
        fs::write(&tmp, format!("{report:#}\n"))
            .and_then(|_| fs::rename(&tmp, path))
            .map_err(|e| e.to_string())?;
        println!("{report}");
        if report["ok"] != true {
            return Err("TTL 점검 또는 복원·연장이 필요한 항목이 있음".into());
        }
        Ok(())
    }
}

fn maintain(b: &impl Backend, c: &Config, targets: &[Target], execute: bool) -> Result<Value> {
    if b.passphrase()? != c.network_passphrase {
        return Err("RPC 네트워크와 설정 불일치".into());
    }
    let mut results = Vec::new();
    for (t, initial) in targets.iter().zip(b.scan(targets)?) {
        let mut row = initial
            .and_then(|ttl| check(b, t, c.threshold, execute, ttl))
            .unwrap_or_else(|_| json!({"status":"failed"}));
        row["target"] = json!(t.label);
        results.push(row);
    }
    let ok = results
        .iter()
        .all(|r| matches!(r["status"].as_str(), Some("healthy" | "maintained")));
    let now = OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .map_err(|e| e.to_string())?;
    Ok(
        json!({"checked_at":now,"mode":if execute{"execute"}else{"check"},"results":results,"ok":ok}),
    )
}

fn check(
    b: &impl Backend,
    t: &Target,
    threshold: u32,
    execute: bool,
    ttl: Option<i64>,
) -> Result<Value> {
    if ttl.is_some_and(|n| n > i64::from(threshold)) {
        return Ok(json!({"status":"healthy","ttl":ttl}));
    }
    if !execute {
        return Ok(
            json!({"status":if ttl.is_none(){"restore_required_or_missing"}else{"extend_required"},"ttl":ttl}),
        );
    }
    if ttl.is_none() {
        b.submit(Action::Restore, t)?;
    }
    b.submit(Action::Extend, t)?;
    let verified = b
        .remaining(t)?
        .filter(|n| *n > i64::from(threshold))
        .ok_or("연장 결과 확인 실패")?;
    Ok(json!({"status":"maintained","ttl":verified}))
}
