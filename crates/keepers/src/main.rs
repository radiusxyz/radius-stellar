//! Storage, Fee, Liquidation Keeper의 단일 실행 진입점
mod rpc;
mod storage;
use radius_keepers::{Job, Keeper, Policy, Result};
use rpc::{stellar, LocalCli};

use std::{env, fs, process::ExitCode};

const USAGE: &str = "radius-keepers storage <storage.json> [--execute] [--watch SECONDS]\nradius-keepers <fee|liquidation> <policy.json> [--execute] [--watch SECONDS]\nfee·liquidation은 STELLAR_LOCAL_STATE_PATH에 로컬 state.json 경로를 지정함";
fn options(flags: &[String]) -> Result<(bool, Option<u32>)> {
    let (execute, tail) = match flags {
        [first, rest @ ..] if first == "--execute" => (true, rest),
        _ => (false, flags),
    };
    let watch = match tail {
        [] => None,
        [flag, n] if flag == "--watch" => {
            Some(n.parse::<u32>().ok().filter(|n| *n > 0).ok_or(USAGE)?)
        }
        _ => return Err(USAGE.into()),
    };
    Ok((execute, watch))
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--help"] {
        println!("{USAGE}");
        return Ok(());
    }
    if args.len() < 2 {
        return Err(USAGE.into());
    }
    let (execute, watch) = options(&args[2..])?;
    if args[0] == "storage" {
        let task = storage::Storage::load(&args[1], execute)?;
        return repeat(watch, || task.run());
    }
    let job = match args[0].as_str() {
        "fee" => Job::Fee,
        "liquidation" => Job::Liquidation,
        _ => return Err(USAGE.into()),
    };
    let path = env::var("STELLAR_LOCAL_STATE_PATH").map_err(|_| USAGE.to_owned())?;
    let read = |path: &str| fs::read(path).map_err(|e| format!("{path} · {e}"));
    let state = serde_json::from_slice(&read(&path)?).map_err(|e| e.to_string())?;
    let policy: Policy = serde_json::from_slice(&read(&args[1])?).map_err(|e| e.to_string())?;
    let keeper = Keeper::new(&state, policy)?;
    let p = keeper.policy();
    if !p.account.starts_with('G') {
        return Err("CLI 실행 계정은 G 주소여야 함".into());
    }
    repeat(watch, || {
        if execute {
            let key = stellar()
                .args(["keys", "public-key", &p.source])
                .output()
                .map_err(|e| e.to_string())?;
            if !key.status.success() || String::from_utf8_lossy(&key.stdout).trim() != p.account {
                return Err("서명 별칭과 실행 계정 불일치".into());
            }
        }
        let mut cli = LocalCli {
            source: if execute { &p.source } else { &p.account },
            execute,
        };
        let results = keeper.scan(&mut cli, job, execute);
        if results.is_empty() {
            return Err("이 작업에 활성화한 마켓이 없음".into());
        }
        println!(
            "{}",
            serde_json::json!({"job":args[0],"execute":execute,"results":results})
        );
        if results.iter().any(|r| r["status"] == "error") {
            return Err("일부 마켓 처리 실패".into());
        }
        Ok(())
    })
}

fn repeat(watch: Option<u32>, mut scan: impl FnMut() -> Result<()>) -> Result<()> {
    loop {
        scan()?;
        let Some(seconds) = watch else { return Ok(()) };
        std::thread::sleep(std::time::Duration::from_secs(u64::from(seconds)));
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::RPC;
    use radius_keepers::PASSPHRASE;
    use serde_json::json;
    #[test]
    fn watch_does_not_enable_submission() {
        assert_eq!(options(&[]).unwrap(), (false, None));
        assert_eq!(
            options(&["--watch".into(), "60".into()]).unwrap(),
            (false, Some(60))
        );
        assert_eq!(
            options(&["--execute".into(), "--watch".into(), "60".into()]).unwrap(),
            (true, Some(60))
        );
        assert!(options(&["--watch".into(), "0".into()]).is_err());
        assert!(options(&["--send".into()]).is_err());
    }

    #[test]
    fn standalone_and_read_only_are_explicit() {
        let mut cli = LocalCli {
            source: "local",
            execute: false,
        };
        assert!(cli.command("M", "collect_fees", &json!({}), true).is_err());
        for execute in [false, true] {
            cli.execute = execute;
            let cmd = cli
                .command(
                    "R",
                    "preview_liquidation",
                    &json!({"market":"M","request":{"max_cash":"9090"}}),
                    false,
                )
                .unwrap();
            let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
            for pair in [
                ["--rpc-url", RPC],
                ["--network-passphrase", PASSPHRASE],
                ["--send", "no"],
                ["--request", r#"{"max_cash":"9090"}"#],
            ] {
                assert!(args.windows(2).any(|a| a == pair));
            }
        }
        assert!(cli.command("R", "transfer", &json!({}), true).is_err());
        assert!(cli
            .command("R", "liquidate", &json!({}), true)
            .unwrap()
            .get_args()
            .any(|s| s == "yes"));
    }
}
