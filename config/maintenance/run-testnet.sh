#!/bin/bash
# launchd가 설치 디렉터리에서 시작함. CLI 키 별칭만 전달하고 개인키를 읽지 않음
set -eu
umask 077
cd "$(dirname "$0")"
export PATH="$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"
: "${KEEPER_SOURCE:?missing Testnet key alias}" "${KEEPER_PAYER:?missing public key}"
alert() {
    echo "$(date -u +%FT%TZ) $1" > incident.log
    logger -t xyz.radius.storage-testnet "$1" || true
}
trap 'alert "Keeper interrupted, check the latest report and lock"; exit 1' INT TERM
if ! jq -e '.network_passphrase=="Test SDF Network ; September 2015" and
             .rpc_url=="https://soroban-testnet.stellar.org" and
             .threshold==100000 and .extend_to==500000 and
             (.discovery.max_targets > 0 and .discovery.max_targets <= 300)' storage.json >/dev/null ||
   [[ $(stellar keys public-key "$KEEPER_SOURCE") != "$KEEPER_PAYER" ]]; then
    alert "Testnet settings or payer mismatch"
    exit 1
fi
if [[ -f last-success.json && $(( $(date +%s) - $(stat -f %m last-success.json) )) -gt 25200 ]]; then
    alert "Last successful run is over seven hours old"
fi
for attempt in 1 2 3; do
    if balance=$(curl -fsS --max-time 20 "https://horizon-testnet.stellar.org/accounts/$KEEPER_PAYER" |
        jq -er '.balances[] | select(.asset_type=="native") | .balance | tonumber'); then
        # 점검 시작 시 비용 계정 잔액을 검사함. 개별 거래의 수수료 상한은 아님
        if ! jq -en --argjson b "$balance" '$b >= 9000' >/dev/null; then
            alert "Testnet fee reserve below 9000 XLM"
            exit 1
        fi
        if ./radius-keepers storage storage.json --execute > latest.tmp &&
            jq -e '.ok == true and .mode == "execute"' latest.tmp >/dev/null; then
            mv latest.tmp last-success.json
            jq -c --argjson attempt "$attempt" --argjson balance "$balance" \
                '{checked_at,ok,attempt:$attempt,balance:$balance,discovery,maintained:[.results[]|select(.status=="maintained")]}' last-success.json >> runs.jsonl
            exit 0
        fi
    fi
    alert "Testnet Storage Keeper failed on attempt $attempt"
    # 매번 원장을 다시 조회함. 서명된 거래를 재전송하지 않음
    if [[ $attempt -lt 3 ]]; then sleep $((attempt * 60)); fi
done
exit 1
