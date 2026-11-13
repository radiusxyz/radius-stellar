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
const modules=['collateral_vault','collateral_vault_factory','lending_vault','participant_registry','fixed_price_adapter','repo_router','repo_market','market_factory','maturity_controller'];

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
async function act(name,m,action,extra={}){return step(name,()=>e.action({market:m.id,action,...extra}));}
async function market(name,opts={}){return step(`market:${name}`,()=>e.createMarket({label:`실거래 검증 · ${name}`,duration:'3600',...opts}));}
async function funded(name,m,principal='80',collateral='100'){
  await act(`${name}:cash`,m,'deposit_cash',{amount:'100'});
  await act(`${name}:collateral`,m,'deposit_collateral',{amount:collateral});
  await act(`${name}:open`,m,'open',{amount:collateral,principal});
}
async function waitUntil(name,target){
  await step(`wait:${name}`,async()=>{while(true){const ledger=await e.rpc.getLatestLedger();const now=Number(ledger.closeTime);if(now>=Number(target))return {ledger:ledger.sequence,time:now};log(`${name}: 원장 시간 대기 ${Number(target)-now}초`);await delay(Math.min(15000,(Number(target)-now)*1000));}});
}
async function closeFree(name,m){const free=await e.read(m.collateralVault,'unencumbered');if(free>0n)await call(`${name}:return-free`,m.collateralVault,'withdraw',{amount:free},m.holder);}
async function passed(name,details={}){await step(`case:${name}`,async()=>{r.cases.push({name,status:'passed',...details});});}

try {
  for(const t of e.state.transactions.filter(t=>t.status==='simulating'&&!t.hash)){t.status='interrupted_before_submission';t.error='이전 실행이 제출 전에 중단됨';}
  for(const t of e.state.transactions.filter(t=>['pending','submitting'].includes(t.status))){for(let attempt=0;attempt<30&&['pending','submitting'].includes(t.status);attempt++){await e.recheck(t.hash);if(['pending','submitting'].includes(t.status)){log(`미확정 거래 재조회: ${t.hash}`);await delay(10000);}}assert.equal(t.status,'success',`Unconfirmed transaction: ${t.hash}`);}
  await step('bootstrap',()=>e.bootstrap());
  await step('verify-deployed-wasm',async()=>{
    for(const name of modules){const wasm=await readFile(`${ROOT}artifacts/radius_${name}.wasm`);assert.equal(createHash('sha256').update(wasm).digest('hex'),e.state.hashes[name]);}
    for(const name of ['participant_registry','repo_router','maturity_controller','fixed_price_adapter','collateral_vault_factory','market_factory']){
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

  // 조기 상환: 실제 원장 시각으로 이자를 독립 계산한다.
  const a=await market('발생 이자 조기 상환');await funded('accrued',a);
  const a0=await snap('accrued-before',a);
  const quote=await step('accrued:quote-time',async()=>Number((await e.rpc.getLatestLedger()).closeTime));
  await reject('accrued-missing-lender',()=>e.invoke(a.id,'repay_accrued_at',{holder:addr(a.holder),payer:addr(a.holder),as_of:BigInt(quote)},a.holder,'검증: 대여자 서명 누락',[a.holder]),/허용하지 않은 추가 서명/);
  await call('accrued:repay',a.id,'repay_accrued_at',{holder:addr(a.holder),payer:addr(a.holder),as_of:BigInt(quote)},a.holder,[a.holder,a.lender]);const a1=await snap('accrued-after',a);
  await check('accrued-independent-interest-and-release',async()=>{
    const p=v(a0).position;const seconds=n(quote)-n(p.opened);const denominator=10000n*360n*86400n;
    const interest=(n(p.principal)*1200n*seconds+denominator-1n)/denominator;
    const paid=n(v(a0).holderCash)-n(v(a1).holderCash);
    assert.equal(paid,n(p.principal)+interest);assert.ok(paid<n(p.due));assert.equal(n(v(a1).due),0n);assert.equal(n(v(a1).free),units('100'));assert.equal(n(v(a1).debt),0n);
  });await closeFree('accrued',a);await passed('발생 이자 조기 상환',{market:a.id});

  // 11번: 현금 한도와 전체 지분 환매. 기존 정상 상환 시장의 지분을 전부 소각한다.
  const dv0=await snap('redeem-before',a);
  const exit=await step('redeem:limits',async()=>({maxWithdraw:await e.read(a.lendingVault,'max_withdraw',{owner:addr('lender')}),maxRedeem:await e.read(a.lendingVault,'max_redeem',{owner:addr('lender')})}));
  await reject('withdraw-above-limit',()=>e.invoke(a.lendingVault,'withdraw',{amount:n(exit.maxWithdraw)+1n,receiver:addr('lender'),owner:addr('lender'),operator:addr('lender')},'lender','검증: 현금 인출 한도 초과'),/#6/);
  const received=await call('redeem:all-shares',a.lendingVault,'redeem',{s:n(v(dv0).lenderShares),receiver:addr('lender'),owner:addr('lender'),operator:addr('lender')},'lender');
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

  // 6·8번: 공유 Vault에서 한 시장만 청산하고 다른 시장은 정상 상환.
  const s1=await market('공유 Vault 부도',{duration:'300'});
  const s2=await market('공유 Vault 정상',{lender:'liquidator'});
  await funded('shared-A',s1);await funded('shared-B',s2);
  assert.equal(s1.collateralVault,s2.collateralVault);
  const sh0=await snap('shared-before',s2);
  await reject('default-before-maturity',()=>e.action({market:s1.id,action:'default'}),/#109/);
  await waitUntil('shared-maturity',s1.maturity);
  await act('shared:default',s1,'default');
  await call('shared:freeze-recipient',c.collateral,'set_authorized',{id:addr('lender'),authorize:false},'issuer');
  const shCash=await step('shared:cash-before-rejected-liquidation',()=>e.read(c.cash,'balance',{id:addr('lender')}));
  await reject('liquidation-recipient-frozen',()=>e.action({market:s1.id,action:'liquidate',amount:'10'}),/#117|deauthorized|#11/);
  await check('recipient-rejection-preserves-cash',async()=>assert.equal(await e.read(c.cash,'balance',{id:addr('lender')}),n(shCash)));
  await call('shared:restore-recipient',c.collateral,'set_authorized',{id:addr('lender'),authorize:true},'issuer');
  const collBefore=await step('shared:recipient-collateral-before',()=>e.read(c.collateral,'balance',{id:addr('lender')}));
  await act('shared:partial-liquidate',s1,'liquidate',{amount:'10'});
  const shPart=await snap('shared-partial',s1);
  const dueRest=n(v(shPart).due);
  await call('shared:remaining-liquidate',s1.id,'liquidate',{holder:addr('borrower'),liquidator:addr('lender'),recipient:addr('lender'),amount:dueRest,claimant:addr('lender')},'lender');
  const sh1=await snap('shared-after',s2);const shClosed=await snap('shared-closed',s1);
  await check('claimant-zero-discount-and-shared-isolation',async()=>{
    const received=(await e.read(c.collateral,'balance',{id:addr('lender')}))-n(collBefore);
    assert.equal(received,units('10')+dueRest);assert.equal(n(v(shClosed).due),0n);
    assert.equal(n(v(sh1).due),n(v(sh0).due));assert.equal(n(v(sh1).debt),n(v(sh0).debt));
    assert.equal(n(await e.read(s2.collateralVault,'allocation',{market:s2.id})),units('100'));
  });await act('shared-B:repay',s2,'repay');await closeFree('shared',s2);
  await passed('6 청구권자 청산·수령 실패 롤백',{market:s1.id});await passed('8 공유 Vault 격리',{markets:[s1.id,s2.id]});

  // 10번: 치유 성공 후 재회수·미치유 부도·담보 소진 손실 정산.
  const k=await market('회수 치유 미치유 소진',{holder:'lender',lender:'liquidator'});await funded('cure',k,'90');
  await act('cure:clawback',k,'clawback',{amount:'20'});await act('cure:sync',k,'sync');await act('cure:margin',k,'margin');
  const k0=await snap('cure-deficit',k);assert.ok(v(k0).position.cure_until);
  await act('cure:deposit',k,'deposit_collateral',{amount:'20'});await act('cure:top-up',k,'top_up',{amount:'20'});
  const k1=await snap('cure-healed',k);assert.equal(v(k1).position.cure_until,null);
  await act('uncured:clawback',k,'clawback',{amount:'20'});await act('uncured:margin',k,'margin');
  const k2=await snap('uncured-start',k);
  // 7번: 3단계 실제 개시 후 중간 지분 Step-in, 하위 청구권·원담보 유지.
  const b1=await market('재담보 1단계',{duration:'600'});await funded('step-1',b1);
  const b2=await market('재담보 2단계',{duration:'300',lender:'liquidator',holder:'lender',lowerMarket:b1.id});await funded('step-2',b2,'60','90');
  const b3=await market('재담보 3단계',{duration:'240',lender:'borrower',holder:'liquidator',lowerMarket:b2.id});await funded('step-3',b3,'50','90');
  const base0=await snap('step-base-before',b1);
  await reject('fourth-depth',()=>e.createMarket({label:'검증: 4단계 거부',duration:'120',holder:'borrower',lender:'lender',lowerMarket:b3.id}),/#114/);
  await check('three-depth-and-no-base-token-movement',async()=>{assert.equal(Number(await e.read(c.market_factory,'depth_of',{market:b3.id})),3);assert.equal(await e.read(c.collateral,'balance',{id:b2.collateralVault}),0n);assert.equal(await e.read(c.collateral,'balance',{id:b3.collateralVault}),0n);});

  await waitUntil('uncured-deadline',n(v(k2).position.cure_until)+1n);
  await act('uncured:default',k,'default');const k3=await snap('uncured-defaulted',k);
  await check('early-default-accrued-debt',async()=>{assert.ok(v(k3).position.default_at);assert.ok(n(v(k3).due)>=units('90'));assert.ok(n(v(k3).due)<n(v(k0).due));});
  const remaining=await step('exhausted:remaining-collateral',()=>e.read(c.collateral,'balance',{id:k.collateralVault}));
  await call('exhausted:clawback-all',c.collateral,'clawback',{from:k.collateralVault,amount:n(remaining)},'issuer');
  await act('exhausted:sync',k,'sync');await act('exhausted:settle',k,'settle_exhausted');const k4=await snap('exhausted-after',k);
  await check('exhausted-loss-booking',async()=>{assert.equal(n(v(k4).due),0n);assert.equal(n(v(k4).debt),0n);assert.equal(n(v(k4).collateral),0n);assert.equal(n(v(k4).totalAssets),units('10'));});
  await passed('10 회수·치유·미치유 조기 부도·소진 정산',{market:k.id});

  // 6번: 일반 계정의 통지 기간과 제3자 청산 우선 기간.
  const t=await market('제3자 청산 재개',{duration:'240'});await funded('third-resumed',t);
  const baseBeforeStep=await snap('step-base-before-middle',b1);
  await waitUntil('step-middle-maturity',b2.maturity);
  await act('step-middle:default',b2,'default');const mid0=await snap('step-middle-before',b2);
  await call('step-middle:liquidate',b2.id,'liquidate',{holder:addr(b2.holder),liquidator:addr('liquidator'),recipient:addr('liquidator'),amount:n(v(mid0).due),claimant:addr('liquidator')},'liquidator');
  const base1=await snap('step-base-after',b1);
  await check('step-in-claim-and-base-isolation',async()=>{assert.equal(await e.read(b1.id,'is_claimant',{who:addr('liquidator')}),true);assert.equal(n(v(base1).collateral),n(v(baseBeforeStep).collateral));assert.equal(n(v(base1).due),n(v(base0).due));});

  await waitUntil('third-maturity',t.maturity);
  await reject('public-default-during-notice',()=>e.action({market:t.id,action:'default',actor:'liquidator'}),/#110/);
  await waitUntil('third-notice-end',Number(t.maturity)+31);
  const td=await act('third:default',t,'default',{actor:'liquidator'});
  await reject('third-liquidation-during-priority',()=>e.action({market:t.id,action:'liquidate',actor:'liquidator',amount:'10'}),/#112/);
  await waitUntil('third-priority-end',Number(td.ledgerCloseTime)+31);
  const third0=await snap('third-before-liquidate',t);
  const rc0=await step('third:recipient-before',()=>e.read(c.collateral,'balance',{id:addr('liquidator')}));
  await call('third:liquidate',t.id,'liquidate',{holder:addr('borrower'),liquidator:addr('liquidator'),recipient:addr('liquidator'),amount:n(v(third0).due),claimant:addr('liquidator')},'liquidator');
  const third1=await snap('third-after-liquidate',t);
  await check('third-discount-and-settlement',async()=>{const received=await e.read(c.collateral,'balance',{id:addr('liquidator')});assert.equal(received-n(rc0),n(v(third0).due)*10000n/9800n);assert.equal(n(v(third1).due),0n);assert.equal(n(v(third1).debt),0n);});
  await closeFree('third',t);await passed('6 공개 통지·제3자 우선 기간·할인 청산',{market:t.id});

  await waitUntil('step-base-maturity',b1.maturity);
  await call('step-base:successor-default',c.maturity_controller,'declare_default',{market:b1.id,holder:addr('borrower'),by:addr('liquidator'),claimant:addr('liquidator')},'liquidator');
  await passed('7 3단계 재담보·4단계 거부·Step-in 권한 승계',{markets:[b1.id,b2.id,b3.id]});

  r.completedAt=new Date().toISOString();r.status='passed';delete r.error;await e.save();await output();log(`완료: ${r.cases.length}개 사례, ${r.checks.length}개 상태 검증`);
} catch(err){r.status='failed';r.error=err.message;await e.save();await output();console.error(err);process.exitCode=1;}
finally {await lock.close();await unlink(lockPath);}
