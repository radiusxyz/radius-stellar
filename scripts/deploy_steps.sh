# DEPLOY_LOCAL.sh와 DEPLOY_TESTNET.sh가 함께 쓰는 배포 단계. 직접 실행하지 않고 source로 불러옴.
# 호출하는 쪽에서 issuer, issuer_key, salt_prefix, journal과 STELLAR_RPC_URL, STELLAR_NETWORK_PASSPHRASE를 설정함.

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

rpc_options=()
# 거래 확인을 1초 간격으로 시도하는 횟수
confirm_attempts=30

check_tools() {
    for tool in stellar jq curl shasum; do
        command -v "$tool" >/dev/null || fail "Missing $tool"
    done
    local name
    for name in "${modules[@]}"; do
        if [[ $name != local_nav && ! -s $(wasm_path "$name") ]]; then
            fail "Missing $(wasm_path "$name"). Run make build in radius-stellar."
        fi
    done
}

rpc() {
    local params=${2:-'{}'}
    curl -fsS --max-time 15 ${rpc_options[@]+"${rpc_options[@]}"} -H 'Content-Type: application/json' \
        --data "$(jq -cn --arg method "$1" --argjson params "$params" \
            '{jsonrpc:"2.0",id:1,$method,$params}')" "$STELLAR_RPC_URL" |
        jq -e '.result // error("Stellar RPC error")'
}

sha256() { shasum -a 256 | cut -d' ' -f1; }
digest() { printf '%s' "$1" | sha256; }
configure_code_admin() {
    code_admin=${STELLAR_CODE_ADMIN-$issuer}
    [[ $code_admin =~ ^[GC][A-Z2-7]{55}$ ]] && stellar strkey decode "$code_admin" >/dev/null ||
        fail "STELLAR_CODE_ADMIN must be a Stellar G or C address"
}

salt() { digest "$salt_prefix:$1"; }

# 발행자와 salt로 정해지는 주소를 배포 전에 계산함. 기존 v2 주소록의 순서를 보존함.
predict_contracts() {
    local name id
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
}

build_hashes() {
    local name hash
    CARGO_TARGET_DIR="$root/mocks/local_nav/target" stellar contract build --manifest-path mocks/local_nav/Cargo.toml
    hashes='{}'
    for name in "${modules[@]}"; do
        hash=$(sha256 < "$(wasm_path "$name")")
        hashes=$(jq -c --arg name "$name" --arg hash "$hash" '.[$name]=$hash' <<<"$hashes")
    done
}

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
    for ((attempt = 1; attempt <= confirm_attempts; attempt++)); do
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

contract_id() { jq -er --arg name "$1" '.[$name]' <<<"$contracts"; }
wasm_hash() { jq -er --arg name "$1" '.[$name]' <<<"$hashes"; }
deploy() {
    local name=$1
    shift
    submit "deploy-$name" "$issuer_key" contract deploy --build-only \
        --wasm "$(wasm_path "$name")" --optimize=false --salt "$(salt "$name")" -- "$@"
}

invoke() {
    local step=$1 name=$2
    shift 2
    submit "$step" "$issuer_key" contract invoke --build-only --id "$(contract_id "$name")" -- "$@"
}
deploy_assets() {
    submit asset-collateral "$issuer_key" contract asset deploy --build-only --asset "WTGXX:$issuer"
    submit asset-cash "$issuer_key" contract asset deploy --build-only --asset "USDC:$issuer"
    submit asset-usdm1 "$issuer_key" contract asset deploy --build-only --asset "USDM1:$issuer"
}

# 계약을 배포하고 두 네트워크에 같은 정책을 설정함. 팩토리 승인은 호출하는 쪽에서 마지막에 실행함.
deploy_protocol() {
    local name factory vault participants router assets asset suffix profile nav depth limit
    for name in "${modules[@]}"; do
        submit "upload-$name" "$issuer_key" contract upload --build-only --optimize=false --wasm "$(wasm_path "$name")"
    done

    factory=$(contract_id market_factory)
    vault=$(contract_id collateral_vault_factory)
    participants=$(contract_id participant_registry)
    router=$(contract_id repo_router)
    assets=$(jq -cn --arg w "$collateral" --arg c "$cash" --arg u "$usdm1" '[$w,$c,$u]')
    deploy market_registry --admin_address "$issuer" --factory_delay 60
    deploy protocol_config --admin_address "$issuer" --max_depth 3
    deploy permission_adapter --updater "$issuer" --upgrade_admin "$code_admin"
    deploy participant_registry --admin "$issuer" --factory "$factory" --permission_adapter "$(contract_id permission_adapter)"
    deploy repo_router --factory "$factory" --registry "$participants" --vault_factory "$vault"
    deploy fixed_price_adapter --config "$(jq -cn --arg factory "$factory" --argjson assets "$assets" '{$factory,$assets}')"
    deploy collateral_vault_factory --wasm_hash "$(wasm_hash collateral_vault)" --router "$router" --market_factory "$factory"
    deploy local_nav --admin "$issuer" --collateral "$collateral"
    deploy nav_oracle --owner "$code_admin" --collateral "$collateral" --initial_source "$(contract_id local_nav)" --source_delay 60
    deploy market_factory --router "$router" --registry "$participants" --vault_factory "$vault" \
        --protocol_config "$(contract_id protocol_config)" --market_registry "$(contract_id market_registry)" \
        --market_hash "$(wasm_hash repo_market)" --vault_hash "$(wasm_hash lending_vault)" --base_assets "$assets" --code_admin "$code_admin"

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
}

approve_factory() {
    invoke approve-factory market_registry bootstrap_factory --factory "$(contract_id market_factory)"
}
