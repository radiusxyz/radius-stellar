use radius_keepers::{Ledger, Result, PASSPHRASE};
use serde_json::Value;
use std::{env, process::Command};
pub(crate) const RPC: &str = "http://127.0.0.1:8000/rpc";

pub(crate) fn stellar() -> Command {
    let mut cmd = Command::new("stellar");
    for (key, _) in env::vars_os() {
        if key.to_string_lossy().starts_with("STELLAR_") {
            cmd.env_remove(key);
        }
    }
    cmd.env("STELLAR_NO_CACHE", "true");
    cmd
}

pub(crate) struct LocalCli<'a> {
    pub(crate) source: &'a str,
    pub(crate) execute: bool,
}
impl LocalCli<'_> {
    pub(crate) fn command(
        &self,
        id: &str,
        method: &str,
        args: &Value,
        submit: bool,
    ) -> Result<Command> {
        if submit && (!self.execute || !matches!(method, "collect_fees" | "liquidate")) {
            return Err("승인되지 않은 제출".into());
        }
        let mut cmd = stellar();
        cmd.args([
            "contract",
            "invoke",
            "--rpc-url",
            RPC,
            "--network-passphrase",
            PASSPHRASE,
            "--source-account",
            self.source,
            "--id",
            id,
            "--send",
            if submit { "yes" } else { "no" },
            "--",
            method,
        ]);
        for (key, v) in args.as_object().ok_or("잘못된 함수 인자")? {
            cmd.arg(format!("--{key}")).arg(match v {
                Value::String(s) => s.clone(),
                _ => v.to_string(),
            });
        }
        Ok(cmd)
    }
}

impl Ledger for LocalCli<'_> {
    fn invoke(&mut self, id: &str, method: &str, args: Value, submit: bool) -> Result<Value> {
        let out = self
            .command(id, method, &args, submit)?
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr);
            // repo_types::Error의 확정된 대기 사유만 구분함. RPC 오류는 정상으로 간주하지 않음.
            if method == "preview_liquidation" {
                for (code, name) in [(112, "Priority"), (113, "NotLiquidatable")] {
                    if msg.contains(&format!("Error(Contract, #{code})")) {
                        return Err(name.into());
                    }
                }
            }
            return Err(format!(
                "{method} 실패 · {}",
                msg.lines().next().unwrap_or("stellar CLI 오류")
            ));
        }
        serde_json::from_slice(&out.stdout).map_err(|e| format!("{method} 응답 확인 필요 · {e}"))
    }
}
