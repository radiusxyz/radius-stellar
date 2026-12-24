import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile,mkdtemp,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import * as S from '@stellar/stellar-sdk';
import {Engine,ROOT} from './engine.mjs';
import {units,formatAmount,valueDecimals} from './amounts.mjs';
import {modules,deploymentOrder,bootstrapSettings,constructorConfigs,policyCalls} from './deployment.mjs';
const address=i=>S.StrKey.encodeContract(Buffer.alloc(32,i));
const accounts=Object.fromEntries(['issuer','lender','borrower','liquidator'].map(r=>[r,S.Keypair.random().publicKey()]));
const contracts=Object.fromEntries([...modules,'cash','collateral'].map((n,i)=>[n,address(i+1)]));
const input={nav:{feed:address(99),feedAsset:{kind:'Other',value:'WTGXX'},decimals:7}};
const specs=Object.fromEntries(await Promise.all(modules.map(async n=>[n,await S.contract.Spec.fromWasm(await readFile(`${ROOT}artifacts/radius_${n}.wasm`))])));
// 생성자와 관리자 설정을 실제 빌드된 WASM 명세로 직렬화한다. 네트워크 호출은 없다.
test('현재 13개 WASM의 배포 및 정책 설정 ABI가 일치한다',()=>{
 const settings=bootstrapSettings(input),hashes=Object.fromEntries(modules.map(n=>[n,'01'.repeat(32)]));
 const configs=constructorConfigs(accounts,contracts,hashes,settings);
 for(const name of deploymentOrder)assert.doesNotThrow(()=>specs[name].funcArgsToScVals('__constructor',configs[name]),name);
 for(const [,id,fn,args] of policyCalls(contracts,accounts,settings)){
  const name=modules.find(n=>contracts[n]===id);assert.doesNotThrow(()=>specs[name].funcArgsToScVals(fn,args),fn);
 }
});
test('대여에는 현금 KYC를 등록하지 않고 차입에는 기초 담보 승인을 사용한다',()=>{
 const approvals=policyCalls(contracts,accounts,bootstrapSettings(input)).filter(([, ,fn])=>fn==='set_approval');
 assert.ok(approvals.some(([,,,a])=>a.participant===accounts.borrower));
 assert.ok(approvals.every(([,,,a])=>a.asset===contracts.collateral && a.participant!==accounts.issuer));
 const registry=specs.participant_registry;
 for(const method of ['is_lender_eligible','can_lend']){
  assert.doesNotThrow(()=>registry.funcArgsToScVals(method,{lender:accounts.lender,cash:contracts.cash}));
 }
 assert.doesNotThrow(()=>registry.funcArgsToScVals('can_borrow',{participant:accounts.borrower,asset:contracts.collateral}));
 assert.doesNotThrow(()=>registry.funcArgsToScVals('is_vault_authorized',{vault:address(77),collateral:contracts.collateral}));
});
test('실제 피드 설정 누락과 최신성·LTV·일수 범위 오류를 배포 전에 거부한다',()=>{
 assert.throws(()=>bootstrapSettings(),/NAV feed/);
 for(const maxAge of [0,59,259201])assert.throws(()=>bootstrapSettings({nav:{...input.nav,maxAge}}));
 for(const dayCountBasis of [0,366])assert.throws(()=>bootstrapSettings({...input,policy:{dayCountBasis}}));
 assert.equal(bootstrapSettings({...input,policy:{dayCountBasis:365}}).policy.dayCountBasis,365);
 assert.throws(()=>bootstrapSettings({...input,policy:{borrowLtv:[9000,9000]}}));
});
// 표시상 1 현금과 1 지분은 최소 단위 수가 달라도 초기 환산 비율이 1:1이다.
test('현금 7자리와 지분 13자리 입력·표시 및 i128 경계를 보존한다',()=>{
 const cash=units('1',7),shares=units('1',13);
 assert.equal(shares,cash*1000000n);assert.equal(formatAmount(shares,13),'1');assert.equal(formatAmount(cash,7),'1');
 assert.equal(units('0.0000000000001',13),1n);assert.throws(()=>units('0.00000001',7));
 const max=(1n<<127n)-1n;assert.equal(units(max.toString(),0),max);assert.throws(()=>units((max+1n).toString(),0));
 assert.equal(formatAmount(-12345678901234n,13),'-1.2345678901234');
 assert.equal(valueDecimals('lenderShares',{shareDecimals:13}),13);
 assert.equal(valueDecimals('allocation',{collateralDecimals:13}),13);
});
function marketEngine(){
 const e=new Engine();e.state.accounts=accounts;e.state.contracts=contracts;e.save=async()=>{};
 e.rpc={getLatestLedger:async()=>({closeTime:1000})};
 e.read=async(id,fn)=>({active_code:{version:2},policy:{max_rehypothecation_depth:3,max_term:10000,max_apr:2000,min_grace_period:600,max_grace_period:2592000},lending_policy:{day_count_basis:365},borrow_ltv:9200,depth_of:1,config:{params:{maturity:5000n,borrow_ltv:9000,liquidation_ltv:9400,grace_period:7200n}}})[fn];
 e.finishMarketSetup=async()=>{};return e;
}
test('마켓 생성은 11필드 request와 선택 주소를 전달하고 기준 일수는 정책에서 가져온다',async()=>{
 const e=marketEngine();let call;e.invoke=async(id,fn,args,actor)=>{specs.market_factory.funcArgsToScVals(fn,args);call={args,actor};return[address(80),address(81)];};
 const m=await e.createMarket({duration:3600});const r=call.args.request;assert.equal(call.args.version,2);assert.equal(m.codeVersion,2);
 assert.equal(Object.keys(r).length,11);assert.equal(r.grace_period,86400n);assert.equal(r.liquidation_ltv,9500);assert.equal(r.asset,contracts.cash);assert.equal(r.collateral_market,undefined);assert.equal(r.designated_borrower,undefined);assert.equal(r.maturity,4600n);assert.equal(m.yearBasisDays,365);
 await assert.rejects(e.createMarket({yearBasisDays:360}),/ProtocolConfig/);
 const upper=await e.createMarket({lowerMarket:m.id,lender:'liquidator',holder:'lender',duration:60,designatedBorrower:'lender'});
 assert.equal(call.args.request.collateral_market,m.id);assert.equal(call.args.request.collateral,m.lendingVault);assert.equal(call.args.request.designated_borrower,accounts.lender);assert.equal(upper.maturity,5000);assert.equal(upper.borrowLtv,8999);assert.equal(call.args.request.liquidation_ltv,0);assert.equal(call.args.request.grace_period,0n);
 // 요청은 0이고 저장 기록은 하위 마켓에서 상속한 실제 값임
 assert.equal(upper.liquidationLtv,9400);assert.equal(upper.gracePeriod,7200);
 for(const own of [{liquidationLtv:9400},{gracePeriod:7200}])await assert.rejects(e.createMarket({lowerMarket:m.id,lender:'liquidator',holder:'lender',...own}),/상속/);
 await assert.rejects(e.createMarket({duration:3600,gracePeriod:599}),/유예/);
});
test('이전 버전 배포에서는 새 마켓을 만들지 않고 재배포를 안내한다',async()=>{
 const e=marketEngine();e.invoke=()=>assert.fail('old deployment submitted');
 for(const version of [2,3]){e.state.version=version;await assert.rejects(e.createMarket({duration:3600}),/이전 배포 ABI/);}
});
test('상한 초과 입력은 생성 거래를 제출하지 않는다',async()=>{
 const e=marketEngine();e.invoke=()=>assert.fail('invalid input submitted');
 for(const input of [{apr:0},{apr:2001},{minFirstDrawBps:0},{minFirstDrawBps:10001},{borrowLtv:9201},{liquidationLtv:9200},{liquidationLtv:10001},{duration:10001},{designatedBorrower:'lender'}])await assert.rejects(e.createMarket(input));
});
test('환매는 지분 수량, 현금 인출은 현금 수량, 상위 담보는 지분 정밀도를 사용한다',async()=>{
 const e=marketEngine();e.state.markets=[{id:'M',holder:'borrower',lender:'lender',collateralVault:address(80),lendingVault:address(81),lowerMarket:'LOW',assetDecimals:7,shareDecimals:13,collateralDecimals:13}];
 let args;e.invoke=async(id,fn,a)=>{args=a;const spec=fn==='withdraw'&&id===contracts.repo_router?specs.repo_router:fn==='deposit'?specs.collateral_vault:specs.lending_vault;spec.funcArgsToScVals(fn,a);};
 await e.action({market:'M',action:'redeem',amount:'1'},{captureSnapshots:false});assert.equal(args.amount,10000000000000n);
 await e.action({market:'M',action:'withdraw_cash',amount:'1'},{captureSnapshots:false});assert.equal(args.amount,10000000n);
 await e.action({market:'M',action:'deposit_collateral',amount:'1'},{captureSnapshots:false});assert.equal(args.amount,10000000000000n);
});
// 전체 배포 과정은 로컬 mock이며 실제 Testnet 배포 성공으로 간주하지 않는다.
test('Bootstrap은 정책·승인 이후 마켓을 생성하고 재실행에서 완료 단계를 반복하지 않는다',async t=>{
 const directory=await mkdtemp(join(tmpdir(),'radius-bootstrap-'));t.after(()=>rm(directory,{recursive:true,force:true}));
 const e=await new Engine({directory,bootstrapConfig:input}).load(),calls=[];
 e.rpc={getAccount:async()=>({})};e.transact=async(label)=>{calls.push(label);};e.invoke=async(id,fn)=>{calls.push(fn);};
 e.createMarket=async()=>{assert.equal(calls.at(-1),'bootstrap_factory');calls.push('create_market');e.state.markets.push({id:'M',collateralVault:'CV',shareDecimals:13});};e.finishMarketSetup=async()=>{};
 await e.bootstrap();assert.equal(e.state.ready,true);assert.ok(calls.indexOf('market_registry 배포')<calls.indexOf('market_factory 배포'));assert.ok(calls.indexOf('set_nav_policy')<calls.indexOf('create_market'));
 const count=calls.length;await e.bootstrap();assert.equal(calls.length,count);
 e.bootstrapConfig={...input,policy:{dayCountBasis:365}};await assert.rejects(e.bootstrap(),/설정이 변경/);assert.equal(calls.length,count);
});
test('기본 마켓은 할인율을 반영한 LLTV를 전달하고 불가능한 설정은 배포 전에 거절한다',async t=>{
 for(const [discount,ltv,expected] of [[200,9200,9500],[500,9200,9500],[501,9200,9499],[600,9200,9400],[1500,8400,8500],[800,9200,null],[801,9200,null]]){
  const directory=await mkdtemp(join(tmpdir(),'radius-lltv-'));t.after(()=>rm(directory,{recursive:true,force:true}));
  const policy={liquidationDiscountBps:discount,borrowLtv:[ltv]};
  const e=await new Engine({directory,bootstrapConfig:{...input,policy}}).load();
  let writes=0,request;
  e.rpc={getAccount:async()=>({}),getLatestLedger:async()=>({closeTime:1000})};
  e.read=async(_,fn)=>({
   active_code:{version:1},policy:{max_rehypothecation_depth:3,max_term:86400,max_apr:1200,min_grace_period:600,max_grace_period:2592000},
   lending_policy:{day_count_basis:360},borrow_ltv:ltv,
  })[fn];
  e.transact=async()=>{writes++;};
  e.invoke=async(_,fn,args)=>{
   writes++;
   if(fn==='create_market_at_version'){
    specs.market_factory.funcArgsToScVals(fn,args);
    request=args.request;
    return [address(80),address(81)];
   }
  };
  e.finishMarketSetup=async()=>{};
  if(expected===null){
   await assert.rejects(e.bootstrap(),/기본 마켓.*LLTV/);
   assert.equal(writes,0);
   assert.equal(request,undefined);
   assert.ok(!e.state.bootstrapFingerprint);
  }else{
   await e.bootstrap();
   assert.equal(request.borrow_ltv,ltv);
   assert.equal(request.liquidation_ltv,expected);
  }
 }
});
test('v3부터 동기화는 Router에 보유자와 담보를 전달하고 v2는 기존 볼트를 사용한다',async()=>{
 const e=marketEngine();
 const m={id:'M',holder:'borrower',lender:'lender',collateralVault:address(80),collateral:contracts.collateral};
 e.state.markets=[m];
 const calls=[];
 e.invoke=async(id,fn,args)=>{calls.push([id,fn,args]);(fn==='sync_and_assess'?specs.repo_router:specs.collateral_vault).funcArgsToScVals(fn,args);};
 for(const version of [5,4,3,2]) {
   e.state.version=version;
   await e.action({market:'M',action:'sync'},{captureSnapshots:false});
 }
 assert.deepEqual(calls,[...[5,4,3].map(()=>[contracts.repo_router,'sync_and_assess',{holder:accounts.borrower,collateral:m.collateral}]),[m.collateralVault,'sync_balance',{}]]);
});

test('고정 주소를 조회하는 계약을 MarketFactory보다 먼저 배포하고 연결을 일치시킴',()=>{
 const c=constructorConfigs(accounts,contracts,Object.fromEntries(modules.map(n=>[n,'01'.repeat(32)])),bootstrapSettings(input));
 const mf=c.market_factory, vf=c.collateral_vault_factory, router=c.repo_router;
 for(const [name,fn] of [['participant_registry','market_factory'],['repo_router','router_links'],['collateral_vault_factory','router'],['collateral_vault_factory','market_factory']]){
  assert.ok(deploymentOrder.includes(name) && deploymentOrder.indexOf(name)<deploymentOrder.indexOf('market_factory'));
  assert.deepEqual(specs[name].funcArgsToScVals(fn,{}),[]);
 }
 assert.deepEqual(specs.market_factory.funcArgsToScVals('market_links',{}),[]);
 assert.equal(mf.market_registry,contracts.market_registry);
 assert.equal(mf.router,contracts.repo_router);
 assert.equal(mf.registry,contracts.participant_registry);
 assert.equal(mf.vault_factory,contracts.collateral_vault_factory);
 assert.equal(vf.router,mf.router);
 assert.equal(router.registry,mf.registry);
 assert.equal(router.vault_factory,mf.vault_factory);
 for(const id of [vf.market_factory,router.factory,c.participant_registry.factory])assert.equal(id,contracts.market_factory);
});

test('배포 시 코드 관리자 주소를 KYC 동기화 계정과 분리할 수 있음',()=>{
 const configs=opts=>constructorConfigs(accounts,contracts,Object.fromEntries(modules.map(n=>[n,'01'.repeat(32)])),bootstrapSettings({...input,...opts}));
 assert.equal(configs({}).permission_adapter.upgrade_admin,accounts.issuer);
 for(const codeAdmin of [accounts.liquidator,address(90)]){
  const c=configs({codeAdmin});
  assert.equal(c.permission_adapter.updater,accounts.issuer);
  assert.equal(c.permission_adapter.upgrade_admin,codeAdmin);
  assert.equal(c.nav_oracle.owner,codeAdmin);
  assert.equal(c.market_factory.code_admin,codeAdmin);
  for(const name of ['permission_adapter','nav_oracle','market_factory'])specs[name].funcArgsToScVals('__constructor',c[name]);
 }
 for(const codeAdmin of [null,'','Ginvalid',42])assert.throws(()=>configs({codeAdmin}),/codeAdmin/);
});

test('코드 교체 호스트 함수는 두 어댑터에만 포함됨',async()=>{
 for(const name of modules){
  const wasm=new WebAssembly.Module(await readFile(`${ROOT}artifacts/radius_${name}.wasm`));
  // Soroban 환경 29의 update_current_contract_wasm 및 update_current_contract_executable_ref
  const canUpgrade=WebAssembly.Module.imports(wasm).some(i=>i.module==='l'&&['6','j'].includes(i.name));
  const allowed=['permission_adapter','nav_oracle'].includes(name);
  assert.equal(canUpgrade,allowed,name);
  assert.equal(WebAssembly.Module.exports(wasm).some(e=>e.name==='execute_upgrade'),allowed,name);
 }
});

test('v4 마켓 생성에는 기존 ABI를 유지하고 v5는 유효한 버전이 필요함',async()=>{
 const e=marketEngine(),read=e.read;
 e.read=async(id,fn,args)=>fn==='active_code'?{version:0}:read(id,fn,args);
 e.invoke=()=>assert.fail('버전 누락 시 배포 금지');
 await assert.rejects(e.createMarket({duration:3600}),/코드 버전/);
 e.state.version=4;
 e.invoke=async(_,fn,args)=>{
  assert.equal(fn,'create_market');assert.deepEqual(Object.keys(args),['request']);
  return [address(80),address(81)];
 };
 await e.createMarket({duration:3600});
});
