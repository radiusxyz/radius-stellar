#!/usr/bin/env bash
# Read-only simulation against documented RedStone Testnet dedicated feeds.
# 공개 Testnet의 BTC·ETH 전용 데모 피드를 읽기 전용으로 시뮬레이션한다.
set -euo pipefail
# 호출 출처로 사용할 로컬 키 별칭이다. 환경변수로 바꿀 수 있다.
KEY_WALLET="${KEY_WALLET:-p0Borrower}"
# 인자로 BTC 또는 ETH 피드 주소를 선택한다. WTGX 가격 지원을 확인하는 스크립트는 아니다.
case "${1:-BTC}" in
  BTC) FEED=CA4ANRUJLWRNEY6JT46LP2O7YM2R7HJWYWWIQUPW3WQEYXTV7GHIPC3L ;;
  ETH) FEED=CBCT7A5D5SBYUNXYD223N7ODZGENYJPEK32XNVWM3DJ4YFIWQGZUHWIM ;;
  *) echo 'Usage: KEY_WALLET=p0Borrower bash scripts/testnet-redstone.sh BTC|ETH' >&2; exit 1 ;;
esac
# 피드 ID·소수 자릿수·가격과 시각을 조회한다. --send=no이므로 거래를 제출하지 않는다.
for METHOD in feed_id decimals read_price_and_timestamp; do
  stellar contract invoke --source-account "$KEY_WALLET" --network testnet \
    --id "$FEED" --send=no -- "$METHOD"
done
