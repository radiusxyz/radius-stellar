use super::{Action, Backend, Config, Target};
use crate::rpc::stellar;
use radius_keepers::Result;
use reqwest::{blocking::Client, redirect::Policy, Url};
use serde_json::{json, Value};
use std::{
    process::Stdio,
    thread::sleep,
    time::{Duration, Instant},
};

pub(super) struct Network<'a> {
    config: &'a Config,
    client: Client,
    source: Option<String>,
}

impl<'a> Network<'a> {
    pub fn new(config: &'a Config, source: Option<String>) -> Result<Self> {
        let url = Url::parse(&config.rpc_url).map_err(|_| "RPC 주소 오류")?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(url.scheme() == "https" || (local && url.scheme() == "http")) {
            return Err("외부 RPC는 HTTPS가 필요함".into());
        }
        let client = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| "RPC 초기화 실패")?;
        Ok(Self {
            config,
            client,
            source,
        })
    }

    fn rpc(&self, method: &str, params: Value) -> Result<Value> {
        let data: Value = self
            .client
            .post(&self.config.rpc_url)
            .json(&json!({"id":1,"jsonrpc":"2.0","method":method,"params":params}))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .map_err(|_| format!("{method} RPC 오류"))?;
        if data["jsonrpc"] != "2.0"
            || data["id"] != 1
            || !data["error"].is_null()
            || !data["result"].is_object()
        {
            return Err(format!("{method} 응답 오류"));
        }
        Ok(data["result"].clone())
    }
}

pub(super) fn ttl(data: &Value, key: &str) -> Result<Option<i64>> {
    let seq = |v: &Value| {
        v.as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(i64::from)
            .ok_or("원장 번호 오류")
    };
    let latest = seq(&data["latestLedger"])?;
    match data["entries"]
        .as_array()
        .ok_or("RPC entries 누락")?
        .as_slice()
    {
        [] => Ok(None),
        [entry] if entry["key"] == key => Ok(Some(seq(&entry["liveUntilLedgerSeq"])? - latest)),
        _ => Err("조회 키 불일치".into()),
    }
}

impl Backend for Network<'_> {
    fn passphrase(&self) -> Result<String> {
        self.rpc("getNetwork", json!({}))?["passphrase"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "passphrase 누락".into())
    }
    fn remaining(&self, t: &Target) -> Result<Option<i64>> {
        ttl(
            &self.rpc("getLedgerEntries", json!({"keys":[t.key]}))?,
            &t.key,
        )
    }
    fn scan(&self, targets: &[Target]) -> Result<Vec<Result<Option<i64>>>> {
        let found = super::discovery::entries(self, targets)?;
        Ok(targets
            .iter()
            .map(|t| Ok(found.get(&t.key).map(|(ttl, _)| *ttl)))
            .collect())
    }
    fn submit(&self, action: Action, t: &Target) -> Result<()> {
        let source = self
            .source
            .as_deref()
            .ok_or("조회 모드에서는 제출할 수 없음")?;
        let mut cmd = stellar();
        cmd.args([
            "contract",
            match action {
                Action::Restore => "restore",
                Action::Extend => "extend",
            },
        ])
        .args(&t.args)
        .args([
            "--rpc-url",
            &self.config.rpc_url,
            "--network-passphrase",
            &self.config.network_passphrase,
            "--source-account",
            source,
        ]);
        if action == Action::Extend {
            cmd.arg("--ledgers-to-extend")
                .arg(self.config.extend_to.to_string());
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Stellar CLI 실행 실패")?;
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait().map_err(|_| "CLI 상태 확인 실패")? {
                return if status.success() {
                    Ok(())
                } else {
                    Err("거래 처리 실패".into())
                };
            }
            if start.elapsed() >= Duration::from_secs(120) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("거래 대기 시간 초과".into());
            }
            sleep(Duration::from_millis(100));
        }
    }
}

// 한 번에 최대 200개까지 조회하고 응답 순서와 무관하게 LedgerKey로 대조함
impl super::discovery::Reader for Network<'_> {
    fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.rpc(method, params)
    }
}
