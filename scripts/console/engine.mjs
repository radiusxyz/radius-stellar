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
const DEFAULT_LLTV_BPS = 9500;
const json = value => JSON.stringify(value, (_, v) => typeof v === 'bigint' ? v.toString() : v, 2);
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const roles = ['issuer', 'borrower', 'lender', 'liquidator'];
import {units} from './amounts.mjs';
import {openArgs,previewFromEvents,verifySignedOpen} from './open.mjs';
export {units} from './amounts.mjs';
import {DEPLOYMENT_VERSION, SUPPORTED_VERSIONS, modules, deploymentOrder, bootstrapSettings, constructorConfigs, policyCalls} from './deployment.mjs';
export function predictAddress(deployer,salt) {
  const preimage = S.xdr.HashIdPreimage.envelopeTypeContractId(new S.xdr.HashIdPreimageContractId({
    networkId:S.hash(Buffer.from(PASS)),
    contractIdPreimage:S.xdr.ContractIdPreimage.contractIdPreimageFromAddress(new S.xdr.ContractIdPreimageFromAddress({address:new S.Address(deployer).toScAddress(),salt})),
  }));
  return S.StrKey.encodeContract(S.hash(preimage.toXDR()));
}
export class Engine {
  constructor({directory=DIR,deploymentNamespace=process.env.CONSOLE_DEPLOYMENT_NAMESPACE || 'radius-console-current-v5',bootstrapConfig}={}) { this.directory=directory;this.deploymentNamespace=deploymentNamespace;this.bootstrapConfig=bootstrapConfig; }
  rpc = server;
  state = { version:DEPLOYMENT_VERSION, network:'testnet', rpcUrl:RPC, accounts:{}, contracts:{}, hashes:{}, markets:[], vaults:[], transactions:[], steps:{}, ready:false };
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
    tx.sign(this.keys[item.actor]);
    return this.sendSigned(tx,item);
  }
  async sendSigned(tx,item) {
    item.signatureCount=tx.signatures.length;
    item.operationCount=tx.operations.length;
    item.hash=tx.hash().toString('hex');item.timeBounds=tx.timeBounds;item.sequence=tx.sequence;item.source=tx.source;item.status='submitting';await this.save();
    const response=await this.rpc.sendTransaction(tx);
    if(response.status==='ERROR') throw new Error(`거래 제출 거부: ${response.errorResult?.toXDR('base64') || response.status}`);
    if(response.status==='TRY_AGAIN_LATER') throw new Error('RPC 혼잡: 거래 해시를 재조회한 뒤 다시 시도하세요.');
    item.status='pending';await this.save();
    for(let i=0;i<90;i++) {
      const result=await this.rpc.getTransaction(item.hash);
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
  async unsignedTransaction(item,ops) {
    const account=await this.rpc.getAccount(this.state.accounts[item.actor]);
    let builder=new S.TransactionBuilder(account,{fee:'10000',networkPassphrase:PASS}).setTimeout(300);
    for(const op of ops)builder.addOperation(op);
    return builder.build();
  }
  async simulate(item,tx) {
    const sim=await this.rpc.simulateTransaction(tx,undefined,'record_allow_nonroot');
    if(!S.rpc.Api.isSimulationSuccess(sim)) throw new Error(`시뮬레이션 실패: ${sim.error || '복구 또는 자원 확인 필요'}`);
    if(item.open && (sim.result?.auth.length!==1 || sim.result.auth[0].credentials().switch().name!=='sorobanCredentialsSourceAccount'))
      throw Error('개설은 보유자 계정의 단일 승인만 허용합니다.');
    return sim;
  }
  async buildTransaction(item,ops,soroban,signers) {
    let tx=await this.unsignedTransaction(item,ops);
    if(soroban) {
      const sim=await this.simulate(item,tx);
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
    return tx;
  }
  async transact(label,actor,ops,soroban=true,signers=[actor],open) {
    const item={id:randomBytes(12).toString('hex'),label,actor,status:'simulating',createdAt:new Date().toISOString()};
    if(open)item.open=open;
    await this.record(item);
    try {
      const tx=await this.buildTransaction(item,ops,soroban,signers);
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
    const open=method==='open' ? {...args,signer:'local'} : undefined;
    const result=await this.transact(label,actor,[new S.Contract(id).call(method,...c.spec.funcArgsToScVals(method,args))],true,signers,open);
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

    if(this.state.version!==DEPLOYMENT_VERSION)throw new Error('이전 ABI 배포 상태입니다. 별도 directory와 deploymentNamespace에서 새로 배포하세요. 기존 키·마켓은 덮어쓰지 않습니다.');
    let input=this.bootstrapConfig;
    if(!input&&process.env.CONSOLE_BOOTSTRAP_CONFIG)input=JSON.parse(await readFile(process.env.CONSOLE_BOOTSTRAP_CONFIG,'utf8'));
    input??=this.state.bootstrapInput;
    const settings=bootstrapSettings(input);
    // 기본 마켓의 LLTV는 배포를 시작하기 전에 확정함. 직접 생성하는 마켓의 조건은 변경하지 않음
    const initialLltv=Math.min(DEFAULT_LLTV_BPS,10000-settings.policy.liquidationDiscountBps);
    if(!this.state.markets.length&&initialLltv<=settings.policy.borrowLtv[0])
      throw Error(`기본 마켓의 차입 LTV는 청산 할인율을 반영한 LLTV(${initialLltv}bps)보다 낮아야 합니다.`);
    const fingerprint=createHash('sha256').update(json(settings)).digest('hex');
    if(this.state.bootstrapFingerprint&&this.state.bootstrapFingerprint!==fingerprint)throw Error('초기 배포 설정이 변경되었습니다. 별도 배포 디렉터리를 사용하세요.');
    if(this.state.deploymentNamespace&&this.state.deploymentNamespace!==this.deploymentNamespace)throw Error('배포 namespace가 저장된 상태와 다릅니다.');
    for(const item of this.state.transactions.filter(t=>['pending','submitting'].includes(t.status))) {
      await this.recheck(item.hash);
      if(['pending','submitting'].includes(item.status))throw new Error(`미확정 거래를 먼저 확인하세요: ${item.hash}`);
    }
    for(const role of roles)if(this.state.accounts[role]&&this.keys[role]?.publicKey()!==this.state.accounts[role])throw Error('저장된 계정과 로컬 키가 일치하지 않습니다. 기존 배포 키를 복구하세요.');
    for(const role of roles)if(!this.keys[role])this.keys[role]=S.Keypair.random();
    await writeFile(`${this.directory}/keys.json`,json(Object.fromEntries(roles.map(r=>[r,this.keys[r].secret()]))),{mode:0o600});
    this.state.accounts=Object.fromEntries(roles.map(r=>[r,this.keys[r].publicKey()]));
    const assets={cash:new S.Asset('RCASH',this.state.accounts.issuer),collateral:new S.Asset('RCOLL',this.state.accounts.issuer)};
    for(const [name,asset] of Object.entries(assets))this.state.contracts[name]=asset.contractId(PASS);
    for(const name of deploymentOrder)this.state.contracts[name]=predictAddress(this.state.accounts.issuer,S.hash(Buffer.from(`${this.deploymentNamespace}:${name}`)));
    const c=this.state.contracts, binaries={},specs={},hashes={};
    // 실제 WASM 명세로 전체 생성자·정책 인자를 먼저 검증한다. 실패하면 자금을 전송하지 않는다.
    for(const name of modules) {
      binaries[name]=await readFile(`${ROOT}artifacts/radius_${name}.wasm`);
      specs[name]=await S.contract.Spec.fromWasm(binaries[name]);
      hashes[name]=createHash('sha256').update(binaries[name]).digest('hex');
      if(this.state.hashes[name]&&this.state.hashes[name]!==hashes[name])throw Error(`${name} WASM이 기존 배포와 다릅니다. 새 배포 디렉터리를 사용하세요.`);
    }
    const configs=constructorConfigs(this.state.accounts,c,hashes,settings);
    for(const name of deploymentOrder)specs[name].funcArgsToScVals('__constructor',configs[name]);
    const policies=policyCalls(c,this.state.accounts,settings);
    for(const [,id,method,args] of policies)specs[deploymentOrder.find(name=>c[name]===id)].funcArgsToScVals(method,args);
    this.state.bootstrapInput=input;this.state.bootstrapFingerprint=fingerprint;this.state.deploymentNamespace=this.deploymentNamespace;
    await this.save();
    if(this.state.ready&&this.state.markets.every(m=>m.collateralVault&&m.shareDecimals!==undefined))return;
    for(const role of roles)await this.once(`fund-${role}`,async()=>{
      try { await this.rpc.getAccount(this.keys[role].publicKey()); }
      catch { const res=await fetch(`https://friendbot.stellar.org?addr=${this.keys[role].publicKey()}`);if(!res.ok)throw new Error(`Friendbot ${role}: ${res.status}`);await res.json(); }
    });
    await this.once('flags',()=>this.transact('mock 발행자 승인·동결·회수 플래그','issuer',[S.Operation.setOptions({setFlags:S.AuthRequiredFlag|S.AuthRevocableFlag|S.AuthClawbackEnabledFlag})],false));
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
      await this.transact(`${name} WASM 업로드`,'issuer',[S.Operation.uploadContractWasm({wasm:binaries[name]})]);this.state.hashes[name]=hashes[name];
    });
    for(const name of deploymentOrder)await this.once(`deploy-${name}`,()=>this.transact(`${name} 배포`,'issuer',[S.Operation.createCustomContract({address:new S.Address(this.state.accounts.issuer),salt:S.hash(Buffer.from(`${this.deploymentNamespace}:${name}`)),wasmHash:Buffer.from(hashes[name],'hex'),constructorArgs:specs[name].funcArgsToScVals('__constructor',configs[name])})]));
    for(const [step,id,method,args] of policies)await this.once(step,()=>this.invoke(id,method,args,'issuer',step));
    if(!this.state.markets.length)await this.createMarket({label:'기본 Repo',liquidationLtv:initialLltv,lender:'lender',holder:'borrower',duration:String(Math.min(86400,settings.policy.maxTerm)),apr:Math.min(1200,settings.policy.maxApr)});
    // 시장 생성은 이미 확정됐지만 후속 승인·볼트 배포가 끊긴 경우 같은 시장에서 재개한다.
    for(const m of this.state.markets)await this.finishMarketSetup(m);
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
  async finishMarketSetup(m) {
    await this.once(`cash-authorized-${m.id}`,()=>this.invoke(this.state.contracts.cash,'set_authorized',{id:m.lendingVault,authorize:true},'issuer','LendingVault 현금 수령 승인'));
    if(!m.collateralVault)m.collateralVault=await this.ensureVault(m.holder,m.collateral);
    m.assetDecimals=Number(await this.read(this.state.contracts.cash,'decimals'));
    m.collateralDecimals=Number(await this.read(m.collateral,'decimals'));
    m.shareDecimals=Number(await this.read(m.lendingVault,'decimals'));
    await this.save();
  }
  async createMarket(input) {
    if(![4,DEPLOYMENT_VERSION].includes(this.state.version))throw Error('이전 배포 ABI입니다. 현재 버전으로 새로 배포하세요.');
    const c=this.state.contracts;
    if(!c.protocol_config||!c.market_registry)throw Error('현재 ProtocolConfig·MarketRegistry 배포가 필요합니다.');
    const lender=input.lender || 'lender',holder=input.holder || 'borrower';
    if(!['borrower','lender','liquidator'].includes(lender)||!['borrower','lender','liquidator'].includes(holder)||lender===holder)throw new Error('서로 다른 대여자와 차입자를 선택하세요.');
    const lower=input.lowerMarket ? this.state.markets.find(m=>m.id===input.lowerMarket) : null;
    if(input.lowerMarket&&!lower)throw new Error('하위 시장을 찾을 수 없습니다.');
    const policy=await this.read(c.protocol_config,'policy');
    const lending=await this.read(c.protocol_config,'lending_policy',{asset:c.cash});
    if(!lending)throw Error('대출 자산 정책이 등록되지 않았습니다.');
    if(input.yearBasisDays!==undefined&&Number(input.yearBasisDays)!==Number(lending.day_count_basis))throw Error('이자 기준 일수는 관리자 ProtocolConfig 정책을 따릅니다.');
    const ledger=await this.rpc.getLatestLedger();const now=Number(ledger.closeTime);
    if(!Number.isSafeInteger(now)||now<=0)throw Error('현재 원장 시각을 확인할 수 없습니다.');
    const lowerConfig=lower?await this.read(lower.id,'config'):null;
    const depth=lower?Number(await this.read(c.market_factory,'depth_of',{market:lower.id}))+1:1;
    if(depth>Number(policy.max_rehypothecation_depth))throw Error('최대 재담보 단계를 초과했습니다.');
    const cap=await this.read(c.protocol_config,'borrow_ltv',{asset:c.collateral,depth});
    if(cap===undefined||cap===null)throw Error('해당 단계의 LTV 상한이 없습니다.');
    const borrowLtv=Number(input.borrowLtv??Math.min(Number(cap),lowerConfig?Number(lowerConfig.params.borrow_ltv)-1:Number(cap)));
    if(!Number.isSafeInteger(borrowLtv)||borrowLtv<=0||borrowLtv>Number(cap)||(lowerConfig&&borrowLtv>=Number(lowerConfig.params.borrow_ltv)))throw Error('LTV 상한 또는 하위 마켓보다 낮은 LTV 조건을 확인하세요.');
    // 재담보 마켓은 청산 LTV와 유예 기간을 0으로 넘겨 하위 마켓 값을 물려받음
    if(lower&&[input.liquidationLtv,input.gracePeriod].some(v=>v!==undefined&&v!==''))throw Error('재담보 마켓의 LLTV와 유예 기간은 하위 마켓에서 상속하므로 지정할 수 없습니다.');
    const liquidationLtv=Number(lower?lowerConfig.params.liquidation_ltv:input.liquidationLtv??DEFAULT_LLTV_BPS);
    if(!Number.isSafeInteger(liquidationLtv)||liquidationLtv<=borrowLtv||liquidationLtv>10000)throw Error('LLTV는 차입 LTV보다 크고 10,000bps 이하여야 합니다.');
    const duration=Number(input.duration??86400);
    if(!lower&&(!Number.isSafeInteger(duration)||duration<60||duration>Number(policy.max_term)))throw Error('만기는 60초부터 ProtocolConfig max_term 이내여야 합니다.');
    const maturity=lower?Number(lowerConfig.params.maturity):now+duration;
    if(maturity<=now||maturity-now>Number(policy.max_term))throw Error('하위 마켓 만기가 지났거나 최대 기간을 초과했습니다.');
    const graceMin=Number(policy.min_grace_period??0), graceMax=Number(policy.max_grace_period??0);
    const gracePeriod=lower?Number(lowerConfig.params.grace_period):Number(input.gracePeriod??Math.min(Math.max(86400,graceMin),graceMax));
    if(!lower&&(!graceMax||!Number.isSafeInteger(gracePeriod)||gracePeriod<graceMin||gracePeriod>graceMax))throw Error('유예 기간은 ProtocolConfig의 유예 범위 이내여야 합니다.');
    const apr=Number(input.apr??1200), minFirstDrawBps=Number(input.minFirstDrawBps??1);
    if(!Number.isSafeInteger(apr)||apr<=0||apr>Number(policy.max_apr))throw Error('APR 상한을 확인하세요.');
    if(!Number.isSafeInteger(minFirstDrawBps)||minFirstDrawBps<1||minFirstDrawBps>10000)throw Error('첫 차입 비율은 1~10000 bps여야 합니다.');
    let designated;
    if(input.designatedBorrower){designated=this.state.accounts[input.designatedBorrower]||input.designatedBorrower;if(!S.StrKey.isValidEd25519PublicKey(designated)&&!S.StrKey.isValidContract(designated))throw Error('지정 차입자 주소를 확인하세요.');if(designated===this.state.accounts[lender])throw Error('대여자와 지정 차입자는 달라야 합니다.');}
    const collateral=lower?.lendingVault||c.collateral;
    const request={lender:this.state.accounts[lender],collateral,asset:c.cash,maturity:BigInt(maturity),apr,borrow_ltv:borrowLtv,liquidation_ltv:lower?0:liquidationLtv,min_first_draw_bps:minFirstDrawBps,collateral_market:lower?.id,designated_borrower:designated,grace_period:lower?0n:BigInt(gracePeriod)};
    const versioned=this.state.version===DEPLOYMENT_VERSION;
    const version=versioned?Number((await this.read(c.market_factory,'active_code')).version):undefined;
    if(versioned&&(!Number.isSafeInteger(version)||version<1||version>0xffffffff))throw Error('Factory 코드 버전을 확인하세요.');
    const [id,lendingVault]=await this.invoke(c.market_factory,versioned?'create_market_at_version':'create_market',versioned?{request,version}:{request},lender,'시장 + LendingVault 생성');
    const m={id,lendingVault,codeVersion:version,lender,holder,collateral,maturity,yearBasisDays:Number(lending.day_count_basis),apr,borrowLtv,liquidationLtv,minFirstDrawBps,gracePeriod,label:String(input.label||`Repo ${this.state.markets.length+1}`).slice(0,60),lowerMarket:lower?.id||null};
    this.state.markets.push(m);await this.save();
    await this.finishMarketSetup(m);return m;
  }
  async snapshot(id,{concurrency=4}={}) {
    if(!Number.isInteger(concurrency)||concurrency<1||concurrency>16)throw new Error('조회 동시 실행 수는 1~16이어야 합니다.');
    const m=this.state.markets.find(m=>m.id===id);if(!m)return null;
    const c=this.state.contracts;const holder=this.state.accounts[m.holder],lender=this.state.accounts[m.lender];
    // SAC.balance는 id, LendingVault.balance는 account라는 ABI 인자를 사용한다.
    const jobs={matured:()=>this.read(m.id,'isMatured'),cash:()=>this.read(m.lendingVault,'available_cash'),debt:()=>this.read(m.lendingVault,'outstanding'),totalAssets:()=>this.read(m.lendingVault,'total_assets'),lenderShares:()=>this.read(m.lendingVault,'balance',{account:lender}),collateral:()=>this.read(m.collateralVault,'total_assets'),recorded:()=>this.read(m.collateralVault,'recorded_total'),free:()=>this.read(m.collateralVault,'unencumbered'),allocations:()=>this.read(m.collateralVault,'allocations'),position:()=>this.read(m.id,'position',{holder}),due:()=>this.read(m.id,'debtOf',{account:holder}),holderCash:()=>this.read(c.cash,'balance',{id:holder}),holderCollateral:()=>this.read(m.collateral,'balance',m.lowerMarket?{account:holder}:{id:holder}),lenderCash:()=>this.read(c.cash,'balance',{id:lender}),paused:()=>this.read(c.participant_registry,'openings_paused')};
    if(this.state.version>=3)jobs.risk=()=>this.read(m.id,'liquidation_status',{holder});
    if(m.collateral===c.collateral)jobs.authorized=()=>this.read(c.collateral,'authorized',{id:m.collateralVault});
    const values={},errors={};const entries=Object.entries(jobs);
    for(let i=0;i<entries.length;i+=concurrency)await Promise.all(entries.slice(i,i+concurrency).map(async([k,fn])=>{try{values[k]=await fn();}catch(e){errors[k]=e.message;}}));
    const ledger=await this.rpc.getLatestLedger();return {market:id,readAt:new Date().toISOString(),ledger:ledger.sequence,values,errors};
  }
  async action(input,{captureSnapshots=true}={}) {
    // 기존 마켓의 상환과 인출은 v2·v3에서도 유지함
    if(!SUPPORTED_VERSIONS.includes(this.state.version))throw Error('지원하지 않는 배포 ABI입니다.');
    const m=this.state.markets.find(m=>m.id===input.market);if(!m)throw new Error('시장을 선택하세요.');
    const before=captureSnapshots?await this.snapshot(m.id):null;const h=this.state.accounts[m.holder],l=this.state.accounts[m.lender],c=this.state.contracts;
    const amount=()=>units(input.amount,['deposit_collateral','withdraw_collateral','open','top_up'].includes(input.action)?(m.collateralDecimals??(m.lowerMarket?13:7)):input.action==='redeem'?(m.shareDecimals??13):(m.assetDecimals??7));const idBefore=this.state.transactions[0]?.id;
    try {
      switch(input.action) {
        case 'deposit_cash':await this.invoke(m.lendingVault,'deposit',{amount:amount(),receiver:l,from:l,operator:l},m.lender,'대여자 현금 예치');break;
        case 'deposit_collateral':await this.invoke(m.collateralVault,'deposit',{amount:amount()},m.holder,'담보 예치');break;
        case 'withdraw_collateral':await this.invoke(c.repo_router,'withdraw',{holder:h,market:m.id,amount:amount()},m.holder,'자유 담보 인출·최종 건전성 검사');break;
        case 'redeem':await this.invoke(m.lendingVault,'redeem',{amount:amount(),receiver:l,owner:l,operator:l},m.lender,'대여자 지분 환매');break;
        case 'withdraw_cash':await this.invoke(m.lendingVault,'withdraw',{amount:amount(),receiver:l,owner:l,operator:l},m.lender,'대여자 현금 인출');break;
        case 'open':await this.invoke(c.repo_router,'open',openArgs(input,m,h),m.holder,'Repo 개시');break;
        case 'repay':{const r=input.actor||m.holder;if(!['borrower','lender','liquidator'].includes(r)||!this.state.accounts[r])throw new Error('납부자 오류');await this.invoke(m.id,'repay',{account:h,payer:this.state.accounts[r]},r,'만기 이후 전액 상환');break;}
        case 'repay_accrued':throw new Error('TODO: 조기 상환은 현재 지원하지 않습니다. 만기 이후 repay를 사용하세요.');
        case 'margin':await this.invoke(m.id,'check_margin',{holder:h},m.holder,'담보 부족 검사');break;
        case 'top_up':await this.invoke(c.repo_router,'top_up',{holder:h,market:m.id,deposit_amount:0n,amount:amount()},m.holder,'자유 담보 추가 배정');break;
        case 'liquidate':{const r=input.actor||m.lender;if(!['borrower','lender','liquidator'].includes(r))throw new Error('청산인 오류');await this.invoke(m.id,'liquidate',{holder:h,liquidator:this.state.accounts[r],recipient:this.state.accounts[r],amount:amount(),claimant:this.state.accounts[r]},r,'담보 청산 / Step-in');break;}
        case 'freeze':case 'restore':case 'clawback':{
          if(m.collateral!==c.collateral)throw new Error('발행자 통제는 mock 담보 SAC 볼트에서 실행하세요.');
          const fn=input.action==='clawback'?'clawback':'set_authorized';
          await this.invoke(c.collateral,fn,input.action==='clawback'?{from:m.collateralVault,amount:amount()}:{id:m.collateralVault,authorize:input.action==='restore'},'issuer',input.action==='clawback'?'발행자 담보 회수':input.action==='freeze'?'발행자 동결':'발행자 승인 복구');break;
        }
        case 'sync':
          if(this.state.version===2)await this.invoke(m.collateralVault,'sync_balance',{},m.holder,'담보 잔고 동기화');
          else await this.invoke(c.repo_router,'sync_and_assess',{holder:h,collateral:m.collateral},m.holder,'담보 동기화 및 마켓별 LLTV 판정');
          break;
        case 'settle_exhausted':await this.invoke(m.id,'settle_exhausted',{holder:h},m.holder,'담보 소진 채권 정산');break;
        default:throw new Error('지원하지 않는 동작입니다.');
      }
    } finally {
      const item=this.state.transactions[0];if(item?.id!==idBefore){item.market=m.id;item.before=before;if(captureSnapshots){try{item.after=await this.snapshot(m.id);}catch(e){item.snapshotError=e.message;}}await this.save();}
    }
    return this.state.transactions[0];
  }
  async openOperation(input) {
    if(!SUPPORTED_VERSIONS.includes(this.state.version))throw Error('지원하지 않는 배포 ABI입니다.');
    const m=this.state.markets.find(m=>m.id===input.market);
    if(!m)throw Error('시장을 선택하세요.');
    const args=openArgs(input,m,this.state.accounts[m.holder]);
    const router=this.state.contracts.repo_router;
    const {spec}=await this.client(router);
    const operation=new S.Contract(router).call('open',...spec.funcArgsToScVals('open',args));
    return {m,args,operation};
  }
  // 실제 개설과 같은 호출을 원장에 제출하지 않고 실행함. 초안과 거래 이력은 변경하지 않음
  async previewBorrow(input) {
    const {m,args,operation}=await this.openOperation(input);
    const item={actor:m.holder,open:args};
    const tx=await this.unsignedTransaction(item,[operation]);
    return previewFromEvents(await this.simulate(item,tx),args);
  }
  // 지갑 서명 전에는 거래를 전송하지 않으며 서명 대상은 서버 메모리에만 유지함
  async prepareWalletOpen(input) {
    const {m,args,operation}=await this.openOperation(input);
    if(!input.address || input.address!==args.holder)throw Error('연결된 지갑과 마켓 보유자가 다릅니다.');
    const item={id:randomBytes(12).toString('hex'),actor:m.holder,market:m.id,label:'Repo 개시 · 외부 지갑',
      open:{...args,signer:'wallet'},createdAt:new Date().toISOString(),before:await this.snapshot(m.id)};
    const tx=await this.buildTransaction(item,[operation],true,[]);
    this.walletDraft={item,tx};
    return {id:item.id,xdr:tx.toXDR(),address:tx.source,networkPassphrase:PASS};
  }
  async submitWalletOpen({id,signedXdr}) {
    const draft=this.walletDraft;
    if(!draft || draft.item.id!==id)throw Error('유효한 개설 서명 요청이 없습니다.');
    const {item}=draft;
    const tx=verifySignedOpen(draft.tx,signedXdr);
    this.walletDraft=undefined;
    item.status='submitting';
    this.state.transactions.unshift(item);
    try {
      await this.sendSigned(tx,item);
      return item;
    } catch(e) {
      if(/원장 실행 실패|거래 제출 거부/.test(e.message))item.status='failed';
      item.error=e.message;
      throw e;
    } finally {
      try{item.after=await this.snapshot(item.market);}catch(e){item.snapshotError=e.message;}
      await this.save();
    }
  }
  async recheck(hash) {
    if(!/^[0-9a-f]{64}$/.test(hash))throw new Error('거래 해시 형식 오류');
    const item=this.state.transactions.find(t=>t.hash===hash);if(!item)throw new Error('기록된 거래가 아닙니다.');
    const r=await this.rpc.getTransaction(hash);
    if(r.status==='SUCCESS'){item.status='success';item.ledger=r.ledger;delete item.error;}
    else if(r.status==='FAILED')item.status='failed';
    item.lastCheckedAt=new Date().toISOString();item.rpcStatus=r.status;await this.save();return item;
  }
}
