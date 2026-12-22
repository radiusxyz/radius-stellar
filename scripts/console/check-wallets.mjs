// 읽기 전용. Engine.load()를 호출하지 않아 계정 비밀키를 읽지 않음.
import {readFile} from 'node:fs/promises';
import {pathToFileURL} from 'node:url';
import {Networks,StrKey} from '@stellar/stellar-sdk';
import {Engine} from './engine.mjs';
import {assetIds} from './testnet-assets.mjs';

const load = async path => JSON.parse(await readFile(new URL(path, import.meta.url), 'utf8'));
const profile = await load('../../config/assets/repo-wisdomtree-sandbox.json');
const ids = assetIds(profile);
const names = ['collateral', 'cash', 'usdm1'];
async function get(path) {
  const r = await fetch('https://horizon-testnet.stellar.org' + path, {signal:AbortSignal.timeout(12000)});
  if (!r.ok) throw Error('Horizon ' + r.status + ' ' + path);
  return r.json();
}
async function attempt(label, fn) {
  try { return await fn(); }
  catch (e) {
    console.error(label, e.message.split('\n')[0].slice(0,160));
    process.exitCode = 1;
    return null;
  }
}
export async function checkWallets(addresses) {
  const entries = Object.entries(addresses);
  if (!entries.length || entries.some(([name, pk]) => !name || !StrKey.isValidEd25519PublicKey(pk))) {
    throw Error('Expected named Stellar Testnet public addresses');
  }
  const network = await get('/');
  if (network.network_passphrase !== Networks.TESTNET) throw Error('Expected Stellar Testnet');
  console.log(new Date().toISOString(), 'Testnet', network.history_latest_ledger);
  const engine = new Engine();
  const rpc = await attempt('Testnet RPC', async () => {
    if ((await engine.rpc.getNetwork()).passphrase !== Networks.TESTNET) throw Error('Wrong RPC network');
    return true;
  });
  const contracts = rpc && await attempt('Radius', async () => {
    const {network, contracts:c} = await load('../../out/wtgxx-sandbox-kyc/deployment/state.json');
    if (network !== 'testnet' || names.some(k => c[k] !== ids[k])) throw Error('Testnet asset mismatch');
    if (await engine.read(c.participant_registry,'permission_adapter') !== c.permission_adapter)
      throw Error('PermissionAdapter mismatch');
    const registry = await engine.client(c.participant_registry);
    return {...c, split:typeof registry.is_lender_eligible === 'function'};
  });
  const paused = contracts && await attempt('openings_paused', () =>
    engine.read(contracts.participant_registry, 'openings_paused'));

  const rows = [], history = [];
  for (const [name, who] of Object.entries(addresses)) {
    const [account, ops] = await Promise.all([
      attempt(name, () => get('/accounts/' + who)),
      attempt(name + ' operations', () => get('/accounts/' + who + '/operations?order=desc&limit=50')),
    ]);
    const events = [];
    for (const key of names) {
      const {stellar_code:code, issuer} = profile[key];
      const asset = ids[key];
      const matches = x => x.asset_code === code && x.asset_issuer === issuer;
      const line = account?.balances.find(matches);
      const read = (id, method, args) => attempt([name,code,method].join(' '), () => engine.read(id,method,args));
      // 기존 배포본에서는 해당 Registry가 실제로 적용하는 공통 정책을 그대로 표시함
      const lender = contracts?.split && key !== 'collateral';
      const role = !contracts ? '?' : !contracts.split ? 'Legacy' : lender ? 'Lender' : 'Borrower';
      const [sac, kyc, eligible] = await Promise.all([
        rpc && (!account || line) ? read(asset,'authorized',{id:who}) : null,
        lender ? 'N/A' : contracts && read(contracts.permission_adapter,'is_address_whitelisted',{participant:who,asset}),
        lender ? read(contracts.participant_registry,'is_lender_eligible',{lender:who,cash:asset})
          : contracts && read(contracts.participant_registry,'is_eligible',{who,asset}),
      ]);
      const approved = !account ? '?' : !line ? 'NO LINE' :
        typeof sac !== 'boolean' || typeof line.is_authorized !== 'boolean' ? '?' :
        sac !== line.is_authorized ? 'MISMATCH' : sac ? 'YES' : 'NO';
      const entry = eligible === false || paused === true ? false :
        eligible === true && paused === false ? true : null;
      rows.push({Wallet:name, Asset:code, Role:role, Balance:line?.balance ?? (account ? '-' : '?'),
        Trustline:account ? !!line : '?', Horizon:line?.is_authorized ?? '?', SAC:sac ?? '?',
        Approved:approved, KYC:kyc ?? '?', Eligible:eligible ?? '?', CanEnter:entry ?? '?'});
      if (key === 'usdm1') continue;
      const hits = (ops?._embedded.records ?? []).filter(x => x.transaction_successful && matches(x) &&
        (key === 'cash' ? ((x.type === 'payment' && x.to === who) ||
          (x.type === 'change_trust' && x.trustor === who)) :
          (['set_trust_line_flags','allow_trust'].includes(x.type) && x.trustor === who)));
      for (const x of hits.slice(0,key === 'cash' ? 5 : 1))
        events.push([code,x.type,x.amount ?? x.set_flags_s?.join(',') ?? '',x.created_at,x.transaction_hash].join(' '));
    }
    history.push([name+' '+who, ...events].join('\n'));
  }
  console.log('WTGXX 발행자 보유 승인 |', rows.filter(x=>x.Asset==='WTGXX').map(x=>x.Wallet+' '+x.Approved).join(' · '));
  console.table(rows);
  console.log('Approved = Horizon과 SAC의 온체인 보유 승인 일치 여부 (YES 승인 / NO 미승인 / MISMATCH 불일치 / ? 조회 불가)');
  console.log('Legacy = 이전 배포의 공통 정책 · Lender = 현금 SAC만 검사 · Borrower = 기초 담보 SAC 및 KYC/KYB 검사');
  console.log('KYC = Radius 승인 · Eligible = Registry 자격 · CanEnter = 자격 및 신규 진입 중지 여부 반영');
  console.log('openings_paused', paused ?? '?', '· WisdomTree 웹사이트 내부 승인 상태는 별도임');
  console.log('\n최근 거래 (지갑별 최근 50개 작업 기준)\n' + history.join('\n\n'));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const accounts = JSON.parse(process.env.STELLAR_TESTNET_ACCOUNTS || '[]');
  await checkWallets(Object.fromEntries(accounts.map(({role,address}) => [role,address])));
}
