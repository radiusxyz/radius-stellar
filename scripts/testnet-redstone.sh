#!/usr/bin/env bash
# Read-only simulation against documented RedStone Testnet dedicated feeds.
set -euo pipefail
KEY_WALLET="${KEY_WALLET:-p0Borrower}"
case "${1:-BTC}" in
  BTC) FEED=CA4ANRUJLWRNEY6JT46LP2O7YM2R7HJWYWWIQUPW3WQEYXTV7GHIPC3L ;;
  ETH) FEED=CBCT7A5D5SBYUNXYD223N7ODZGENYJPEK32XNVWM3DJ4YFIWQGZUHWIM ;;
  *) echo 'Usage: KEY_WALLET=p0Borrower bash scripts/testnet-redstone.sh BTC|ETH' >&2; exit 1 ;;
esac
for METHOD in feed_id decimals read_price_and_timestamp; do
  stellar contract invoke --source-account "$KEY_WALLET" --network testnet \
    --id "$FEED" --send=no -- "$METHOD"
done
