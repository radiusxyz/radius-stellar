// 독립적인 v3 이상 mock Testnet 마켓 전용. 재실행 시 기존 개설 해시만 다시 검증함
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import * as S from '@stellar/stellar-sdk';
import {Engine,units} from './engine.mjs';
import {acquireLock} from './lock.mjs';

const release=await acquireLock();
try {
  if(!process.env.CONSOLE_DIRECTORY)throw Error('검증 전용 CONSOLE_DIRECTORY가 필요합니다.');
  const e=await new Engine().load();
  const {accounts,contracts,markets,transactions}=e.state;
  assert.ok(e.state.ready && e.state.version>=3 && e.state.network==='testnet');
  assert.equal((await e.rpc.getNetwork()).passphrase,S.Networks.TESTNET);
  const [m]=markets;
  assert.equal(markets.length,1,'검증용 기본 마켓 하나만 사용하세요.');
  for(const [key,code] of [['cash','RCASH'],['collateral','RCOLL']])
    assert.equal(contracts[key],new S.Asset(code,accounts.issuer).contractId(S.Networks.TESTNET));
  assert.equal(m.collateral,contracts.collateral);
  const holder=accounts[m.holder];
  for(const item of transactions.filter(t=>['pending','submitting'].includes(t.status))){
    await e.recheck(item.hash);
    assert.equal(item.status,'success','기존 거래를 먼저 확인하세요.');
  }
  const history=()=>transactions.filter(t=>t.market===m.id && t.open && t.status==='success');
  let [item]=history();
  if(!item){
    const s=await e.snapshot(m.id);
    assert.deepEqual(s.errors,{});
    assert.equal(s.values.collateral,0n);
    assert.equal(s.values.due,0n);
    assert.ok(!s.values.matured);
    if(s.values.cash===0n)await e.action({market:m.id,action:'deposit_cash',amount:'100'});
    else assert.equal(s.values.cash,units('100'));
    const count=transactions.length;
    const seq=(await e.rpc.getAccount(holder)).sequenceNumber();
    item=await e.action({action:'open',market:m.id,deposit_amount:'100',amount:'100',principal:'80'});
    assert.equal(transactions.length-count,1);
    assert.equal(BigInt(item.sequence),BigInt(seq)+1n);
    assert.equal((await e.rpc.getAccount(holder)).sequenceNumber(),item.sequence);
  }
  assert.equal(history().length,1);
  const res=await e.rpc.getTransaction(item.hash);
  assert.equal(res.status,'SUCCESS');
  assert.equal(res.ledger,item.ledger);
  const tx=S.TransactionBuilder.fromXDR(res.envelopeXdr,S.Networks.TESTNET);
  assert.equal(tx.hash().toString('hex'),item.hash);
  assert.equal(tx.source,holder);
  assert.equal(tx.signatures.length,1);
  assert.ok(S.Keypair.fromPublicKey(holder).verify(tx.hash(),tx.signatures[0].signature()));
  assert.equal(tx.operations.length,1);
  const [op]=tx.operations;
  assert.equal(op.auth.length,1);
  assert.equal(op.auth[0].credentials().switch().name,'sorobanCredentialsSourceAccount');
  const call=op.func.invokeContract();
  assert.equal(S.Address.fromScAddress(call.contractAddress()).toString(),contracts.repo_router);
  assert.equal(call.functionName().toString(),'open');
  assert.deepEqual(call.args().map(v=>S.scValToNative(v)),[holder,m.id,units('100'),units('100'),units('80'),BigInt(m.maturity)]);
  const before=item.before.values,after=item.after.values;
  for(const [key,delta] of Object.entries({holderCollateral:-100,collateral:100,recorded:100,free:0,cash:-80,holderCash:80}))
    assert.equal(BigInt(after[key])-BigInt(before[key]),BigInt(delta)*units('1'),key);
  assert.equal(BigInt(after.allocations.find(a=>a.market===m.id).amount),units('100'));
  assert.equal(BigInt(after.position.principal),units('80'));
  assert.ok(BigInt(after.position.due)>=units('80'));
  const report={network:'testnet',market:m.id,router:contracts.repo_router,signer:item.open.signer,
    hash:item.hash,ledger:res.ledger,signatures:tx.signatures.length,operations:tx.operations.length,
    authorizations:op.auth.length,deposit:'100 RCOLL',locked:'100 RCOLL',principal:'80 RCASH'};
  await writeFile(e.directory+'/verify-open.json',JSON.stringify(report,null,2)+'\n');
  console.log(report);
} finally {await release();}
