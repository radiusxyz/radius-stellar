#!/bin/bash
# 이 배포의 Testnet 전용 launchd 작업을 최초 1회 설치함
set -euo pipefail
umask 077
cd "$(dirname "$0")/../.."
name=xyz.radius.storage-testnet
home="$HOME/Library/Application Support/$name"
plist="$HOME/Library/LaunchAgents/$name.plist"
cfg=${1:?pass the validated storage.json path}
payer=$(stellar keys public-key radius-ttl-testnet)
[[ $payer == GCMEOYFB5DOGBYDXSZXDHFACOXGKYREDFS6TAZEHCMWS5N435FCPEQAD ]]
[[ ! -e "$home" && ! -e "$plist" && -x target/release/radius-keepers ]]
jq -e '.ok==true and .discovery.targets>0' "$cfg.status.json" >/dev/null
mkdir -p "$HOME/Library/LaunchAgents" "$home"
install -m 700 target/release/radius-keepers config/maintenance/run-testnet.sh "$home/"
install -m 600 "$cfg" "$home/storage.json"
install -m 600 "$cfg.discovery.json" "$home/storage.json.discovery.json"
python3 - "$name" "$home" "$plist" "$payer" <<'PY'
import plistlib, sys
name, home, path, payer = sys.argv[1:]
with open(path, 'xb') as file:
    plistlib.dump(dict(Label=name, ProgramArguments=[home+'/run-testnet.sh'],
        WorkingDirectory=home, RunAtLoad=True,
        StartCalendarInterval=[dict(Hour=h, Minute=5) for h in (3,9,15,21)],
        EnvironmentVariables=dict(KEEPER_SOURCE='radius-ttl-testnet',KEEPER_PAYER=payer),
        StandardOutPath=home+'/stdout.log',StandardErrorPath=home+'/stderr.log'),file)
PY
plutil -lint "$plist"
launchctl bootstrap "gui/$(id -u)" "$plist"
