// 토큰 최소 단위와 표시 수량을 분리한다. Number로 큰 금액을 변환하지 않는다.
export function units(value, decimals = 7, {allowZero=false}={}) {
  if (!Number.isInteger(decimals) || decimals < 0 || decimals > 18) throw new Error('지원하지 않는 소수점 정밀도입니다.');
  const text=String(value);
  if (!new RegExp(`^(0|[1-9]\\d*)${decimals ? `(\\.\\d{1,${decimals}})?` : ''}$`).test(text)) throw new Error(`수량은 양수 소수점 ${decimals}자리 이내로 입력하세요.`);
  const [whole,fraction='']=text.split('.');
  const n=BigInt(whole)*10n**BigInt(decimals)+BigInt(fraction.padEnd(decimals,'0')||'0');
  if((!allowZero && n===0n) || n>(1n<<127n)-1n) throw new Error('수량 범위를 확인하세요.');
  return n;
}
export function formatAmount(value, decimals=7) {
  if(value===undefined||value===null)return '—';
  try {
    const n=BigInt(String(value)),sign=n<0n?'-':'',abs=n<0n?-n:n,scale=10n**BigInt(decimals);
    const fraction=(abs%scale).toString().padStart(decimals,'0').replace(/0+$/,'');
    return sign+(abs/scale).toLocaleString('en-US')+(fraction?'.'+fraction:'');
  } catch { return '—'; }
}
export function valueDecimals(key, market) {
  if(key==='lenderShares')return market?.shareDecimals ?? 7;
  if(['collateral','recorded','free','holderCollateral','allocation'].includes(key))return market?.collateralDecimals ?? 7;
  return market?.assetDecimals ?? 7;
}
