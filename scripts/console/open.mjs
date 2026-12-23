// 콘솔 키와 외부 지갑이 동일한 RepoRouter.open 인자와 서명 정책을 사용함
import * as S from '@stellar/stellar-sdk';
import {units} from './amounts.mjs';

export function openArgs(input, market, holder) {
  const decimals = market.collateralDecimals ?? (market.lowerMarket ? 13 : 7);
  const deposit = input.deposit_amount === undefined ? '0' : input.deposit_amount;
  if (typeof deposit !== 'string' && deposit !== 0) throw Error('신규 예치량을 문자열로 입력하세요.');
  return {
    holder, market: market.id,
    deposit_amount: units(deposit, decimals, {allowZero:true}),
    collateral: units(input.amount, decimals, {allowZero:true}),
    principal: units(input.principal, market.assetDecimals ?? 7),
    maturity: BigInt(market.maturity)
  };
}

// 최초·추가 차입 모두 마켓이 계산한 전체 P2를 읽음. 다른 계약의 이벤트나 실패한 호출은 제외함
export function previewFromEvents(sim, args) {
  const matches=[];
  for (const diagnostic of sim.events ?? []) {
    const event=diagnostic.event();
    if (!diagnostic.inSuccessfulContractCall() || event.type().name!=='contract'
      || !event.contractId() || S.StrKey.encodeContract(event.contractId())!==args.market) continue;
    const body=event.body().v0();
    if (body.topics().length!==1 || S.scValToNative(body.topics()[0])!=='position_opened') continue;
    matches.push(S.scValToNative(body.data()));
  }
  const [opened]=matches;
  if (matches.length!==1 || opened?.holder!==args.holder || opened.p1!==args.principal
    || opened.maturity!==args.maturity || typeof opened.p2!=='bigint' || opened.p2<args.principal)
    throw Error('시뮬레이션에서 입력과 일치하는 만기 상환액을 확인할 수 없습니다.');
  return {market:args.market, ledger:sim.latestLedger, principal:opened.p1, maturity:opened.maturity, p2:opened.p2};
}

// 외부 지갑이 승인한 거래의 본문, 네트워크, 보유자, 서명 수를 제출 직전에 검사함
export function verifySignedOpen(unsigned, signedXdr) {
  const tx = S.TransactionBuilder.fromXDR(signedXdr, S.Networks.TESTNET);
  if (!(tx instanceof S.Transaction) || !tx.hash().equals(unsigned.hash()))
    throw Error('준비한 개설 거래와 서명한 거래가 일치하지 않습니다.');
  if (Number(tx.timeBounds.maxTime) <= Date.now()/1000) throw Error('개설 거래 서명 시간이 만료되었습니다.');
  if (tx.signatures.length !== 1 || !S.Keypair.fromPublicKey(unsigned.source).verify(tx.hash(),tx.signatures[0].signature()))
    throw Error('보유자 서명 1개가 필요합니다.');
  return tx;
}
