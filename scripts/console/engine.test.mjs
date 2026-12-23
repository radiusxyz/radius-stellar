import test from 'node:test';import assert from 'node:assert/strict';
import {Engine,units,predictAddress} from './engine.mjs';import * as S from '@stellar/stellar-sdk';
test('기존 오라클 배포 상태는 신규 고정 어댑터 배포로 덮어쓰지 않는다',async()=>{
 const e=new Engine();e.state.contracts={price_adapter:'OLD'};
 await assert.rejects(e.bootstrap(),/기존 PriceAdapter 배포 상태/);
 assert.deepEqual(e.state.contracts,{price_adapter:'OLD'});
});

test('고정 어댑터 WASM의 배포 인자와 외부 인터페이스는 고정 가격 설계에 맞는다',async()=>{
 const {readFile}=await import('node:fs/promises');
 const spec=await S.contract.Spec.fromWasm(await readFile(new URL('../../artifacts/radius_fixed_price_adapter.wasm',import.meta.url)));
 const factory=S.Keypair.random().publicKey(),asset=S.Keypair.random().publicKey();
 assert.equal(spec.funcArgsToScVals('__constructor',{config:{factory,assets:[asset]}}).length,1);
 assert.deepEqual(spec.funcs().map(f=>f.name().toString()).sort(),['__constructor','amount_for_value','base_ratio','config','quote']);
 assert.equal(spec.funcArgsToScVals('base_ratio',{asset,cash:factory}).length,2);
});
test('수량은 부동소수점 손실 없이 최소 단위로 변환한다',()=>{assert.equal(units('90.9'),909000000n);assert.equal(units('0.0000001'),1n);for(const x of ['0','-1','NaN','1e3','0.00000001',' 1'])assert.throws(()=>units(x));});
test('예상 주소는 소유자와 salt에 따라 결정적이다',()=>{const a=S.Keypair.random().publicKey(),b=S.Keypair.random().publicKey(),salt=Buffer.alloc(32,1);assert.equal(predictAddress(a,salt),predictAddress(a,salt));assert.notEqual(predictAddress(a,salt),predictAddress(b,salt));assert.ok(S.StrKey.isValidContract(predictAddress(a,salt)));});
test('임의 실행과 지분 토큰의 발행자 회수는 거부한다',async()=>{const e=new Engine();e.state.accounts={borrower:'B',lender:'L'};e.state.contracts={collateral:'SAC'};e.state.markets=[{id:'M',holder:'borrower',lender:'lender',collateral:'SHARE'}];e.snapshot=async()=>({values:{}});e.save=async()=>{};await assert.rejects(e.action({market:'M',action:'clawback',amount:'1'}),/mock 담보/);await assert.rejects(e.action({market:'M',action:'arbitrary'}),/지원하지/);});
test('잔액 조회는 SAC와 지분 ABI를 구분하고 실패값을 0으로 위장하지 않는다',async()=>{const e=new Engine();e.state.accounts={borrower:'B',lender:'L'};e.state.contracts={cash:'C',collateral:'SAC',participant_registry:'R'};e.state.markets=[{id:'M',holder:'borrower',lender:'lender',lendingVault:'LV',collateralVault:'CV',collateral:'SHARE',lowerMarket:'LOW'}];e.rpc={getLatestLedger:async()=>({sequence:7})};e.read=async(id,fn,args)=>{if(fn==='balance')assert.ok(id==='C'?args.id:args.account);if(fn==='outstanding')throw new Error('RPC unavailable');return 10n;};const s=await e.snapshot('M');assert.equal(s.values.debt,undefined);assert.match(s.errors.debt,/RPC unavailable/);assert.equal(s.values.cash,10n);});

test('별도 검증 디렉터리는 기본 콘솔 상태와 키 파일을 공유하지 않는다',async t=>{
 const {mkdtemp,rm}=await import('node:fs/promises');const {tmpdir}=await import('node:os');const {join}=await import('node:path');
 const directory=await mkdtemp(join(tmpdir(),'radius-engine-isolation-'));t.after(()=>rm(directory,{recursive:true,force:true}));
 const isolated=new Engine({directory});assert.notEqual(isolated.directory,new Engine().directory);
 isolated.state.ready=true;isolated.state.accounts={borrower:'isolated-only'};await isolated.save();
 const restored=await new Engine({directory}).load();assert.equal(restored.state.ready,true);assert.deepEqual(restored.state.accounts,{borrower:'isolated-only'});assert.deepEqual(restored.keys,{});
});

test('실거래 실행기의 선택적 snapshot 생략은 거래와 시장 기록을 유지한다',async()=>{
 const e=new Engine();e.state.accounts={borrower:'B',lender:'L'};e.state.markets=[{id:'M',holder:'borrower',lender:'lender'}];e.save=async()=>{};
 e.snapshot=async()=>{throw Error('snapshot must be captured by scenario checks instead');};
 e.invoke=async()=>{e.state.transactions.unshift({id:'TX',status:'success'});};
 const tx=await e.action({market:'M',action:'repay'},{captureSnapshots:false});assert.equal(tx.status,'success');assert.equal(tx.market,'M');assert.equal(tx.before,null);assert.equal(tx.after,undefined);
});

// 채무자는 고정하고 실제 납부자의 주소와 서명 역할을 전달한다.
test('일반 상환은 채무자와 납부자를 전달한다',async()=>{
 const e=new Engine();e.state.accounts={borrower:'B',lender:'L'};
 e.state.markets=[{id:'M',holder:'borrower',lender:'lender'}];
 e.snapshot=async()=>({values:{}});e.save=async()=>{};
 let call;e.invoke=async(...args)=>{call=args;};
 await e.action({market:'M',action:'repay'});
 assert.deepEqual(call.slice(0,4),['M','repay',{account:'B',payer:'B'},'borrower']);
 await e.action({market:'M',action:'repay',actor:'lender'});
 assert.deepEqual(call.slice(0,4),['M','repay',{account:'B',payer:'L'},'lender']);
 const {readFile}=await import('node:fs/promises');
 const spec=await S.contract.Spec.fromWasm(await readFile(new URL('../../artifacts/radius_repo_market.wasm',import.meta.url)));
 assert.equal(spec.funcArgsToScVals('repay',{account:S.Keypair.random().publicKey(),payer:S.Keypair.random().publicKey()}).length,2);
});

// 조기 상환은 Future TODO이며 공개 WASM에서 제외한다.
test('조기 상환 API는 보류하고 상환 금액 입력은 사용하지 않는다',async()=>{
 const {readFile}=await import('node:fs/promises');
 const spec=await S.contract.Spec.fromWasm(await readFile(new URL('../../artifacts/radius_repo_market.wasm',import.meta.url)));
 const names=spec.funcs().map(f=>f.name().toString());
 assert.ok(!names.includes('accrued'));assert.ok(!names.includes('repay_accrued'));assert.ok(!names.includes('repay_accrued_at'));
 const e=new Engine();e.state.accounts={borrower:'B',lender:'L'};e.state.markets=[{id:'M',holder:'borrower',lender:'lender'}];
 e.snapshot=async()=>({values:{}});e.save=async()=>{};let call;e.invoke=async(...args)=>{call=args;};
 await assert.rejects(e.action({market:'M',action:'repay_accrued'}),/TODO/);
 await e.action({market:'M',action:'repay',amount:'1'});
 assert.deepEqual(call.slice(0,4),['M','repay',{account:'B',payer:'B'},'borrower']);
});

// 출금은 CV 직접 호출 대신 최종 검사를 수행하는 Router로 전달한다.
test('담보 출금은 Router의 계정 건전성 검사 경로를 사용한다',async()=>{
 const e=new Engine();e.state.accounts={borrower:'B',lender:'L'};
 e.state.contracts={repo_router:'R'};e.state.markets=[{id:'M',holder:'borrower',lender:'lender',collateralVault:'CV'}];
 e.snapshot=async()=>({values:{}});e.save=async()=>{};let call;e.invoke=async(...args)=>{call=args;};
 await e.action({market:'M',action:'withdraw_collateral',amount:'1'});
 assert.deepEqual(call.slice(0,4),['R','withdraw',{holder:'B',market:'M',amount:10000000n},'borrower']);
});

// 이전 콘솔 요청이 남아 있어도 제거한 부도 선언 거래를 제출하지 않는다.
test('부도 선언 요청은 거부하고 만기 여부는 Market에서 조회한다',async()=>{
 const e=new Engine();e.state.accounts={borrower:'B',lender:'L'};
 e.state.contracts={cash:'C',collateral:'SAC',participant_registry:'R'};
 e.state.markets=[{id:'M',holder:'borrower',lender:'lender',lendingVault:'LV',collateralVault:'CV',collateral:'SAC'}];
 e.rpc={getLatestLedger:async()=>({sequence:7})};e.save=async()=>{};
 const calls=[];e.read=async(id,fn)=>{calls.push([id,fn]);return fn==='isMatured'?true:0n;};
 e.invoke=async()=>{assert.fail('부도 선언 거래를 제출하면 안 됩니다.');};
 const snapshot=await e.snapshot('M');assert.equal(snapshot.values.matured,true);
 assert.ok(calls.some(([id,fn])=>id==='M'&&fn==='isMatured'));
 await assert.rejects(e.action({market:'M',action:'default'}),/지원하지 않는 동작/);
 const {readFile}=await import('node:fs/promises');
 const spec=await S.contract.Spec.fromWasm(await readFile(new URL('../../artifacts/radius_repo_market.wasm',import.meta.url)));
 const names=spec.funcs().map(f=>f.name().toString());
 assert.ok(names.includes('isMatured'));assert.ok(!names.includes('mark_default'));
 assert.equal(spec.funcArgsToScVals('isMatured',{}).length,0);
});
