// V1 저장소 Keeper: 목록의 코드·인스턴스·persistent 키를 복원하고 TTL을 연장한다.
// 기본은 읽기 전용 점검. --execute를 명시해야 트랜잭션을 제출한다.
import {readFile, writeFile, open, unlink} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {execFile} from 'node:child_process';
import {promisify} from 'node:util';
import {Address, StrKey, rpc, xdr} from '@stellar/stellar-sdk';
const exec = promisify(execFile);

// Rust #[contracttype] enum의 키를 정확한 ScVal XDR로 만든다.
export function policyKey(tag, asset, depth) {
  if (!StrKey.isValidContract(asset)) throw Error('자산 SAC 주소가 필요합니다.');
  const values = [xdr.ScVal.scvSymbol(tag), new Address(asset).toScVal()];
  if (depth !== undefined) values.push(xdr.ScVal.scvU32(depth));
  return xdr.ScVal.scvVec(values).toXDR('base64');
}
export function inventory(config) {
  if (!config.rpc_url || !config.network_passphrase) throw Error('RPC와 네트워크 passphrase가 필요합니다.');
  const {threshold, extend_to} = config;
  if (!Number.isInteger(threshold) || !Number.isInteger(extend_to) || threshold <= 0 || threshold >= extend_to || extend_to > 0xffffffff) throw Error('0 < threshold < extend_to <= u32 최댓값이어야 합니다.');
  if (!Array.isArray(config.contracts) || !config.contracts.length) throw Error('관리할 계약 목록이 비어 있습니다.');
  const targets = [];
  const seen = new Set();
  function add(target) {
    const id = target.key.toXDR('base64');
    if (!seen.has(id)) { seen.add(id); targets.push(target); }
  }
  for (const c of config.contracts) {
    if (!StrKey.isValidContract(c.id) || !/^[0-9a-f]{64}$/i.test(c.wasm_hash)) throw Error('계약 주소와 배포 WASM 해시를 정확히 입력하세요.');
    add({label: `${c.id}:code`, key: xdr.LedgerKey.contractCode(new xdr.LedgerKeyContractCode({hash: Buffer.from(c.wasm_hash, 'hex')})), cli: ['--wasm-hash', c.wasm_hash]});
    const dataKey = key => xdr.LedgerKey.contractData(new xdr.LedgerKeyContractData({contract: new Address(c.id).toScAddress(), key, durability: xdr.ContractDataDurability.persistent()}));
    add({label: `${c.id}:instance`, key: dataKey(xdr.ScVal.scvLedgerKeyContractInstance()), cli: ['--id', c.id]});
    const keys = [...(c.keys_xdr ?? [])];
    // 실제로 등록한 정책만 명시한다. 존재하지 않는 키를 자동 생성하지 않는다.
    for (const asset of c.lending_assets ?? []) keys.push(policyKey('Lending', asset));
    for (const profile of c.collateral_assets ?? []) {
      keys.push(policyKey('Collateral', profile.asset));
      for (const depth of profile.depths) {
        if (![1, 2, 3].includes(depth)) throw Error('등록된 LTV 단계는 1~3이어야 합니다.');
        keys.push(policyKey('Ltv', profile.asset, depth));
      }
    }
    for (const encoded of keys) {
      const key = xdr.ScVal.fromXDR(encoded, 'base64');
      add({label: `${c.id}:key:${encoded}`, key: dataKey(key), cli: ['--id', c.id, '--key-xdr', encoded, '--durability', 'persistent']});
    }
  }
  return targets;
}
export async function maintain(config, {server, execute = false, command} = {}) {
  const targets = inventory(config);
  server ??= new rpc.Server(config.rpc_url, {timeout: 30});
  if ((await server.getNetwork()).passphrase !== config.network_passphrase) throw Error('RPC 네트워크가 설정과 다릅니다.');
  const results = [];
  async function remaining(target) {
    const response = await server.getLedgerEntries(target.key);
    const entry = response.entries.find(e => e.key.toXDR('base64') === target.key.toXDR('base64'));
    if (!entry) return null; // 아카이브 또는 잘못된/삭제된 키. 복원 후 반드시 재검증한다.
    if (!Number.isInteger(entry.liveUntilLedgerSeq)) throw Error('TTL 응답이 없습니다.');
    return entry.liveUntilLedgerSeq - response.latestLedger;
  }
  for (const target of targets) {
    try {
      let ttl = await remaining(target);
      if (ttl !== null && ttl > config.threshold) {
        results.push({target: target.label, status: 'healthy', ttl}); continue;
      }
      if (!execute) {
        results.push({target: target.label, status: ttl === null ? 'restore_required_or_missing' : 'extend_required', ttl}); continue;
      }
      if (!command) throw Error('트랜잭션 실행기가 없습니다.');
      if (ttl === null) await command('restore', target);
      await command('extend', target);
      ttl = await remaining(target);
      if (ttl === null || ttl <= config.threshold) throw Error('처리 후 TTL 확인 실패');
      results.push({target: target.label, status: 'maintained', ttl});
    } catch {
      // 한 키의 장애가 다른 키의 연장을 막지 않는다. 실패는 종료 코드와 보고서로 알린다.
      results.push({target: target.label, status: 'failed'});
    }
  }
  return {checked_at: new Date().toISOString(), mode: execute ? 'execute' : 'check', results,
    ok: results.every(r => ['healthy', 'maintained'].includes(r.status))};
}
async function main() {
  const args = process.argv.slice(2);
  const execute = args.includes('--execute');
  const file = args.find(a => !a.startsWith('--'));
  if (!file || args.some(a => a.startsWith('--') && a !== '--execute')) throw Error('사용법: node scripts/storage_keeper.mjs 설정.json [--execute]');
  const config = JSON.parse(await readFile(file, 'utf8'));
  inventory(config); // 네트워크 접속·서명 전에 전체 목록을 검증한다.
  const source = process.env.KEEPER_SOURCE;
  if (execute && (!source || !/^[A-Za-z0-9_-]{1,50}$/.test(source))) throw Error('KEEPER_SOURCE에 Stellar CLI 키 별칭을 지정하세요. 비밀키를 직접 넣지 마세요.');
  const lockPath = `${resolve(file)}.lock`;
  const lock = await open(lockPath, 'wx'); // 같은 설정의 동시 실행·계정 sequence 충돌 방지
  try {
    const report = await maintain(config, {execute, command: async (action, target) => {
      const cli = ['contract', action, ...target.cli, '--rpc-url', config.rpc_url,
        '--network-passphrase', config.network_passphrase, '--source-account', source];
      if (action === 'extend') cli.push('--ledgers-to-extend', String(config.extend_to));
      // shell을 사용하지 않으며 비밀키·CLI 출력을 로그에 남기지 않는다.
      await exec('stellar', cli, {timeout: 120_000, maxBuffer: 1024 * 1024});
    }});
    await writeFile(`${resolve(file)}.status.json`, JSON.stringify(report, null, 2) + '\n');
    console.log(JSON.stringify(report));
    if (!report.ok) process.exitCode = 1;
  } finally { await lock.close(); await unlink(lockPath); }
}
if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch(() => { console.error('Keeper 실패: 설정·RPC·CLI 키·잔액·중복 실행을 확인하세요. 성공 보고서를 갱신하지 못했습니다.'); process.exitCode = 1; });
}
