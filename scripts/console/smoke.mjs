// 명시적으로 실행하는 실제 Testnet 검증. 별도 시장을 만들어 정상 예치·개시·상환과 동결 실패를 확인한다.
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {Engine,ROOT,units} from './engine.mjs';import {acquireLock} from './lock.mjs';
const release=await acquireLock();const e=await new Engine().load();
try {
 if(!e.state.ready)throw Error('배포가 완료되지 않았습니다.');
 const m=await e.createMarket({label:'실거래 검증 · 정상 상환',duration:'3600'});
 const steps=[];
 async function act(action,extra={}){console.log(action);const tx=await e.action({market:m.id,action,...extra});steps.push({action,hash:tx.hash,status:tx.status});assert.equal(tx.status,'success');}
 await act('deposit_cash',{amount:'100'});await act('deposit_collateral',{amount:'100'});
 let s=await e.snapshot(m.id);assert.deepEqual(s.errors,{});assert.equal(s.values.cash,units('100'));assert.equal(s.values.free,units('100'));
 await act('open',{amount:'100',principal:'90'});s=await e.snapshot(m.id);assert.equal(s.values.cash,units('10'));assert.equal(s.values.free,0n);assert.ok(s.values.due>=units('90'));
 // 현재 repay는 만기 이후만 허용한다. 실제 원장 시각을 기다린다.
 while(Number((await e.rpc.getLatestLedger()).closeTime)<Number(m.maturity))await new Promise(resolve=>setTimeout(resolve,15000));
 await act('freeze');await act('repay');s=await e.snapshot(m.id);assert.equal(s.values.due,0n);assert.equal(s.values.free,units('100'));
 await assert.rejects(e.action({market:m.id,action:'withdraw_collateral',amount:'100'}),/balance is deauthorized/);
 steps.push({action:'frozen_withdraw_rejected',status:e.state.transactions[0].status});
 await act('restore');await act('withdraw_collateral',{amount:'100'});s=await e.snapshot(m.id);assert.equal(s.values.collateral,0n);
 await writeFile(`${ROOT}out/console/testnet-smoke.json`,JSON.stringify({market:m.id,steps,snapshot:s},(_,v)=>typeof v==='bigint'?v.toString():v,2));
 console.log('Testnet 실제 예치·개시·동결·상환·복구·출금 검증 완료');
}finally{await release();}
