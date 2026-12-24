// 저장된 Testnet 영수증의 대상·금액·기간을 오프라인에서 대조함
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Address, Contract, Networks, xdr, scValToNative } from '@stellar/stellar-sdk';

const data = JSON.parse(readFileSync(new URL('./testnet-evidence.json', import.meta.url)));
const { maintenanceReceipts, legacySimulation, legacyRestored, preExtension, postExtension } = data;

test('복원 요청 키와 활성화된 키의 수, 전후 장부가 일치함', () => {
  const [tx] = maintenanceReceipts;
  assert.equal(tx.op, 'restoreFootprint');
  assert.equal(tx.successful, true);
  assert(legacySimulation.ledger < tx.ledger && tx.ledger <= legacyRestored.ledger);
  assert.equal(new Set(tx.keys).size, 18);
  assert.deepEqual(new Set(tx.keys), new Set(legacySimulation.archived));
  assert.deepEqual(legacyRestored.archived, []);
  assert.equal(legacyRestored.liveUntil.length, tx.keys.length);
  assert(legacyRestored.liveUntil.every(n => n > legacyRestored.ledger));
  assert.deepEqual(legacySimulation.snapshot, legacyRestored.snapshot);
  const s = legacyRestored.snapshot;
  assert.equal(s.due, s.debt);
  assert.equal(s.supply, String(BigInt(s.lenderShares) + BigInt(s.successorShares) + BigInt(s.lockedShares)));
  assert.equal(BigInt(s.assets), BigInt(s.cash) + BigInt(s.debt));
});

test('계약 주소와 코드 해시, 연장 거래의 원장 키 및 수량을 대조함', () => {
  assert.equal(data.network, Networks.TESTNET);
  const owners = {
    repo_market: data.market.id, lending_vault: data.market.vault,
    collateral_vault: data.collateralVault,
    permission_adapter: data.permissionAdapter,
  };
  const targets = new Map();
  const expected = new Set();
  for (const [name, address] of Object.entries(owners)) {
    expected.add(new Contract(address).getFootprint().toXDR('base64'));
    if (data.wasm[name]) {
      const hash = Buffer.from(data.wasm[name], 'hex');
      expected.add(xdr.LedgerKey.contractCode(new xdr.LedgerKeyContractCode({ hash })).toXDR('base64'));
    }
  }
  for (const tx of maintenanceReceipts.slice(1)) {
    assert.equal(tx.successful, true);
    assert.equal(tx.op, 'extendFootprintTtl');
    assert.equal(tx.keys.length, 1);
    const [raw] = tx.keys;
    if (expected.delete(raw)) continue;
    const entry = xdr.LedgerKey.fromXDR(raw, 'base64').contractData();
    const owner = Address.fromScAddress(entry.contract()).toString();
    const [tag] = scValToNative(entry.key());
    const name = Object.keys(owners).find(n => owners[n] === owner);
    targets.set(name + '.' + tag, tx.ledger);
  }
  assert.equal(expected.size, 0);
  assert.equal(targets.size, 10);
  assert.equal(maintenanceReceipts.length, 18);
  for (const [name, pre] of Object.entries(preExtension.keys)) {
    const post = postExtension.keys[name];
    assert.deepEqual(pre.value, post.value);
    assert(post.liveUntil >= pre.liveUntil);
    if (targets.has(name)) {
      assert.equal(post.liveUntil, targets.get(name) + data.config.extend_to);
      targets.delete(name);
    }
  }
  assert.equal(targets.size, 0);
  assert.equal(postExtension.keys['lending_vault.Balance'].value, '100000000000000');
  assert.equal(postExtension.keys['lending_vault.Debt'].value, data.market.position.due);
  assert.equal(postExtension.keys['collateral_vault.Accounting'].value.allocations[0].market, data.market.id);
});

test('공개 Testnet 승인 기록의 수명 연장은 차입 자격을 갱신하지 않음', () => {
  const [valid, expired] = data.approval;
  const until = Number(postExtension.keys['permission_adapter.Approval'].value);
  assert.equal(valid.until, until);
  assert.equal(expired.until, until);
  assert(valid.at < until && expired.at > until);
  assert.equal(valid.approved, true);
  assert.equal(expired.approved, false);
  assert(expired.ledger < postExtension.keys['permission_adapter.Approval'].liveUntil);
  assert(data.launchd.every(run => run.ok && run.discovery.open_positions === 1 && run.maintained.length === 0));
});
