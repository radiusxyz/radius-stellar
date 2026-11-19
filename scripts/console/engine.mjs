// Testnet 검증 전용 실행기. 키는 out/console에만 보관하고 브라우저에는 공개 주소만 전달한다.
import { readFile, writeFile, mkdir, rename } from 'node:fs/promises';
import { randomBytes, createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import * as S from '@stellar/stellar-sdk';
export const ROOT = fileURLToPath(new URL('../../', import.meta.url));
const DIR = process.env.CONSOLE_DIRECTORY || `${ROOT}out/console`;
const RPC = 'https://soroban-testnet.stellar.org';
const PASS = S.Networks.TESTNET;
const server = new S.rpc.Server(RPC);
const json = value => JSON.stringify(value, (_, v) => typeof v === 'bigint' ? v.toString() : v, 2);
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const roles = ['issuer', 'borrower', 'lender', 'liquidator'];
const modules = ['collateral_vault','collateral_vault_factory','lending_vault','participant_registry','fixed_price_adapter','repo_router','repo_market','market_factory','maturity_controller'];
export function units(value) {
  if (!/^(0|[1-9]\d*)(\.\d{1,7})?$/.test(String(value))) throw new Error('수량은 양수 소수점 7자리 이내로 입력하세요.');
  const [a,b=''] = String(value).split('.');
  const n = BigInt(a)*10000000n + BigInt(b.padEnd(7,'0'));
  if(n <= 0n || n > 1000000000000000000n) throw new Error('수량 범위를 확인하세요.');
  return n;
}
export function predictAddress(deployer,salt) {
  const preimage = S.xdr.HashIdPreimage.envelopeTypeContractId(new S.xdr.HashIdPreimageContractId({
    networkId:S.hash(Buffer.from(PASS)),
    contractIdPreimage:S.xdr.ContractIdPreimage.contractIdPreimageFromAddress(new S.xdr.ContractIdPreimageFromAddress({address:new S.Address(deployer).toScAddress(),salt})),
  }));
  return S.StrKey.encodeContract(S.hash(preimage.toXDR()));
}
export class Engine {
  constructor({directory=DIR,deploymentNamespace=process.env.CONSOLE_DEPLOYMENT_NAMESPACE || 'radius-console-fixed-v1'}={}) { this.directory=directory;this.deploymentNamespace=deploymentNamespace; }
  rpc = server;
  state = { version:1, network:'testnet', rpcUrl:RPC, accounts:{}, contracts:{}, hashes:{}, markets:[], vaults:[], transactions:[], steps:{}, ready:false };
  keys = {};
  clients = new Map();
  async load() {
    await mkdir(this.directory,{recursive:true,mode:0o700});
    try { this.state = JSON.parse(await readFile(`${this.directory}/state.json`,'utf8')); } catch(e) { if(e.code!=='ENOENT') throw e; }
    try { const seeds=JSON.parse(await readFile(`${this.directory}/keys.json`,'utf8'));for(const [r,s] of Object.entries(seeds))this.keys[r]=S.Keypair.fromSecret(s); } catch(e) { if(e.code!=='ENOENT') throw e; }
    return this;
  }
  async save() { await writeFile(`${this.directory}/state.tmp`,json(this.state),{mode:0o600});await rename(`${this.directory}/state.tmp`,`${this.directory}/state.json`); }
  publicState() { return this.state; }
  async record(item) { this.state.transactions.unshift(item); await this.save(); }
  async finish(tx,item) {
    tx.sign(this.keys[item.actor]); item.hash=tx.hash().toString('hex');item.timeBounds=tx.timeBounds;item.sequence=tx.sequence;item.source=tx.source;item.status='submitting';await this.save();
    const response=await server.sendTransaction(tx);
    if(response.status==='ERROR') throw new Error(`거래 제출 거부: ${response.errorResult?.toXDR('base64') || response.status}`);
    if(response.status==='TRY_AGAIN_LATER') throw new Error('RPC 혼잡: 거래 해시를 재조회한 뒤 다시 시도하세요.');
    item.status='pending';await this.save();
    for(let i=0;i<90;i++) {
      const result=await server.getTransaction(item.hash);
      if(result.status==='SUCCESS') {
        item.status='success';item.ledger=result.ledger;item.confirmedAt=new Date().toISOString();
        item.returnValue=result.returnValue ? S.scValToNative(result.returnValue) : null;
        await this.save();return result;
      }
      if(result.status==='FAILED') throw new Error(`원장 실행 실패: ${result.resultXdr?.toXDR('base64') || 'FAILED'}`);
      await sleep(1000);
    }
    item.status='pending';await this.save();throw new Error('확정 대기 시간 초과. 거래를 재제출하지 말고 상태를 재조회하세요.');
  }
  async transact(label,actor,ops,soroban=true,signers=[actor]) {
    const item={id:randomBytes(12).toString('hex'),label,actor,status:'simulating',createdAt:new Date().toISOString()};
    await this.record(item);
    try {
      const account=await server.getAccount(this.keys[actor].publicKey());
      let builder=new S.TransactionBuilder(account,{fee:'10000',networkPassphrase:PASS}).setTimeout(300);
      for(const op of ops)builder.addOperation(op);
      let tx=builder.build();
      if(soroban) {
        const sim=await server.simulateTransaction(tx,undefined,'record_allow_nonroot');
        if(!S.rpc.Api.isSimulationSuccess(sim)) throw new Error(`시뮬레이션 실패: ${sim.error || '복구 또는 자원 확인 필요'}`);
        item.simulation={minResourceFee:sim.minResourceFee,latestLedger:sim.latestLedger};
        if(sim.result)for(let i=0;i<sim.result.auth.length;i++) {
          const entry=sim.result.auth[i];
          if(entry.credentials().switch().name==='sorobanCredentialsSourceAccount')continue;
          const address=S.Address.fromScAddress(entry.credentials().address().address()).toString();
          const role=signers.find(r=>this.keys[r]?.publicKey()===address);
          if(!role)throw new Error(`이 작업에서 허용하지 않은 추가 서명: ${address}`);
          sim.result.auth[i]=await S.authorizeEntry(entry,this.keys[role],sim.latestLedger+100,PASS);
        }
        tx=S.rpc.assembleTransaction(tx,sim).build();
      }
      return await this.finish(tx,item);
    } catch(e) {
      if(item.status!=='pending' && item.status!=='submitting')item.status='failed';
      // 명확한 원장 실패·제출 거부만 failed로 확정한다. 통신 실패는 해시 재조회가 필요하다.
      if(/원장 실행 실패|거래 제출 거부/.test(e.message))item.status='failed';
      item.error=e.message;await this.save();throw e;
    }
  }
  async client(id) {
    // 병렬 잔액 조회가 동일한 WASM 인터페이스를 중복 다운로드하지 않도록 Promise를 공유한다.
    if(!this.clients.has(id))this.clients.set(id,S.contract.Client.from({contractId:id,rpcUrl:RPC,networkPassphrase:PASS,publicKey:this.keys.borrower?.publicKey()}).catch(e=>{this.clients.delete(id);throw e;}));
    return this.clients.get(id);
  }
  async invoke(id,method,args={},actor='borrower',label=method,signers=[actor]) {
    const c=await this.client(id);
    if(method==='repay_accrued_at')try{c.spec.getFunc(method);}catch{throw new Error('현재 시장은 이자 계산 시각 고정 상환을 지원하지 않는 이전 배포입니다. 최신 계약으로 생성한 시장에서 실행하세요.');}
    const result=await this.transact(label,actor,[new S.Contract(id).call(method,...c.spec.funcArgsToScVals(method,args))],true,signers);
    return result.returnValue ? c.spec.funcResToNative(method,result.returnValue) : null;
  }
  async read(id,method,args={}) {
    const c=await this.client(id);const tx=await c[method](...(c.spec.getFunc(method).inputs().length ? [args] : []));return tx.result;
  }
  async once(name,work) { if(this.state.steps[name])return;await work();this.state.steps[name]=true;await this.save(); }
  async bootstrap() {
    if(this.state.contracts.price_adapter && !this.state.contracts.fixed_price_adapter) {
      throw new Error('기존 PriceAdapter 배포 상태입니다. 기존 시장은 그대로 유지됩니다. FixedPriceAdapter 신규 배포는 별도 directory와 deploymentNamespace의 Engine으로 실행하세요.');
    }

    if(this.state.ready && this.state.markets.every(m=>m.collateralVault))return;
    for(const item of this.state.transactions.filter(t=>['pending','submitting'].includes(t.status))) {
      await this.recheck(item.hash);
      if(['pending','submitting'].includes(item.status))throw new Error(`미확정 거래를 먼저 확인하세요: ${item.hash}`);
    }
    for(const role of roles)if(!this.keys[role])this.keys[role]=S.Keypair.random();
    await writeFile(`${this.directory}/keys.json`,json(Object.fromEntries(roles.map(r=>[r,this.keys[r].secret()]))),{mode:0o600});
    this.state.accounts=Object.fromEntries(roles.map(r=>[r,this.keys[r].publicKey()]));await this.save();
    for(const role of roles)await this.once(`fund-${role}`,async()=>{
      try { await server.getAccount(this.keys[role].publicKey()); }
      catch { const res=await fetch(`https://friendbot.stellar.org?addr=${this.keys[role].publicKey()}`);if(!res.ok)throw new Error(`Friendbot ${role}: ${res.status}`);await res.json(); }
    });
    await this.once('flags',()=>this.transact('mock 발행자 승인·동결·회수 플래그','issuer',[S.Operation.setOptions({setFlags:S.AuthRequiredFlag|S.AuthRevocableFlag|S.AuthClawbackEnabledFlag})],false));
    const assets={cash:new S.Asset('RCASH',this.state.accounts.issuer),collateral:new S.Asset('RCOLL',this.state.accounts.issuer)};
    for(const [name,asset] of Object.entries(assets)) {
      this.state.contracts[name]=asset.contractId(PASS);
      await this.once(`sac-${name}`,()=>this.transact(`${name} SAC 배포`,'issuer',[S.Operation.createStellarAssetContract({asset})]));
      for(const role of roles.filter(r=>r!=='issuer')) {
        await this.once(`trust-${name}-${role}`,()=>this.transact(`${role} ${name} trustline`,role,[S.Operation.changeTrust({asset})],false));
        await this.once(`auth-${name}-${role}`,()=>this.transact(`${role} ${name} 보유 승인`,'issuer',[S.Operation.setTrustLineFlags({asset,trustor:this.state.accounts[role],flags:{authorized:true}})],false));
        await this.once(`mint-${name}-${role}`,()=>this.transact(`${role} ${name} mock 지급`,'issuer',[S.Operation.payment({asset,destination:this.state.accounts[role],amount:name==='cash'?'10000':'1000'})],false));
      }
    }
    for(const name of modules)await this.once(`upload-${name}`,async()=>{
      const wasm=await readFile(`${ROOT}artifacts/radius_${name}.wasm`);
      const hash=createHash('sha256').update(wasm).digest('hex');
      await this.transact(`${name} WASM 업로드`,'issuer',[S.Operation.uploadContractWasm({wasm})]);this.state.hashes[name]=hash;
    });
    const names=['participant_registry','repo_router','maturity_controller','fixed_price_adapter','collateral_vault_factory','market_factory'];
    for(const name of names) {
      const salt=S.hash(Buffer.from(`${this.deploymentNamespace}:${name}`));
      this.state.contracts[name]=predictAddress(this.state.accounts.issuer,salt);
    }
    await this.save();const c=this.state.contracts;
    const configs={
      participant_registry:{admin:this.state.accounts.issuer,factory:c.market_factory},
      repo_router:{factory:c.market_factory,registry:c.participant_registry,vault_factory:c.collateral_vault_factory},
      maturity_controller:{factory:c.market_factory,registry:c.participant_registry},
      fixed_price_adapter:{config:{factory:c.market_factory,assets:[c.collateral,c.cash]}},
      collateral_vault_factory:{wasm_hash:Buffer.from(this.state.hashes.collateral_vault,'hex'),router:c.repo_router,market_factory:c.market_factory},
      market_factory:{router:c.repo_router,registry:c.participant_registry,vault_factory:c.collateral_vault_factory,controller:c.maturity_controller,adapter:c.fixed_price_adapter,market_hash:Buffer.from(this.state.hashes.repo_market,'hex'),vault_hash:Buffer.from(this.state.hashes.lending_vault,'hex'),base_assets:[c.collateral,c.cash],max_depth:3},
    };
    for(const name of names)await this.once(`deploy-${name}`,async()=>{
      const wasm=await readFile(`${ROOT}artifacts/radius_${name}.wasm`);const spec=await S.contract.Spec.fromWasm(wasm);
      await this.transact(`${name} 배포`,'issuer',[S.Operation.createCustomContract({address:new S.Address(this.state.accounts.issuer),salt:S.hash(Buffer.from(`${this.deploymentNamespace}:${name}`)),wasmHash:Buffer.from(this.state.hashes[name],'hex'),constructorArgs:spec.funcArgsToScVals('__constructor',configs[name])})]);
    });
    if(!this.state.markets.length)await this.createMarket({label:'기본 Repo',lender:'lender',holder:'borrower',duration:'86400'});
    // 시장 생성은 이미 확정됐지만 후속 승인·볼트 배포가 끊긴 경우 같은 시장에서 재개한다.
    for(const m of this.state.markets)if(!m.collateralVault) {
      await this.invoke(c.cash,'set_authorized',{id:m.lendingVault,authorize:true},'issuer','LendingVault 현금 수령 승인');
      m.collateralVault=await this.ensureVault(m.holder,m.collateral);await this.save();
    }
    this.state.ready=true;await this.save();
  }
  async ensureVault(role,asset) {
    const owner=this.state.accounts[role];const f=this.state.contracts.collateral_vault_factory;
    let v=this.state.vaults.find(v=>v.owner===owner&&v.asset===asset);
    if(v)return v.id;
    let id=await this.read(f,'vault_of',{owner,asset});
    if(!id) {
      id=await this.read(f,'vault_address',{owner,asset});
      if(asset===this.state.contracts.collateral || asset===this.state.contracts.cash)await this.invoke(asset,'set_authorized',{id,authorize:true},'issuer','담보 볼트 보유 승인');
      id=await this.invoke(f,'deploy',{owner,asset},role,'담보 볼트 배포');
    }
    if(id?.isOk) id=id.unwrap();
    this.state.vaults.push({id,owner,role,asset});await this.save();return id;
  }
  async createMarket(input) {
    const yearBasisDays=Number(input.yearBasisDays ?? 360);
    if(!Number.isSafeInteger(yearBasisDays)||yearBasisDays<1||yearBasisDays>4294967295)throw new Error('연간 일수 기준은 1~4294967295의 정수여야 합니다.');
    const duration=Number(input.duration || 86400);
    if(!Number.isSafeInteger(duration)||duration<60||duration>2592000)throw new Error('만기는 60초~30일 범위입니다.');
    const lender=input.lender || 'lender',holder=input.holder || 'borrower';
    if(!['borrower','lender','liquidator'].includes(lender)||!['borrower','lender','liquidator'].includes(holder)||lender===holder)throw new Error('서로 다른 대여자와 차입자를 선택하세요.');
    const lower=input.lowerMarket ? this.state.markets.find(m=>m.id===input.lowerMarket) : null;
    if(input.lowerMarket&&!lower)throw new Error('하위 시장을 찾을 수 없습니다.');
    const collateral=lower?.lendingVault || this.state.contracts.collateral;
    const now=Math.floor(Date.now()/1000);const maturity=lower ? Math.min(now+duration,Number(lower.maturity)) : now+duration;
    const params={lender:this.state.accounts[lender],collateral,cash:this.state.contracts.cash,adapter:this.state.contracts.fixed_price_adapter||this.state.contracts.price_adapter,maturity:BigInt(maturity),rate_bps:1200,year_basis_days:yearBasisDays,borrow_ltv:9200,liquidation_ltv:9500,max_discount:200,notice:30n,ladder:60n,cure:60n,priority:30n,min_principal:1000000n};
    const result=await this.invoke(this.state.contracts.market_factory,'create_market',{params},lender,'시장 + LendingVault 생성');
    const [id,lendingVault]=result;const m={id,lendingVault,lender,holder,collateral,maturity,yearBasisDays,label:String(input.label||`Repo ${this.state.markets.length+1}`).slice(0,60),lowerMarket:lower?.id||null};
    this.state.markets.push(m);await this.save();
    await this.invoke(this.state.contracts.cash,'set_authorized',{id:lendingVault,authorize:true},'issuer','LendingVault 현금 수령 승인');
    m.collateralVault=await this.ensureVault(holder,collateral);await this.save();return m;
  }
  async snapshot(id,{concurrency=4}={}) {
    if(!Number.isInteger(concurrency)||concurrency<1||concurrency>16)throw new Error('조회 동시 실행 수는 1~16이어야 합니다.');
    const m=this.state.markets.find(m=>m.id===id);if(!m)return null;
    const c=this.state.contracts;const holder=this.state.accounts[m.holder],lender=this.state.accounts[m.lender];
    // SAC.balance는 id, LendingVault.balance는 account라는 ABI 인자를 사용한다.
    const jobs={cash:()=>this.read(m.lendingVault,'available_cash'),debt:()=>this.read(m.lendingVault,'outstanding'),totalAssets:()=>this.read(m.lendingVault,'total_assets'),lenderShares:()=>this.read(m.lendingVault,'balance',{account:lender}),collateral:()=>this.read(m.collateralVault,'total_assets'),recorded:()=>this.read(m.collateralVault,'recorded_total'),free:()=>this.read(m.collateralVault,'unencumbered'),allocations:()=>this.read(m.collateralVault,'allocations'),position:()=>this.read(m.id,'position',{holder}),due:()=>this.read(m.id,'debtOf',{account:holder}),holderCash:()=>this.read(c.cash,'balance',{id:holder}),holderCollateral:()=>this.read(m.collateral,'balance',m.lowerMarket?{account:holder}:{id:holder}),lenderCash:()=>this.read(c.cash,'balance',{id:lender}),paused:()=>this.read(c.participant_registry,'openings_paused')};
    if(m.collateral===c.collateral)jobs.authorized=()=>this.read(c.collateral,'authorized',{id:m.collateralVault});
    const values={},errors={};const entries=Object.entries(jobs);
    for(let i=0;i<entries.length;i+=concurrency)await Promise.all(entries.slice(i,i+concurrency).map(async([k,fn])=>{try{values[k]=await fn();}catch(e){errors[k]=e.message;}}));
    const ledger=await this.rpc.getLatestLedger();return {market:id,readAt:new Date().toISOString(),ledger:ledger.sequence,values,errors};
  }
  async action(input,{captureSnapshots=true}={}) {
    const m=this.state.markets.find(m=>m.id===input.market);if(!m)throw new Error('시장을 선택하세요.');
    const before=captureSnapshots?await this.snapshot(m.id):null;const h=this.state.accounts[m.holder],l=this.state.accounts[m.lender],c=this.state.contracts;
    const amount=()=>units(input.amount);const idBefore=this.state.transactions[0]?.id;
    try {
      switch(input.action) {
        case 'deposit_cash':await this.invoke(m.lendingVault,'deposit',{amount:amount(),receiver:l,from:l,operator:l},m.lender,'대여자 현금 예치');break;
        case 'deposit_collateral':await this.invoke(m.collateralVault,'deposit',{amount:amount()},m.holder,'담보 예치');break;
        case 'withdraw_collateral':await this.invoke(c.repo_router,'withdraw',{holder:h,market:m.id,amount:amount()},m.holder,'자유 담보 인출·최종 건전성 검사');break;
        case 'withdraw_cash':await this.invoke(m.lendingVault,'withdraw',{amount:amount(),receiver:l,owner:l,operator:l},m.lender,'대여자 현금 인출');break;
        case 'open':await this.invoke(c.repo_router,'open',{holder:h,market:m.id,deposit_amount:0n,collateral:amount(),principal:units(input.principal),maturity:BigInt(m.maturity)},m.holder,'Repo 개시');break;
        case 'repay':{const r=input.actor||m.holder;if(!['borrower','lender','liquidator'].includes(r)||!this.state.accounts[r])throw new Error('납부자 오류');await this.invoke(m.id,'repay',{account:h,payer:this.state.accounts[r]},r,'만기 이후 전액 상환');break;}
        case 'repay_accrued':throw new Error('TODO: 조기 상환은 현재 지원하지 않습니다. 만기 이후 repay를 사용하세요.');
        case 'margin':await this.invoke(m.id,'check_margin',{holder:h},m.holder,'담보 부족 검사');break;
        case 'top_up':await this.invoke(c.repo_router,'top_up',{holder:h,market:m.id,deposit_amount:0n,amount:amount()},m.holder,'자유 담보 추가 배정');break;
        case 'default':{const r=input.actor||m.lender;if(!['borrower','lender','liquidator'].includes(r))throw new Error('선언자 오류');await this.invoke(c.maturity_controller,'declare_default',{market:m.id,holder:h,by:this.state.accounts[r],claimant:this.state.accounts[r]},r,'부도 선언');break;}
        case 'liquidate':{const r=input.actor||m.lender;if(!['borrower','lender','liquidator'].includes(r))throw new Error('청산인 오류');await this.invoke(m.id,'liquidate',{holder:h,liquidator:this.state.accounts[r],recipient:this.state.accounts[r],amount:amount(),claimant:this.state.accounts[r]},r,'담보 청산 / Step-in');break;}
        case 'freeze':case 'restore':case 'clawback':{
          if(m.collateral!==c.collateral)throw new Error('발행자 통제는 mock 담보 SAC 볼트에서 실행하세요.');
          const fn=input.action==='clawback'?'clawback':'set_authorized';
          await this.invoke(c.collateral,fn,input.action==='clawback'?{from:m.collateralVault,amount:amount()}:{id:m.collateralVault,authorize:input.action==='restore'},'issuer',input.action==='clawback'?'발행자 담보 회수':input.action==='freeze'?'발행자 동결':'발행자 승인 복구');break;
        }
        case 'sync':await this.invoke(m.collateralVault,'sync_balance',{},m.holder,'담보 잔고 동기화');break;
        case 'settle_exhausted':await this.invoke(m.id,'settle_exhausted',{holder:h},m.holder,'담보 소진 채권 정산');break;
        default:throw new Error('지원하지 않는 동작입니다.');
      }
    } finally {
      const item=this.state.transactions[0];if(item?.id!==idBefore){item.market=m.id;item.before=before;if(captureSnapshots){try{item.after=await this.snapshot(m.id);}catch(e){item.snapshotError=e.message;}}await this.save();}
    }
    return this.state.transactions[0];
  }
  async recheck(hash) {
    if(!/^[0-9a-f]{64}$/.test(hash))throw new Error('거래 해시 형식 오류');
    const item=this.state.transactions.find(t=>t.hash===hash);if(!item)throw new Error('기록된 거래가 아닙니다.');
    const r=await server.getTransaction(hash);
    if(r.status==='SUCCESS'){item.status='success';item.ledger=r.ledger;delete item.error;}
    else if(r.status==='FAILED')item.status='failed';
    item.lastCheckedAt=new Date().toISOString();item.rpcStatus=r.status;await this.save();return item;
  }
}
