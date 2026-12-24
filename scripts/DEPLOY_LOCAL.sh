#!/usr/bin/env bash
# Standalone 원장 전용. 공개적으로 재현 가능한 개발 계정만 사용함.
set -euo pipefail
umask 077
export LC_ALL=C

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
# shellcheck source=scripts/deploy_steps.sh
source scripts/deploy_steps.sh

check_tools
if [[ ${1:-} == --check ]]; then
    stellar --version
    exit 0
fi

[[ ${STELLAR_SANDBOX_NETWORK:-} == stellar-local ]] || fail "Expected stellar-local"
state=${STELLAR_LOCAL_STATE_PATH:?Set STELLAR_LOCAL_STATE_PATH}
[[ $state == /*/state.json ]] || fail "Expected an absolute path to state.json"
dir=${state%/*}
journal="$dir/steps.json"
runtime=${STELLAR_LOCAL_RUNTIME:?Set STELLAR_LOCAL_RUNTIME}
case "$runtime" in native|quickstart|external) ;; *) fail "Unknown local runtime" ;; esac

# 외부 설정의 네트워크, 서명 키, RPC 헤더를 로컬 배포에 사용하지 않음.
unset STELLAR_NETWORK STELLAR_ACCOUNT STELLAR_SIGN_WITH_KEY STELLAR_RPC_HEADERS
export STELLAR_NETWORK_PASSPHRASE='Standalone Network ; February 2017'
endpoint=http://127.0.0.1:8000
export STELLAR_RPC_URL="$endpoint/rpc"
export STELLAR_NO_CACHE=true

for attempt in {1..90}; do
    if network=$(rpc getNetwork 2>/dev/null); then
        [[ $(jq -r .passphrase <<<"$network") == "$STELLAR_NETWORK_PASSPHRASE" ]] ||
            fail "Refusing a non-standalone RPC"
        if rpc getHealth 2>/dev/null | jq -e '.status == "healthy"' >/dev/null; then break; fi
    fi
    (( attempt < 90 )) || fail "Stellar Local RPC unavailable"
    sleep 1
done
curl -fsS --max-time 10 "$endpoint/" |
    jq -e --arg pass "$STELLAR_NETWORK_PASSPHRASE" --arg runtime "$runtime" \
        '.network_passphrase == $pass and ((.runtime == "native") == ($runtime == "native"))' \
        >/dev/null || fail "Stellar Local runtime mismatch"

mkdir -p "$dir"
demo_key() {
    digest "repo-market/standalone/v1/$1" | jq -R '{private_key_ed25519:.}' | stellar strkey encode --quiet
}
salt_prefix=repo-local-v1
issuer_key=$(demo_key Deployer)
lender_key=$(demo_key alice)
borrower_key=$(demo_key bob)
issuer=$(stellar keys public-key "$issuer_key")
lender=$(stellar keys public-key "$lender_key")
borrower=$(stellar keys public-key "$borrower_key")

configure_code_admin
[[ $code_admin == "$issuer" ]] || salt_prefix="repo-local-v1:$code_admin"
predict_contracts
account_status=$(curl -sS --max-time 10 -o /dev/null -w '%{http_code}' "$endpoint/accounts/$issuer")
if [[ $account_status == 200 && -f $state ]]; then
    # 기존 원장은 현재 컴파일러로 재빌드하지 않고 저장된 주소와 실제 계약을 검사함.
    jq -e --argjson contracts "$contracts" --arg networkId "$(digest "$STELLAR_NETWORK_PASSPHRASE")" \
        --arg issuer "$issuer" '.version == 2 and .network == "local" and .networkId == $networkId
        and .ready == true and .accounts.issuer == $issuer and .contracts == $contracts' "$state" >/dev/null ||
        fail "Existing deployment does not match this local profile"
    echo "Reusing Stellar Local deployment $state"
    exit 0
fi

build_hashes
book=$(jq -cn --arg networkId "$(digest "$STELLAR_NETWORK_PASSPHRASE")" \
    --arg issuer "$issuer" --arg lender "$lender" --arg borrower "$borrower" \
    --argjson contracts "$contracts" --argjson hashes "$hashes" \
    '{version:2,network:"local",$networkId,accounts:{$issuer,$lender,$borrower},$contracts,$hashes,ready:true}')
fingerprint=$(digest "$(jq -c '{contracts,hashes}' <<<"$book")")

case "$account_status" in
    200) [[ -f $journal ]] || fail "Existing issuer without deployment journal" ;;
    404)
        if [[ ! -f $journal ]] || jq -e '.issuer == true or .accounts == true' "$journal" >/dev/null; then
            jq -n --arg fingerprint "$fingerprint" '{$fingerprint}' > "$journal.tmp"
            mv "$journal.tmp" "$journal"
        fi ;;
    *) fail "Issuer lookup failed (HTTP $account_status)" ;;
esac
jq -e --arg expected "$fingerprint" '.fingerprint == $expected' "$journal" >/dev/null ||
    fail "Deployment changed. Use a fresh standalone ledger."

if [[ $account_status == 404 ]]; then
    if [[ $runtime == native ]]; then
        submit issuer "$(stellar network root-account secret --quiet)" tx new create-account --build-only \
            --destination "$issuer" --starting-balance 100000000000
    else
        curl -fsS --max-time 60 "$endpoint/friendbot?addr=$issuer" >/dev/null
    fi
fi

# 이전 버전은 계정 생성과 잔액 지급을 각각 한 거래로 기록함.
for step in accounts balances; do
    if jq -e --arg step "$step" '.[$step] | type == "string"' "$journal" >/dev/null; then
        submit "$step" "$issuer_key"
    fi
done
if [[ $(jq -r '.accounts' "$journal") != true ]]; then
    for user in "$lender" "$borrower"; do
        submit "account-$user" "$issuer_key" tx new create-account --build-only \
            --destination "$user" --starting-balance 10000000000
    done
    record accounts true
fi
if [[ $(jq -r '.balances' "$journal") != true ]]; then
    for key in "$lender_key" "$borrower_key"; do
        user=$(stellar keys public-key "$key")
        for code in WTGXX USDC USDM1; do
            submit "trust-$user-$code" "$key" tx new change-trust --build-only --line "$code:$issuer"
            submit "fund-$user-$code" "$issuer_key" tx new payment --build-only \
                --destination "$user" --asset "$code:$issuer" --amount 100000000000
        done
    done
    record balances true
fi
deploy_assets
deploy_protocol
for role in lender borrower; do
    user=$(jq -r --arg role "$role" '.accounts[$role]' <<<"$book")
    # 두 계정 모두 차입자로 전환할 수 있도록 담보 승인만 준비함
    invoke "permission-$role-collateral" permission_adapter set_approval \
        --participant "$user" --asset "$collateral" --valid_until 18446744073709551615
done
approve_factory
jq . <<<"$book" > "$state.tmp"
mv "$state.tmp" "$state"
echo "Stellar Local ready $state"
