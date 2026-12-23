import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import * as S from '@stellar/stellar-sdk';
import {Engine,ROOT} from './engine.mjs';
import {signOpen} from '../../apps/web/src/scripts/wallet-open.mjs';

const key=S.Keypair.random(),holder=key.publicKey(),pass=S.Networks.TESTNET;
const market=S.StrKey.encodeContract(Buffer.alloc(32,1));
const router=S.StrKey.encodeContract(Buffer.alloc(32,2));
const spec=await S.contract.Spec.fromWasm(await readFile(ROOT+'artifacts/radius_repo_router.wasm'));
const input={market,action:'open',amount:'100',principal:'80',deposit_amount:'100'};
function setup(){
  const e=new Engine();
  e.state.accounts={borrower:holder};
  e.state.contracts={repo_router:router};
  e.state.markets=[{id:market,holder:'borrower',lender:'lender',maturity:1900000000}];
  e.save=async()=>{};
  e.snapshot=async()=>({values:{}});
  e.client=async id=>{assert.equal(id,router);return {spec};};
  return e;
}

test('개설 1회에 신규 예치, 기존 자유 담보 또는 두 담보를 조합하고 별도 사전 예치는 유지함',async()=>{
  const e=setup(),calls=[];
  e.invoke=async(...args)=>{calls.push(args);};
  for(const deposit of ['100','50','0','0.0000000',undefined]){
    await e.action({...input,deposit_amount:deposit});
    assert.equal(calls.length,1);
    const [id,fn,args,actor]=calls.pop();
    assert.deepEqual([id,fn,actor],[router,'open','borrower']);
    assert.equal(spec.funcArgsToScVals(fn,args).length,6);
    assert.deepEqual(args,{market,holder,deposit_amount:BigInt((deposit??'0').split('.')[0])*10000000n,collateral:1000000000n,principal:800000000n,maturity:1900000000n});
  }
  await e.action({...input,action:'deposit_collateral'});
  assert.equal(calls.pop()[1],'deposit');
  for(const bad of ['','-1','0.00000001','1e2',null,{},'NaN'])
    await assert.rejects(e.action({...input,deposit_amount:bad}));
  assert.equal(calls.length,0);
  e.state.markets[0].collateralDecimals=13;
  await e.action({...input,deposit_amount:'0.0000000000001'});
  assert.equal(calls[0][2].deposit_amount,1n);
  assert.equal(calls[0][2].collateral,1000000000000000n);
});

test('지갑 서명 대역으로 개설 1회만 제출하고 재사용과 잘못된 서명을 거부함',async()=>{
  const e=setup();
  let requests=0,signed=0,sent=0;
  e.buildTransaction=async(item,ops)=>{
    assert.equal(ops.length,1);
    const tx=new S.TransactionBuilder(new S.Account(holder,'10'),{fee:'10000',networkPassphrase:pass}).addOperation(ops[0]).setTimeout(300).build();
    assert.equal(tx.operations[0].func.invokeContract().functionName().toString(),'open');
    return tx;
  };
  e.rpc={sendTransaction:async tx=>{sent++;assert.equal(tx.signatures.length,1);return {status:'PENDING'};},
    getTransaction:async()=>({status:'SUCCESS',ledger:123})};
  const wallet={
    requestAccess:async()=>({address:holder}),getNetwork:async()=>({networkPassphrase:pass}),
    signTransaction:async(xdr,opts)=>{
      signed++;assert.deepEqual(opts,{address:holder,networkPassphrase:pass});
      const tx=S.TransactionBuilder.fromXDR(xdr,pass);tx.sign(key);
      return {signedTxXdr:tx.toXDR(),signerAddress:holder};
    }
  };
  const prepared=await signOpen(wallet,async(path,data)=>{
    assert.equal(path,'/api/open/prepare');return e.prepareWalletOpen(data);
  },input,holder,()=>requests++);
  assert.deepEqual([requests,signed,sent],[1,1,0]);
  for(const mode of ['unsigned','other','extra','changed']){
    const tx=S.TransactionBuilder.fromXDR(e.walletDraft.tx.toXDR(),pass);
    if(mode==='other'||mode==='extra')tx.sign(S.Keypair.random());
    if(mode==='extra')tx.sign(key);
    if(mode==='changed'){
      const other=S.TransactionBuilder.cloneFrom(tx,{fee:'12000'}).build();other.sign(key);
      await assert.rejects(e.submitWalletOpen({...prepared,signedXdr:other.toXDR()}),/일치하지/);
    } else await assert.rejects(e.submitWalletOpen({...prepared,signedXdr:tx.toXDR()}),/서명 1개/);
  }
  assert.equal(sent,0);
  const item=await e.submitWalletOpen(prepared);
  assert.deepEqual([item.status,item.signatureCount,item.operationCount,item.ledger],['success',1,1,123]);
  await assert.rejects(e.submitWalletOpen(prepared),/유효한/);
  assert.deepEqual([sent,e.state.transactions.length],[1,1]);
});

test('지갑 주소와 네트워크 불일치, 서명 거절에는 개설을 제출하지 않음',async()=>{
  const e=setup();
  await assert.rejects(e.prepareWalletOpen({...input,address:'other'}),/보유자/);
  for(const mode of ['address','network','rejected']){
    let requests=0;
    const wallet={requestAccess:async()=>({address:mode==='address'?'other':holder}),
      getNetwork:async()=>({networkPassphrase:mode==='network'?S.Networks.PUBLIC:pass}),
      signTransaction:async()=>({error:{message:'거절'}})};
    const api=async()=>({address:holder,networkPassphrase:pass});
    await assert.rejects(signOpen(wallet,api,input,holder,()=>requests++),/거절|보유자|Testnet/);
    assert.equal(requests,mode==='rejected'?1:0);
  }
});

test('추가 승인이 필요한 시뮬레이션은 로컬 키로 대신 서명하지 않음',async()=>{
  const e=setup();
  e.rpc={getAccount:async()=>new S.Account(holder,'1'),simulateTransaction:async()=>({
    transactionData:{},result:{auth:[{credentials:()=>({switch:()=>({name:'sorobanCredentialsAddress'})})}]}
  })};
  await assert.rejects(e.prepareWalletOpen({...input,address:holder}),/단일 승인/);
  assert.equal(e.walletDraft,undefined);
});

function openingEvent({id=market,who=holder,p1=800000000n,p2=800266451n,maturity=1900000000n,ok=true}={}) {
  const x=S.xdr;
  const data=S.nativeToScVal({holder:who,p1,p2,maturity},{
    type:{holder:['symbol','address'],p1:['symbol','i128'],p2:['symbol','i128'],maturity:['symbol','u64']}
  });
  return new x.DiagnosticEvent({inSuccessfulContractCall:ok,event:new x.ContractEvent({
    ext:new x.ExtensionPoint(0),contractId:S.StrKey.decodeContract(id),type:x.ContractEventType.contract(),
    body:new x.ContractEventBody(0,new x.ContractEventV0({topics:[x.ScVal.scvSymbol('position_opened')],data}))
  })});
}

function previewEngine(events) {
  const e=setup();
  e.rpc={
    getAccount:async address=>new S.Account(address,'10'),
    simulateTransaction:async tx=>{
      assert.equal(tx.source,holder);
      assert.equal(tx.signatures.length,0);
      assert.equal(tx.operations.length,1);
      assert.equal(tx.operations[0].func.invokeContract().functionName().toString(),'open');
      return {transactionData:{},latestLedger:123,events,
        result:{auth:[{credentials:()=>S.xdr.SorobanCredentials.sorobanCredentialsSourceAccount()}]}};
    }
  };
  return e;
}

test('예상 P2는 해당 마켓의 이벤트에서만 읽으며 지갑 초안과 거래 이력을 유지함',async()=>{
  const e=previewEngine([openingEvent({id:router}),openingEvent({ok:false}),openingEvent()]);
  e.walletDraft={id:'unchanged'};
  assert.deepEqual(await e.previewBorrow(input),{
    market,ledger:123,principal:800000000n,maturity:1900000000n,p2:800266451n
  });
  assert.equal(e.walletDraft.id,'unchanged');
  assert.deepEqual(e.state.transactions,[]);
});

test('추가 차입 시 잠금량과 신규 예치량이 0이어도 전체 P2를 반환함',async()=>{
  const e=previewEngine([openingEvent({p1:50000000n,p2:850278575n})]);
  const quote=await e.previewBorrow({...input,amount:'0',deposit_amount:'0',principal:'5'});
  assert.equal(quote.p2,850278575n);
});

test('이벤트 누락, 중복, 보유자·원금·만기 불일치 또는 RPC 실패 시 견적을 반환하지 않음',async()=>{
  for(const events of [[],[openingEvent(),openingEvent()],[openingEvent({who:S.Keypair.random().publicKey()})],
    [openingEvent({p1:1n})],[openingEvent({maturity:1n})],[openingEvent({p2:1n})]]){
    await assert.rejects(previewEngine(events).previewBorrow(input),/상환액/);
  }
  const e=previewEngine([]);
  e.rpc.simulateTransaction=async()=>({error:'Not eligible'});
  await assert.rejects(e.previewBorrow(input),/시뮬레이션 실패/);
});
