import fs from 'node:fs'
import assert from 'node:assert/strict'
import * as S from '@stellar/stellar-sdk'
import {createHash} from 'node:crypto'
import os from 'node:os'
import {join} from 'node:path'
import test from 'node:test'
// SDK 응답을 대역으로 처리함. 실제 Testnet 증거와 분리함
test('보관 전에는 서명하지 않고 복원·정산을 단계별로 한 번만 실행함',async t=>{
  const dir=fs.mkdtempSync(join(os.tmpdir(),'archive-test-'))
  const original=process.cwd(),args=process.argv.slice()
  t.after(()=>{
   process.chdir(original)
   process.argv=args
   fs.rmSync(dir,{recursive:true,force:true})
  })
  process.chdir(dir)
  fs.mkdirSync('private',{mode:0o700})
  const accounts={}
  for (const name of ['lender','borrower','recipient']){
   const k=S.Keypair.random();accounts[name]=k.publicKey()
   fs.writeFileSync('private/'+name,k.secret(),{mode:0o600})
  }
  const issuer=S.Keypair.random().publicKey(),net=S.Networks.TESTNET
  const id=n=>S.StrKey.encodeContract(Buffer.alloc(32,n))
  const A={id:id(1),vault:id(2),name:'A',maturity:4239,due:'80001000',fee:'100'},B={id:id(3),vault:id(4),name:'B',due:'80001000',fee:'100'}
  const plan={accounts,A,B,issuer,cv:id(5),router:id(6),cash:new S.Asset('USDC',issuer).contractId(net),collateral:new S.Asset('WTGXX',issuer).contractId(net),deadline:Math.floor(Date.now()/1000)+500}
  fs.writeFileSync('plan.json',JSON.stringify(plan))
  let ledger=10, archive=[], restored=false, repaid=false,claimed=0,paid=0,withdrawn=false,total=0, pending
  const X=S.xdr
  const val=x=>x===13?X.ScVal.scvU32(13):x===undefined?X.ScVal.scvVoid():typeof x==='bigint'?S.nativeToScVal(x,{type:'i128'}):S.nativeToScVal(x)
  const mocks={
   getNetwork:async()=>({passphrase:net}),
   getLatestLedger:async()=>({sequence:ledger}),
   getAccount:async a=>new S.Account(a,'1'),
   getLedgerEntries:async(...ks)=>{
     if(!archive.length)archive=ks
     return {entries:ks.map(key=>({key,liveUntilLedgerSeq:ledger+10})),latestLedger:ledger}
   },
   prepareTransaction:async x=>x,
   simulateTransaction:async tx=>{
    const fn=tx.operations[0].func.invokeContract()
    const at=S.Address.fromScAddress(fn.contractAddress()).toString(),f=fn.functionName().toString()
    const who=fn.args().map(S.scValToNative)[0]
    const m=at===A.id||at===A.vault||at===plan.cv&&who===A.id||who===A.vault?A:B
    const open=m===A&&!repaid, bit=m===A?1:2
    const debt=open?80001000n:0n,held=paid&bit?0n:100000000000000n
    const fee=!open&&!(claimed&bit)?100n:0n
    const cash=open?20000000n:held?100000900n:1n
    const dict={outstanding:debt,position_due:debt,decimals:13,available_cash:cash,deferred_fees:fee,allocation:open?100000000n:0n,preview_redeem:100000899n,debtOf:debt,total_supply:held,totalBorrows:open?80000999n:0n,accruedFees:open?99n:0n,position:open?{due:debt,opened:1000n}:undefined,redeem:100000899n,collect_fees:100n,repay:80001000n,withdraw:undefined}
    if(f==='balance')dict.balance=at===plan.collateral?(withdrawn===(who===accounts.borrower)?200000000n:0n):at===plan.cash?({[accounts.lender]:200001798n,[accounts.recipient]:200n,[accounts.borrower]:9998000n}[who]??cash+fee):held
    assert(f in dict)
    const data=new S.SorobanDataBuilder().setReadWrite(archive).build()
    if(ledger>20&&!restored)data.ext(new X.SorobanTransactionDataExt(1,new X.SorobanResourcesExtV0({archivedSorobanEntries:archive.map((_,i)=>i)})))
    return {_parsed:true,latestLedger:ledger,minResourceFee:'10000',transactionData:new S.SorobanDataBuilder(data),result:{retval:val(dict[f]),auth:[]}}
   },
   sendTransaction:async tx=>{
     assert.equal(tx.signatures.length,1);total++;pending=undefined
     const op=tx.operations[0]
     if(op.type==='restoreFootprint')restored=true
     if(op.type==='invokeHostFunction'){
       const iv=op.func.invokeContract(),f=iv.functionName().toString(),at=S.Address.fromScAddress(iv.contractAddress()).toString()
       if(f==='repay'){assert(restored);repaid=true;pending=80001000n}
       if(f==='withdraw')withdrawn=true
       if(f==='collect_fees'){claimed|=at===A.id?1:2;pending=100n}
       if(f==='redeem'){paid|=at===A.vault?1:2;pending=100000899n}
     }
     return {status:'PENDING'}
   },
   getTransaction:async hash=>({status:'SUCCESS',ledger:++ledger,resultXdr:{feeCharged:()=>10000n},returnValue:val(pending)})
  }
  for(const [name,method] of Object.entries(mocks)) t.mock.method(S.rpc.Server.prototype,name,method)
  const run=async n=>import('./archive-testnet.mjs?r='+n)
  await run(1)
  process.argv[2]='--run'
  process.argv[3]=createHash('sha256').update(fs.readFileSync('plan.json')).digest('hex')
  await run(2)
  assert.equal(total,0)
  ledger=30
  await run(3)
  assert(fs.existsSync('complete.json'))
  assert.equal(total,8)
  await run(4)
  assert.equal(total,8)
  assert.equal(JSON.parse(fs.readFileSync('status.json')).status,'verified')
})
