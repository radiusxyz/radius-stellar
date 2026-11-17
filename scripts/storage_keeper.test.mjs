import test from 'node:test';
import assert from 'node:assert/strict';
import {StrKey, xdr, scValToNative} from '@stellar/stellar-sdk';
import {inventory, maintain, policyKey} from './storage_keeper.mjs';
const id = StrKey.encodeContract(Buffer.alloc(32, 1));
const asset = StrKey.encodeContract(Buffer.alloc(32, 2));
const config = () => ({rpc_url: 'https://example.invalid', network_passphrase: 'test', threshold: 100, extend_to: 500,
  contracts: [{id, wasm_hash: '11'.repeat(32), lending_assets: [asset], collateral_assets: [{asset, depths: [1, 2, 3]}]}]});
function mock(c, initial) {
  const states = new Map(inventory(c).map(t => [t.key.toXDR('base64'), initial]));
  const calls = [];
  return {states, calls, server: {
    getNetwork: async () => ({passphrase: 'test'}),
    getLedgerEntries: async key => {
      const ttl = states.get(key.toXDR('base64'));
      return {latestLedger: 1000, entries: ttl === null ? [] : [{key, liveUntilLedgerSeq: 1000 + ttl}]};
    },
  }, command: async (action, target) => {
    calls.push(action);
    states.set(target.key.toXDR('base64'), action === 'restore' ? 10 : 500);
  }};
}
// 코드·instance와 등록된 모든 정책/LTV 키를 빠짐없이 포함한다.
test('inventory includes code instance lending collateral and all configured LTV keys', () => {
  assert.equal(inventory(config()).length, 7);
  assert.deepEqual(scValToNative(xdr.ScVal.fromXDR(policyKey('Ltv', asset, 2), 'base64')), ['Ltv', asset, 2]);
  const c = config(); c.contracts.push(c.contracts[0]); assert.equal(inventory(c).length, 7);
});
// 기본 점검 모드에서는 아카이브가 있어도 비용이 드는 명령을 실행하지 않는다.
test('check mode reports missing entries without submitting transactions', async () => {
  const c = config(), m = mock(c, null);
  const report = await maintain(c, m);
  assert.equal(report.ok, false); assert.equal(m.calls.length, 0);
  assert.ok(report.results.every(r => r.status === 'restore_required_or_missing'));
});
test('healthy entries require no transactions', async () => {
  const c = config(), m = mock(c, 200);
  assert.equal((await maintain(c, {...m, execute: true})).ok, true);
  assert.equal(m.calls.length, 0);
});
// 복원 → 연장 → RPC 재확인 순서를 검증한다. 실제 네트워크 아카이브 검증과 구분한다.
test('missing entries restore then extend, active low TTL only extends', async () => {
  for (const initial of [null, 50]) {
    const c = config(), m = mock(c, initial);
    assert.equal((await maintain(c, {...m, execute: true})).ok, true);
    assert.equal(m.calls.filter(x => x === 'restore').length, initial === null ? 7 : 0);
    assert.equal(m.calls.filter(x => x === 'extend').length, 7);
    if (initial === null) assert.deepEqual(m.calls.slice(0, 2), ['restore', 'extend']);
  }
});
// 한 키 복원 실패 시 다른 키의 유지보수는 계속하며 전체 성공으로 보고하지 않는다.
test('failed restoration is surfaced while other entries continue', async () => {
  const c = config(), m = mock(c, null);
  let n = 0;
  const report = await maintain(c, {...m, execute: true, command: async (...args) => {
    if (++n === 1) throw Error('insufficient balance');
    return m.command(...args);
  }});
  assert.equal(report.ok, false); assert.equal(report.results[0].status, 'failed');
  assert.equal(report.results.filter(r => r.status === 'maintained').length, 6);
});
test('successful command without actual TTL extension fails verification', async () => {
  const c = config(), m = mock(c, 50);
  assert.equal((await maintain(c, {...m, execute: true, command: async () => {}})).ok, false);
});
test('network mismatch and invalid inventory reject before signing', async () => {
  const c = config(), m = mock(c, 50);
  m.server.getNetwork = async () => ({passphrase: 'wrong'});
  await assert.rejects(maintain(c, {...m, execute: true}), /네트워크/);
  assert.equal(m.calls.length, 0);
  c.threshold = c.extend_to;
  assert.throws(() => inventory(c));
});
