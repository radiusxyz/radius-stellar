// 격리된 두 마켓만 점검함. --run이 없으면 조회만 수행함
// 실행 파일과 별도로 보관하는 plan.json은 설치할 때 해시를 고정함
import assert from 'node:assert/strict'
import fs from 'node:fs'
import {createHash} from 'node:crypto'
import * as S from '@stellar/stellar-sdk'

process.umask(0o077)
const execute = process.argv[2] === '--run'
const source = fs.readFileSync('plan.json')
const digest = createHash('sha256').update(source).digest('hex')
if (execute) assert.equal(process.argv[3], digest, '검증 계획이 변경됨')
const {A, B, accounts, issuer, cash, collateral, router, cv, deadline} = JSON.parse(source)
const {lender, borrower, recipient} = accounts
const network = S.Networks.TESTNET
const coin = new S.Asset('USDC', issuer)
assert.equal(coin.contractId(network), cash)
assert.equal(new S.Asset('WTGXX', issuer).contractId(network), collateral)
const rpc = new S.rpc.Server('https://soroban-testnet.stellar.org', {timeout: 25000})
const now = () => Math.floor(Date.now()/1000)
const delay = ms => new Promise(r => setTimeout(r,ms))
const address = a => new S.Address(a).toScVal()
const amount = x => S.nativeToScVal(x, {type:'i128'})
const str = value => JSON.stringify(value, (_,v) => typeof v==='bigint' ? v.toString() : v, 2)
const read = path => JSON.parse(fs.readFileSync(path))
function save(path, obj) {
  fs.writeFileSync(path+'.tmp', str(obj)+'\n')
  fs.renameSync(path+'.tmp', path)
}
const journal = fs.existsSync('journal.json') ? read('journal.json') : {plan:digest, tx:{}}
assert.equal(journal.plan, digest)
const deposit = 100000000n, principal = 80000000n, shares = 100000000000000n
const net = m => deposit + BigInt(m.due) - principal - BigInt(m.fee)
const preview = assets => shares * (assets+1n) / (shares+1000000n)
const redeem = m => preview(net(m))
for (const m of [A,B]) {
  assert(BigInt(m.due)>principal && BigInt(m.due)<principal+1000000n)
  assert(BigInt(m.fee)>0n && BigInt(m.fee)===(BigInt(m.due)-principal)/10n)
}
const X = S.xdr
const op = (id, method, ...args) => new S.Contract(id).call(method,...args)
assert.deepEqual([A.name,B.name],['A','B'])
assert.equal(new Set([borrower,lender,recipient,issuer]).size,4)
const allowed = new Set([A.id,A.vault,B.id,B.vault,cv,cash,collateral,router])
const entry = (id,tag,...args) => X.LedgerKey.contractData(new X.LedgerKeyContractData({
  contract:new S.Address(id).toScAddress(),
  key:X.ScVal.scvVec([X.ScVal.scvSymbol(tag),...args.map(address)]),
  durability:X.ContractDataDurability.persistent(),
})).toXDR('base64')
const required = [
  entry(A.id,'Position',borrower),entry(A.vault,'Position',borrower),
  entry(A.vault,'Debt'),entry(B.vault,'DeferredFee'),entry(B.vault,'Balance',lender),
  entry(cv,'Accounting')
]
const builder = account => new S.TransactionBuilder(account,{fee:'10000',networkPassphrase:network})
function checkResult(sim, label) {
  if (!S.rpc.Api.isSimulationSuccess(sim) || !sim.result) throw Error(label+' 조회 실패 '+sim.error?.split('\n')[0])
  return S.scValToNative(sim.result.retval)
}

// 조회는 제출하지 않음. 사라진 키를 보관으로 추정하지 않고 RPC 복원 목록에서 확인함
async function snapshot() {
  const archived = new Set()
  const query = async (id,method,...args) => {
    const tx = builder(new S.Account(borrower,'0')).addOperation(op(id,method,...args)).setTimeout(0).build()
    const sim = await rpc.simulateTransaction(tx)
    const value = checkResult(sim,method)
    const data = sim.transactionData.build()
    const keys = data.resources().footprint().readWrite()
    for (const i of data.ext().value()?.archivedSorobanEntries() ?? []) {
      const k = keys[i]
      if (k.switch().name==='contractData') {
        assert(allowed.has(S.Address.fromScAddress(k.contractData().contract()).toString()))
      } else assert.equal(k.switch().name,'contractCode')
      archived.add(k.toXDR('base64'))
    }
    return value
  }
  const book = {}
  for (const m of [A,B]) {
    const v = m.vault
    const fields = [
      ['borrows',v,'totalBorrows'],['accrued',v,'accruedFees'],
      ['debt',v,'outstanding'],['credit',v,'position_due',address(borrower)],
      ['shares',v,'balance',address(lender)],['supply',v,'total_supply'],['decimals',v,'decimals'],
      ['cash',v,'available_cash'],['raw',cash,'balance',address(v)],['fee',v,'deferred_fees'],
      ['allocation',cv,'allocation',address(m.id)],['preview',v,'preview_redeem',amount(shares)],
      ['position',m.id,'position',address(borrower)],['p2',m.id,'debtOf',address(borrower)]
    ]
    const values = {}
    for (let i=0;i<fields.length;i+=4) {
      await Promise.all(fields.slice(i,i+4).map(async ([name,...params]) => {values[name]=await query(...params)}))
    }
    book[m.name]=values
  }
  book.collateral=await query(collateral,'balance',address(cv))
  return {ledger:(await rpc.getLatestLedger()).sequence,book:JSON.parse(str(book)),archived:[...archived].sort()}
}

function verifyBooks(book) {
  for (const m of [A,B]) {
    const v = book[m.name], active = m.name==='A'
    assert.equal(v.decimals,13)
    assert.equal(BigInt(v.shares),shares)
    assert.equal(v.shares,v.supply)
    assert.equal(v.debt,active ? m.due : '0')
    assert.equal(v.debt,v.p2)
    assert.equal(v.debt,v.credit)
    if(active) assert.equal(v.position.due,m.due)
    else assert(v.position == null)
    assert.equal(BigInt(v.allocation),active ? deposit : 0n)
    assert.equal(BigInt(v.fee),active ? 0n : BigInt(m.fee))
    assert.equal(BigInt(v.cash),active ? deposit-principal : net(m))
    assert.equal(BigInt(v.raw),BigInt(v.cash)+BigInt(v.fee))
    // 단일 차입, 연 12%, ACT/360임. P2는 올림하고 상환 전 지분 평가는 내림함
    const numerator = active ? principal*1200n*(BigInt(m.maturity)-BigInt(v.position.opened)) : 0n
    const denominator = 10000n*360n*86400n
    const interest = numerator/denominator
    const base = active ? principal : 0n
    assert.equal(BigInt(v.debt),base+(numerator+denominator-1n)/denominator)
    assert.equal(BigInt(v.borrows),base+interest)
    assert.equal(BigInt(v.accrued),interest/10n)
    assert.equal(BigInt(v.preview),preview(BigInt(v.cash)+base+interest-interest/10n))
  }
  assert.equal(BigInt(book.collateral),2n*deposit)
}

async function inventory() {
  const keys = required.map(k => X.LedgerKey.fromXDR(k,'base64'))
  const r = await rpc.getLedgerEntries(...keys)
  const live = Object.fromEntries(r.entries.map(x=>[x.key.toXDR('base64'),x.liveUntilLedgerSeq]))
  assert(required.every(k=>live[k]>r.latestLedger))
  return {ledger:r.latestLedger,live,firstCheck:Math.max(...Object.values(live))+1}
}

// 제출 전에 해시를 기록함. 결과가 불명확한 거래는 새로 서명하지 않고 같은 해시만 확인함
async function once(label, role, operation, expectation, restore) {
  assert(execute && now()<deadline)
  let row=journal.tx[label]
  if(row?.ledger) return
  if(!row) {
    const actor=accounts[role]
    const account=await rpc.getAccount(actor)
    const b=builder(account)
    if(restore) b.setSorobanData(new S.SorobanDataBuilder().setReadWrite(restore).build())
    const unsigned=b.addOperation(operation).setTimeout(180).build()
    let tx=unsigned
    if(restore) {
      tx=await rpc.prepareTransaction(unsigned)
      const footprint=tx.toEnvelope().v1().tx().ext().value().resources().footprint()
      assert.deepEqual(footprint.readWrite().map(k=>k.toXDR('base64')).sort(),journal.before.archived)
      assert.equal(footprint.readOnly().length,0)
    }
    else if(operation.body().switch().name==='invokeHostFunction') {
      const sim=await rpc.simulateTransaction(unsigned)
      const v=checkResult(sim,label)
      if(expectation!==undefined) assert.equal(v,expectation)
      assert(sim.result.auth.every(a=>a.credentials().switch().name==='sorobanCredentialsSourceAccount'))
      tx=S.rpc.assembleTransaction(unsigned,sim).build()
    }
    assert.equal(tx.source,actor)
    assert.equal(tx.operations.length,1)
    assert(Number(tx.fee)<=(restore?250000000:20000000))
    const signer=S.Keypair.fromSecret(fs.readFileSync('private/'+role,'utf8').trim())
    assert.equal(signer.publicKey(),actor)
    tx.sign(signer)
    row={hash:tx.hash().toString('hex'),role}
    journal.tx[label]=row
    save('journal.json',journal)
    const r=await rpc.sendTransaction(tx)
    assert(['PENDING','DUPLICATE'].includes(r.status),label+' '+r.status)
  }
  for(let i=0;i<50;i++) {
    const r=await rpc.getTransaction(row.hash)
    if(r.status==='SUCCESS') {
      const value=r.returnValue && S.scValToNative(r.returnValue)
      if(expectation!==undefined) assert.equal(value,expectation)
      Object.assign(row,{ledger:r.ledger,fee:r.resultXdr.feeCharged().toString(),value})
      save('journal.json',journal)
      return
    }
    assert.equal(r.status,'NOT_FOUND',label+' '+r.status)
    await delay(1800)
  }
  throw Error('거래 해시 재조회 필요 '+label)
}

async function settle() {
  await once('repay-A','borrower',op(A.id,'repay',address(borrower),address(borrower)),BigInt(A.due))
  if(!journal.afterRepay) {
    const {book}=await snapshot()
    for(const m of [A,B]){
      const row=book[m.name]
      assert.equal(row.debt,'0')
      assert.equal(row.borrows,'0')
      assert.equal(row.accrued,'0')
      assert.equal(row.allocation,'0')
      assert.equal(row.fee,m.fee)
      assert.equal(BigInt(row.shares),shares)
      assert.equal(BigInt(row.raw),net(m)+BigInt(m.fee))
      assert.equal(BigInt(row.preview),redeem(m))
    }
    journal.afterRepay=book
    save('journal.json',journal)
  }
  await once('return-collateral','borrower',op(router,'withdraw',address(borrower),address(A.id),amount(2n*deposit)))
  // 수수료 수령 전용 지갑에만 모의 USDC 신뢰선을 생성함
  await once('enable-fees','recipient',S.Operation.changeTrust({asset:coin,limit:'1'}))
  for(const m of [A,B]){
    await once('collect-'+m.name,'borrower',op(m.id,'collect_fees'),BigInt(m.fee))
    await once('redeem-'+m.name,'lender',op(m.vault,'redeem',amount(shares),address(lender),address(lender),address(lender)),redeem(m))
  }
  const {book,ledger}=await snapshot()
  assert.equal(book.collateral,'0')
  for(const m of [A,B]) {
    const row=book[m.name]
    for(const field of ['debt','fee','shares','supply','allocation','credit','p2','borrows','accrued']) assert.equal(row[field],'0')
    assert.equal(BigInt(row.raw),net(m)-redeem(m))
    assert.equal(row.cash,row.raw)
  }
  const balances={}
  for(const [who,asset,expected] of [
    [lender,cash,redeem(A)+redeem(B)],
    [borrower,cash,10000000n+principal*2n-BigInt(A.due)-BigInt(B.due)],
    [borrower,collateral,2n*deposit],
    [recipient,cash,BigInt(A.fee)+BigInt(B.fee)]
  ]) {
    const tx=builder(new S.Account(borrower,'0')).addOperation(op(asset,'balance',address(who))).setTimeout(0).build()
    const result=checkResult(await rpc.simulateTransaction(tx),'balance')
    assert.equal(result,expected)
    balances[who+'/'+asset]=result
  }
  save('complete.json',{ledger,book,balances,tx:journal.tx})
  return {status:'verified',ledger}
}

async function main() {
  if(fs.existsSync('complete.json')) return {status:'verified',ledger:read('complete.json').ledger}
  if(now()>=deadline) return {status:'expired'}
  assert.equal((await rpc.getNetwork()).passphrase,network)
  if(!fs.existsSync('baseline.json')) {
    assert(!execute,'설치 전 기준 장부 검증 필요')
    const s=await snapshot()
    assert.equal(s.archived.length,0)
    verifyBooks(s.book)
    save('baseline.json',{digest,...s,inventory:await inventory()})
  }
  const baseline=read('baseline.json')
  assert.equal(baseline.digest,digest)
  const ledger=(await rpc.getLatestLedger()).sequence
  const firstCheck=baseline.inventory.firstCheck
  if(ledger<baseline.ledger)throw Error('Testnet 초기화 여부 확인 필요')
  if(!journal.before && ledger<firstCheck) return {status:'waiting',ledger,firstCheck}
  if(!journal.before) {
    const s=await snapshot()
    const missing=required.filter(k=>!s.archived.includes(k))
    if(missing.length) return {status:'waiting-for-archive',ledger,remaining:missing.length}
    verifyBooks(s.book)
    assert.deepEqual(s.book,baseline.book)
    if(!execute)return {status:'ready',ledger,entries:s.archived.length}
    journal.before=s
    save('journal.json',journal)
  }
  if(!execute)return {status:'in-progress',ledger}
  const keys=journal.before.archived.map(x=>X.LedgerKey.fromXDR(x,'base64'))
  assert(keys.length>=required.length && keys.length<=100)
  await once('restore','borrower',S.Operation.restoreFootprint({}),undefined,keys)
  if(!journal.after) {
    const s=await snapshot()
    assert.equal(s.archived.length,0)
    assert.deepEqual(s.book,journal.before.book)
    const restored=await rpc.getLedgerEntries(...keys)
    assert.deepEqual(restored.entries.map(e=>e.key.toXDR('base64')).sort(),journal.before.archived)
    assert(restored.entries.every(e=>e.liveUntilLedgerSeq>restored.latestLedger))
    journal.after={...s,liveUntil:restored.entries.map(e=>e.liveUntilLedgerSeq)}
    save('journal.json',journal)
  }
  return settle()
}
try {
  const result=await main()
  save('status.json',{...result,checked:new Date().toISOString()})
  console.log(str(result))
} catch(err) {
  const error=err.message.slice(0,240)
  save('status.json',{status:'error',error,checked:new Date().toISOString()})
  console.error(error)
  process.exitCode=1
}
