#!/usr/bin/env bash
# Standalone 원장 전용. 공개적으로 재현 가능한 개발 계정만 사용함.
set -euo pipefail
umask 077
export LC_ALL=C

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
modules=(collateral_vault collateral_vault_factory lending_vault permission_adapter
         participant_registry fixed_price_adapter repo_router repo_market market_factory
         protocol_config market_registry nav_oracle local_nav)
order=(market_registry protocol_config permission_adapter participant_registry repo_router
       fixed_price_adapter collateral_vault_factory local_nav nav_oracle market_factory)

fail() {
    echo "$*" >&2
    exit 1
}

wasm_path() {
    if [[ $1 == local_nav ]]; then
        echo "mocks/local_nav/target/wasm32v1-none/release/local_nav.wasm"
    else
        echo "artifacts/radius_$1.wasm"
    fi
}

for tool in stellar jq curl shasum; do
    command -v "$tool" >/dev/null || fail "Missing $tool"
done
for name in "${modules[@]}"; do
    if [[ $name != local_nav && ! -s $(wasm_path "$name") ]]; then
        fail "Missing $(wasm_path "$name"). Run make build in radius-stellar."
    fi
done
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

rpc() {
    local params=${2:-'{}'}
    curl -fsS --max-time 15 -H 'Content-Type: application/json' \
        --data "$(jq -cn --arg method "$1" --argjson params "$params" \
            '{jsonrpc:"2.0",id:1,$method,$params}')" "$STELLAR_RPC_URL" |
        jq -e '.result // error("Stellar RPC error")'
}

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
sha256() { shasum -a 256 | cut -d' ' -f1; }
digest() { printf '%s' "$1" | sha256; }
demo_key() {
    digest "repo-market/standalone/v1/$1" | jq -R '{private_key_ed25519:.}' | stellar strkey encode --quiet
}
salt() { digest "repo-local-v1:$1"; }
issuer_key=$(demo_key Deployer)
lender_key=$(demo_key alice)
borrower_key=$(demo_key bob)
issuer=$(stellar keys public-key "$issuer_key")
lender=$(stellar keys public-key "$lender_key")
borrower=$(stellar keys public-key "$borrower_key")

# 기존 v2 주소록 및 중단된 배포의 fingerprint를 위해 순서를 보존함.
contracts='{}'
for name in "${order[@]}"; do
    id=$(stellar contract id wasm --source-account "$issuer" --salt "$(salt "$name")")
    contracts=$(jq -c --arg name "$name" --arg id "$id" '.[$name]=$id' <<<"$contracts")
done
cash=$(stellar contract id asset --asset "USDC:$issuer")
collateral=$(stellar contract id asset --asset "WTGXX:$issuer")
usdm1=$(stellar contract id asset --asset "USDM1:$issuer")
contracts=$(jq -c --arg collateral "$collateral" --arg cash "$cash" --arg usdm1 "$usdm1" \
    '. + {$collateral,$cash,$usdm1}' <<<"$contracts")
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

CARGO_TARGET_DIR="$root/mocks/local_nav/target" stellar contract build --manifest-path mocks/local_nav/Cargo.toml
hashes='{}'
for name in "${modules[@]}"; do
    hash=$(sha256 < "$(wasm_path "$name")")
    hashes=$(jq -c --arg name "$name" --arg hash "$hash" '.[$name]=$hash' <<<"$hashes")
done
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

record() {
    jq --arg step "$1" --argjson value "$2" '.[$step]=$value' "$journal" > "$journal.tmp"
    mv "$journal.tmp" "$journal"
}

# 전송 직전에 서명한 XDR과 해시를 보관함. 재시작 시 같은 거래만 재전송함.
submit() {
    local step=$1 signer=$2 previous tx signed hash status
    shift 2
    previous=$(jq -c --arg step "$step" '.[$step]' "$journal")
    if [[ $previous == true ]]; then return; fi
    if [[ $previous == null ]]; then
        tx=$(STELLAR_ACCOUNT="$signer" stellar "$@")
        if [[ $1 == contract ]]; then
            tx=$(STELLAR_ACCOUNT="$signer" stellar tx simulate <<<"$tx")
        fi
        signed=$(STELLAR_SIGN_WITH_KEY="$signer" stellar tx sign --quiet <<<"$tx")
        hash=$(stellar tx hash <<<"$signed")
        record "$step" "$(jq -cn --arg hash "$hash" --arg signed "$signed" '{$hash,$signed}')"
    else
        # 이전 JS 배포기가 남긴 미확정 단계에는 해시만 있음.
        hash=$(jq -r 'if type=="string" then . else .hash end' <<<"$previous")
        signed=$(jq -r 'if type=="object" then .signed else "" end' <<<"$previous")
    fi
    local attempt
    for attempt in {1..30}; do
        status=$(rpc getTransaction "$(jq -cn --arg hash "$hash" '{$hash}')" | jq -r .status)
        case "$status" in
            SUCCESS) record "$step" true; echo "✓ $step"; return ;;
            FAILED) record "$step" null; fail "$step failed: $hash" ;;
            NOT_FOUND)
                if [[ $attempt == 1 && -n $signed ]]; then
                    stellar tx send --quiet <<<"$signed" >/dev/null || echo "Checking $step ($hash)" >&2
                fi ;;
            *) fail "$step: unexpected transaction status $status" ;;
        esac
        sleep 1
    done
    fail "$step pending: $hash"
}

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
submit asset-collateral "$issuer_key" contract asset deploy --build-only --asset "WTGXX:$issuer"
submit asset-cash "$issuer_key" contract asset deploy --build-only --asset "USDC:$issuer"
submit asset-usdm1 "$issuer_key" contract asset deploy --build-only --asset "USDM1:$issuer"
for name in "${modules[@]}"; do
    submit "upload-$name" "$issuer_key" contract upload --build-only --optimize=false --wasm "$(wasm_path "$name")"
done

contract_id() { jq -er --arg name "$1" '.[$name]' <<<"$contracts"; }
wasm_hash() { jq -er --arg name "$1" '.[$name]' <<<"$hashes"; }
deploy() {
    local name=$1
    shift
    submit "deploy-$name" "$issuer_key" contract deploy --build-only \
        --wasm "$(wasm_path "$name")" --optimize=false --salt "$(salt "$name")" -- "$@"
}

factory=$(contract_id market_factory)
vault=$(contract_id collateral_vault_factory)
participants=$(contract_id participant_registry)
router=$(contract_id repo_router)
assets=$(jq -cn --arg w "$collateral" --arg c "$cash" --arg u "$usdm1" '[$w,$c,$u]')
deploy market_registry --admin_address "$issuer" --factory_delay 60
deploy protocol_config --admin_address "$issuer" --max_depth 3
deploy permission_adapter --updater "$issuer"
deploy participant_registry --admin "$issuer" --factory "$factory" --permission_adapter "$(contract_id permission_adapter)"
deploy repo_router --factory "$factory" --registry "$participants" --vault_factory "$vault"
deploy fixed_price_adapter --config "$(jq -cn --arg factory "$factory" --argjson assets "$assets" '{$factory,$assets}')"
deploy collateral_vault_factory --wasm_hash "$(wasm_hash collateral_vault)" --router "$router" --market_factory "$factory"
deploy local_nav --admin "$issuer" --collateral "$collateral"
deploy nav_oracle --owner "$issuer" --collateral "$collateral" --initial_source "$(contract_id local_nav)" --source_delay 60
deploy market_factory --router "$router" --registry "$participants" --vault_factory "$vault" \
    --protocol_config "$(contract_id protocol_config)" --market_registry "$(contract_id market_registry)" \
    --market_hash "$(wasm_hash repo_market)" --vault_hash "$(wasm_hash lending_vault)" --base_assets "$assets"

invoke() {
    local step=$1 name=$2
    shift 2
    submit "$step" "$issuer_key" contract invoke --build-only --id "$(contract_id "$name")" -- "$@"
}
invoke policy-max-term protocol_config set_max_term --max_term 31536000
invoke policy-max-apr protocol_config set_max_apr --max_apr 10000
# 기초 마켓의 유예 기간 범위 10분~30일, 대여자 우선 기간 1일
invoke policy-grace protocol_config set_grace_period_bounds --min 600 --max 2592000
invoke policy-lender-priority protocol_config set_lender_priority_period --period 86400
for asset in "$cash" "$usdm1"; do
    suffix=""
    if [[ $asset == "$usdm1" ]]; then suffix="-usdm1"; fi
    invoke "policy-lending$suffix" protocol_config set_lending_asset --asset "$asset" \
        --policy '{"min_debt":"1000000","day_count_basis":360}'
done
profile=$(jq -cn --arg collateral_vault_factory "$vault" --arg price_adapter "$(contract_id fixed_price_adapter)" \
    --arg participants "$participants" '{$collateral_vault_factory,$price_adapter,$participants,liquidation_discount_bps:200}')
invoke policy-collateral protocol_config set_collateral --asset "$collateral" --profile "$profile"
nav=$(jq -cn --arg adapter "$(contract_id nav_oracle)" '{$adapter,floor:"9500000"}')
invoke policy-nav protocol_config set_nav_policy --asset "$collateral" --policy "$nav"
depth=1
for limit in 9200 8500 7800; do
    invoke "policy-ltv-$depth" protocol_config set_borrow_ltv --asset "$collateral" --depth "$depth" --ltv_bps "$limit"
    depth=$((depth+1))
done
for role in lender borrower; do
    user=$(jq -r --arg role "$role" '.accounts[$role]' <<<"$book")
    # 두 계정 모두 차입자로 전환할 수 있도록 담보 승인만 준비함
    invoke "permission-$role-collateral" permission_adapter set_approval \
        --participant "$user" --asset "$collateral" --valid_until 18446744073709551615
done
invoke approve-factory market_registry bootstrap_factory --factory "$factory"
jq . <<<"$book" > "$state.tmp"
mv "$state.tmp" "$state"
echo "Stellar Local ready $state"
