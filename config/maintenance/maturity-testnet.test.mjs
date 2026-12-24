// #63 공개 Testnet 증빙의 생성 조건, 거래별 시각·금액, 잔액 보존을 오프라인으로 대조함
import {readFileSync} from 'node:fs'
import assert from 'node:assert/strict'
import test from 'node:test'

const proof = JSON.parse(readFileSync(new URL('./maturity-testnet.json', import.meta.url)))
const {receipts, simulations, market, wasm, accounts, before, after} = proof
const tx = step => receipts.find(r => r.step === step)
const args = tx('C-create').args[0]
const deposit = BigInt(tx('C-deposit').args[0])
const rejected = code => 'HostError: Error(Contract, #' + code + ')'
const transfer = (step, sac, from, to, amount) => {
  const matches = tx(step).transfers.filter(t => t.sac === sac && t.from === from && t.to === to)
  assert.deepEqual(matches.map(t => BigInt(t.amount)), [amount], step)
}

test('마켓 생성 조건과 최초 차입 최소액의 경계값을 실제 제출과 구분함', () => {
  assert.equal(proof.network, 'Stellar Testnet')
  assert.equal(Object.keys(wasm).length, 13)
  for (const entry of Object.values(wasm)) assert.match(entry.sha256, /^[a-f0-9]{64}$/)
  assert.equal(new Set(receipts.map(t => t.hash)).size, 10)
  for (const row of receipts) {
    assert.equal(row.status, 'SUCCESS')
    assert.match(row.hash, /^[a-f0-9]{64}$/)
  }
  assert.deepEqual(tx('C-create').value, [wasm.repo_market.id, wasm.lending_vault.id])
  assert.equal(market.id, wasm.repo_market.id)
  assert.equal(market.vault, wasm.lending_vault.id)
  assert.equal(args.asset, proof.cash)
  assert.equal(args.collateral, proof.collateral)
  assert.equal(args.maturity, market.maturity)
  assert.equal(args.designated_borrower, accounts.borrower)
  assert.equal(args.lender, accounts.lender)
  assert.equal(tx('C-create').contract, wasm.market_factory.id)
  assert.equal(tx('C-create').args[1], 1)
  for (const [field, nums, cap] of [
    ['borrow_ltv', [0,1,9199,9200,9201,9500,10001], 9200],
    ['min_first_draw_bps', [0,1,9999,10000,10001], 10000],
    ['apr', [0,1,10000,10001], 10000],
  ]) {
    for (const n of nums) assert.equal(simulations[field+'-'+n].result, n>0 && n<=cap ? 'OK' : rejected(101))
  }
  assert.equal(simulations['below-minimum'].result, rejected(100))
  assert.equal(simulations['above-minimum'].result, 'OK')
  const minimum = (deposit * BigInt(args.min_first_draw_bps) + 9999n) / 10000n
  assert.equal(minimum, 10000001n)
  assert.equal(BigInt(tx('C-open').args[4]), minimum)
})

test('실제 개설 시각별 ACT/360 단리와 만기 이후 상환·수수료를 대조함', () => {
  const maturity = BigInt(args.maturity)
  const denominator = 10000n * 360n * 86400n
  let principal = 0n, weighted = 0n
  for (const step of ['C-open','C-add']) {
    const draw = tx(step)
    assert.equal(draw.contract, wasm.repo_router.id)
    assert.equal(draw.args[1], market.id)
    assert.equal(draw.args[0], accounts.borrower)
    assert.equal(draw.args[5], args.maturity)
    assert.equal(draw.signer, 'borrower')
    const amount = BigInt(draw.args[4])
    assert(BigInt(draw.time) < maturity)
    principal += amount
    weighted += amount * (maturity - BigInt(draw.time))
    transfer(step, proof.cash, market.vault, accounts.borrower, amount)
  }
  const interest = (weighted * BigInt(args.apr) + denominator - 1n) / denominator
  assert.equal(principal, BigInt(market.principal))
  assert.equal(interest, BigInt(market.interest))
  assert.equal(interest / 10n, BigInt(market.fee))
  assert.equal(tx('C-repay').contract, market.id)
  assert.equal(principal + interest, BigInt(market.due))
  assert.equal(BigInt(tx('C-repay').value), principal + interest)
  assert(BigInt(tx('C-repay').time) >= maturity)
  transfer('C-repay', proof.cash, accounts.borrower, market.vault, principal + interest)
  transfer('C-repay', proof.cash, market.vault, accounts.feeRecipient, interest / 10n)
  for (const [name, code] of Object.entries({
    'early-repay':123, 'locked-withdraw':2, 'illiquid-redeem':6,
    'mature-deposit':13, 'mature-open':105, 'duplicate-repay':124,
  })) assert.equal(simulations[name].result, rejected(code))
})

test('담보 반환과 대여 지분 전량 환매 후 채무·할당·수수료·현금 잔액이 일치함', () => {
  const {lender,borrower} = accounts
  const cv = wasm.collateral_vault.id
  const collateral = BigInt(tx('C-open').args[2])
  const interest = BigInt(market.interest)
  const shares = deposit * 1000000n
  const assets = deposit + interest - interest / 10n
  // SEP-56 가상 자산 1과 가상 지분 10^6을 포함해 전량 환매 금액을 내림함
  const received = shares * (assets + 1n) / (shares + 1000000n)
  assert.equal(BigInt(after.quote), received)
  assert.equal(BigInt(tx('C-deposit').value), shares)
  assert.equal(BigInt(tx('C-open').args[3]), collateral)
  assert.deepEqual(tx('C-add').args.slice(2, 4), ['0', '0'])
  transfer('C-deposit', proof.cash, lender, market.vault, deposit)
  transfer('C-open', proof.collateral, borrower, cv, collateral)
  transfer('C-withdraw', proof.collateral, cv, borrower, collateral)
  transfer('C-redeem', proof.cash, market.vault, lender, received)
  assert.equal(BigInt(tx('C-redeem').args[0]), deposit * 1000000n)
  assert.equal(BigInt(tx('C-redeem').value), received)
  assert.equal(BigInt(after.lender), BigInt(before.lender) - deposit + received)
  assert.equal(BigInt(after.borrower), BigInt(before.borrower) - interest)
  assert.equal(after.collateral, before.collateral)
  assert.equal(after.dust, '1')
  for (const key of ['debt','shares','allocation','deferred','cv']) assert.equal(after[key],'0')
})
