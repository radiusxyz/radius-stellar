// 실제 Testnet 전용. 기존 콘솔과 다른 키·발행 자산·배포·상태를 사용한다.
// 재실행하면 완료한 단계는 건너뛰고 미확정 거래부터 확인한다.
import assert from 'node:assert/strict';
import {readFile, writeFile, mkdir, open, unlink, rename} from 'node:fs/promises';
import {createHash} from 'node:crypto';
import * as S from '@stellar/stellar-sdk';
import {Engine, ROOT, units} from './engine.mjs';

const dir=`${ROOT}out/testnet-flows-fixed-v1`;
const json=x=>JSON.stringify(x,(_,v)=>typeof v==='bigint'?v.toString():v,2);
const delay=ms=>new Promise(r=>setTimeout(r,ms));
const specs=new Map();
const modules=['collateral_vault','collateral_vault_factory','lending_vault','participant_registry','fixed_price_adapter','repo_router','repo_market','market_factory'];

class ReviewEngine extends Engine {
  constructor(options) {
    super(options);this.sequences=new Map();
    const getAccount=this.rpc.getAccount.bind(this.rpc);
    this.rpc.getAccount=async publicKey=>this.sequences.has(publicKey)?new S.Account(publicKey,this.sequences.get(publicKey)):getAccount(publicKey);
  }
  async action(input) { return super.action(input,{captureSnapshots:false}); }
  async snapshot(id) { return super.snapshot(id,{concurrency:8}); }
  async client(id) {
    let name=Object.entries(this.state.contracts).find(([k,v])=>modules.includes(k)&&v===id)?.[0];
    if(!name&&this.state.markets.some(m=>m.id===id))name='repo_market';
    if(!name&&this.state.markets.some(m=>m.lendingVault===id))name='lending_vault';
    if(!name&&this.state.vaults.some(v=>v.id===id))name='collateral_vault';
    if(!name)return super.client(id);
    if(!specs.has(name))specs.set(name,S.contract.Spec.fromWasm(await readFile(`${ROOT}artifacts/radius_${name}.wasm`)));
    return {spec:await specs.get(name)};
  }
  async read(id,method,args={}) {
    const {spec}=await this.client(id);
    const tx=new S.TransactionBuilder(new S.Account(this.state.accounts.borrower,'0'),{fee:'10000',networkPassphrase:S.Networks.TESTNET})
      .addOperation(new S.Contract(id).call(method,...spec.funcArgsToScVals(method,args))).setTimeout(0).build();
    const sim=await this.rpc.simulateTransaction(tx);
    if(!S.rpc.Api.isSimulationSuccess(sim))throw Error(`read ${method}: ${sim.error}`);
    return spec.funcResToNative(method,sim.result.retval);
  }
  async finish(tx,item) {
    const result=await super.finish(tx,item);
    this.sequences.set(tx.source,tx.sequence);
    item.ledgerCloseTime=result.createdAt;
    item.feeCharged=result.resultXdr.feeCharged().toString();
    await this.save();return result;
  }
}

await mkdir(dir,{recursive:true,mode:0o700});
const lockPath=`${dir}/process.lock`;
let lock;
try{lock=await open(lockPath,'wx',0o600);await lock.writeFile(String(process.pid));}
catch(err){
  if(err.code!=='EEXIST')throw err;
  const pid=Number(await readFile(lockPath,'utf8'));assert.ok(Number.isInteger(pid)&&pid>0,'Invalid test runner lock');
  try{process.kill(pid,0);throw Error('Testnet 흐름 검증 프로세스가 이미 실행 중입니다. 중복 실행하지 마세요.');}
  catch(error){if(error.code!=='ESRCH')throw error;}
  await unlink(lockPath);lock=await open(lockPath,'wx',0o600);await lock.writeFile(String(process.pid));
}
const e=await new ReviewEngine({directory:dir,deploymentNamespace:'radius-testnet-flows-fixed-v1'}).load();
e.state.review??={startedAt:new Date().toISOString(),done:{},cases:[],checks:[],expectedRejections:[]};
const r=e.state.review;
const output=async()=>{
 await writeFile(`${dir}/report.json`,json({network:'testnet',rpcUrl:e.state.rpcUrl,accounts:e.state.accounts,contracts:e.state.contracts,hashes:e.state.hashes,markets:e.state.markets,transactions:e.state.transactions,review:r}),{mode:0o600});
 // 공개 거래 기록만 로컬 콘솔의 읽기 전용 화면으로 전달한다.
 const mirror=`${ROOT}apps/web/dist`;await mkdir(mirror,{recursive:true});
 await writeFile(`${mirror}/testnet-verification.tmp`,json({network:'testnet',updatedAt:new Date().toISOString(),cases:r.cases,transactions:e.state.transactions.map(t=>({...t,expectedRejection:r.expectedRejections.find(x=>t.error&&x.error===t.error)?.name}))}));await rename(`${mirror}/testnet-verification.tmp`,`${mirror}/testnet-verification.json`);
};
const log=message=>console.log(new Date().toISOString(),message);
const record=e.record.bind(e);e.record=async item=>{log(`${item.actor}: ${item.label}`);return record(item);};
async function step(name,fn){if(Object.hasOwn(r.done,name))return r.done[name];log(name);const result=await fn();r.done[name]=result??true;await e.save();await output();return r.done[name];}
async function check(name,fn){await step(`assert:${name}`,async()=>{await fn();r.checks.push({name,passedAt:new Date().toISOString()});});}
async function reject(name,fn,pattern){await step(`reject:${name}`,async()=>{const count=e.state.transactions.length;try{await fn();throw Error('UNEXPECTED SUCCESS');}catch(err){assert.match(err.message,pattern);const t=e.state.transactions.length>count?e.state.transactions[0]:null;assert.ok(!t?.hash,'Expected rejection must occur before broadcast');r.expectedRejections.push({name,stage:'simulation_or_signer_policy',error:err.message,hash:null});}});}
async function snap(name,m){return step(`snapshot:${name}`,async()=>{const s=await e.snapshot(m.id);assert.deepEqual(s.errors,{});return s;});}
const addr=role=>e.state.accounts[role];
const v=s=>s.values;
const n=x=>BigInt(x);
async function call(name,id,method,args,actor='borrower',signers=[actor]){return step(name,()=>e.invoke(id,method,args,actor,name,signers));}
async function act(name,m,action,extra={}){if(action==='repay')await waitUntil(name,m.maturity);return step(name,()=>e.action({market:m.id,action,...extra}));}
async function market(name,opts={}){return step(`market:${name}`,()=>e.createMarket({label:`실거래 검증 · ${name}`,duration:'3600',...opts}));}
async function funded(name,m,principal='80',collateral='100'){
  await act(`${name}:cash`,m,'deposit_cash',{amount:'100'});
  await act(`${name}:collateral`,m,'deposit_collateral',{amount:collateral});
  await act(`${name}:open`,m,'open',{amount:collateral,principal});
}
async function waitUntil(name,target){
  await step(`wait:${name}`,async()=>{while(true){const ledger=await e.rpc.getLatestLedger();const now=Number(ledger.closeTime);if(now>=Number(target))return {ledger:ledger.sequence,time:now};log(`${name}: 원장 시간 대기 ${Number(target)-now}초`);await delay(Math.min(15000,(Number(target)-now)*1000));}});
}
async function closeFree(name,m){const free=await e.read(m.collateralVault,'unencumbered');if(free>0n)await call(`${name}:return-free`,e.state.contracts.repo_router,'withdraw',{holder:addr(m.holder),market:m.id,amount:free},m.holder);}
async function passed(name,details={}){await step(`case:${name}`,async()=>{r.cases.push({name,status:'passed',...details});});}

try {
  for(const t of e.state.transactions.filter(t=>t.status==='simulating'&&!t.hash)){t.status='interrupted_before_submission';t.error='이전 실행이 제출 전에 중단됨';}
  for(const t of e.state.transactions.filter(t=>['pending','submitting'].includes(t.status))){for(let attempt=0;attempt<30&&['pending','submitting'].includes(t.status);attempt++){await e.recheck(t.hash);if(['pending','submitting'].includes(t.status)){log(`미확정 거래 재조회: ${t.hash}`);await delay(10000);}}assert.equal(t.status,'success',`Unconfirmed transaction: ${t.hash}`);}
  await step('bootstrap',()=>e.bootstrap());
  await step('verify-deployed-wasm',async()=>{
    for(const name of modules){const wasm=await readFile(`${ROOT}artifacts/radius_${name}.wasm`);assert.equal(createHash('sha256').update(wasm).digest('hex'),e.state.hashes[name]);}
    for(const name of ['participant_registry','repo_router','fixed_price_adapter','collateral_vault_factory','market_factory']){
      const instance=await e.rpc.getContractInstance(e.state.contracts[name]);
      assert.equal(instance.executable().wasmHash().toString('hex'),e.state.hashes[name]);
    }
    return {checkedAt:new Date().toISOString(),hashes:e.state.hashes};
  });
  await step('verify-dynamic-wasm',async()=>{
    const m=e.state.markets[0];const result={};
    for(const [name,id] of [['repo_market',m.id],['lending_vault',m.lendingVault],['collateral_vault',m.collateralVault]]){
      const instance=await e.rpc.getContractInstance(id);const hash=instance.executable().wasmHash().toString('hex');assert.equal(hash,e.state.hashes[name]);result[name]={id,hash};
    }
    return result;
  });
  const c=e.state.contracts;

  // TODO: 조기 상환 검증은 보류. 만기 이후 전액 상환으로 환매 시나리오를 준비한다.
  const a=await market('만기 이후 상환');await funded('mature',a);
  await waitUntil('mature-repayment',a.maturity);
  await act('mature:repay',a,'repay');
  await closeFree('mature',a);await passed('만기 이후 상환',{market:a.id});

  // 11번: 현금 한도와 전체 지분 환매. 기존 정상 상환 시장의 지분을 전부 소각한다.
  const dv0=await snap('redeem-before',a);
  const exit=await step('redeem:limits',async()=>({maxWithdraw:await e.read(a.lendingVault,'max_withdraw',{owner:addr('lender')}),maxRedeem:await e.read(a.lendingVault,'max_redeem',{owner:addr('lender')})}));
  await reject('withdraw-above-limit',()=>e.invoke(a.lendingVault,'withdraw',{amount:n(exit.maxWithdraw)+1n,receiver:addr('lender'),owner:addr('lender'),operator:addr('lender')},'lender','검증: 현금 인출 한도 초과'),/#6/);
  const received=await call('redeem:all-shares',a.lendingVault,'redeem',{amount:n(v(dv0).lenderShares),receiver:addr('lender'),owner:addr('lender'),operator:addr('lender')},'lender');
  const dv1=await snap('redeem-after',a);
  await check('all-shares-redeemed-cash-and-dust',async()=>{assert.equal(n(v(dv1).lenderShares),0n);assert.equal(n(v(dv1).lenderCash)-n(v(dv0).lenderCash),n(received));assert.equal(n(v(dv0).cash)-n(v(dv1).cash),n(received));assert.equal(n(v(dv1).debt),0n);});
  await passed('11 대여자 전체 지분 환매·한도 초과 거부',{market:a.id,received,residualCash:v(dv1).cash});

  // 9번: 동결 중 현금 상환 성공, 담보 인출은 거부, 복구 후 성공.
  const f=await market('동결 복구');await funded('freeze',f);
  await act('freeze:freeze',f,'freeze');await act('freeze:repay',f,'repay');
  const f0=await snap('frozen-repaid',f);
  await reject('frozen-withdraw',()=>e.action({market:f.id,action:'withdraw_collateral',amount:'100'}),/deauthorized|Error\(Contract, #11\)/);
  const f1=await snap('frozen-rejected',f);
  await check('frozen-rejection-preserves-collateral-and-debt',async()=>{assert.equal(n(v(f1).due),0n);assert.equal(n(v(f1).collateral),n(v(f0).collateral));assert.equal(n(v(f1).free),n(v(f0).free));});
  await act('freeze:restore',f,'restore');await act('freeze:withdraw',f,'withdraw_collateral',{amount:'100'});await passed('9 동결 복구',{market:f.id});

  // 이전 부도 선언·치유 기한·Step-in 시나리오는 현재 Ethereum 마이그레이션 범위에서 제거했다.
  // 공유 볼트 격리와 재담보 검증은 Soroban WASM 통합 테스트를 사용한다.

  r.completedAt=new Date().toISOString();r.status='passed';delete r.error;await e.save();await output();log(`완료: ${r.cases.length}개 사례, ${r.checks.length}개 상태 검증`);
} catch(err){r.status='failed';r.error=err.message;await e.save();await output();console.error(err);process.exitCode=1;}
finally {await lock.close();await unlink(lockPath);}
