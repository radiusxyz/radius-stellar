// Read-only SEP-40 and Chainlink probes. Never signs or submits transactions.
import {readFile, writeFile, mkdir} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import * as S from '@stellar/stellar-sdk';
export function assessPrice(value, now, maxAge) {
  if(value==null)return {status:'missing_price'};
  let price,timestamp;
  try {price=BigInt(value.price);timestamp=BigInt(value.timestamp);} catch {return {status:'invalid_price_format'};}
  if(price<=0n)return {status:'non_positive_price'};
  if(timestamp<=0n||timestamp>BigInt(now))return {status:'invalid_timestamp'};
  const result={price:price.toString(),timestamp:timestamp.toString(),age_seconds:Number(BigInt(now)-timestamp)};
  if(!Number.isSafeInteger(maxAge)||maxAge<=0)return {...result,status:'freshness_policy_missing'};
  return {...result,status:result.age_seconds>maxAge?'stale':'fresh'};
}
export function assetArg(asset) {
  if(!S.StrKey.isValidContract(asset))throw Error('Exact Stellar SAC contract address required');
  return S.xdr.ScVal.scvVec([S.xdr.ScVal.scvSymbol('Stellar'),new S.Address(asset).toScVal()]);
}
export async function checkUsdcRound(read, feed, maxAge) {
  if(!/^0x[0-9a-f]{64}$/i.test(feed?.data_id) || feed.decimals!==18)throw Error('Invalid USDC/USD feed configuration');
  const id=S.xdr.ScVal.scvBytes(Buffer.from(feed.data_id.slice(2),'hex'));
  if(await read('description',[id])!=='USDC/USD' || await read('decimals',[id])!==feed.decimals)
    throw Error('Chainlink USDC/USD feed metadata mismatch');
  const round=await read('latest_round',[id,S.xdr.ScVal.scvU32(feed.decimals)]);
  if(!(round?.round_id>0n))throw Error('Missing Chainlink round');
  const check=assessPrice({price:round.answer,timestamp:round.timestamp},Math.floor(Date.now()/1000),maxAge);
  if(check.price) {
    const digits=check.price.padStart(feed.decimals+1,'0');
    check.price_usd=digits.slice(0,-feed.decimals)+'.'+digits.slice(-feed.decimals);
  }
  return {asset:'USDC',base:'USD',...feed,round_id:String(round.round_id),...check};
}
export async function inspect(profile, {maxAge, source, pair}={}) {
  const market=profile.markets.repo_wtgxx_usdm1;
  if(pair!==undefined && (pair!=='USDC/USD' || profile.network!=='testnet' || profile.passphrase!==S.Networks.TESTNET))
    throw Error('Only Testnet USDC/USD is supported for --pair');
  const selected=pair?{provider:'chainlink',dataset:'data_feeds'}:profile.preferred_oracle;
  const entry=profile.providers[selected.provider].contracts.find(c=>c.dataset===selected.dataset);
  if(!pair && selected.dataset!=='sep40'&&selected.provider!=='reflector')throw Error('Market coverage requires SEP-40. Use --network testnet --pair USDC/USD for Chainlink');
  if(!entry)throw Error('Provider contract missing');
  const server=new S.rpc.Server(profile.rpc_url,{timeout:20});
  const report={
    kind:pair?'read_only_chainlink_feed_health':'read_only_sep40_feed_health',
    checked_at:new Date().toISOString(),network:profile.network,rpc_url:profile.rpc_url,
    provider:selected.provider,feed:entry.address,transactions_submitted:0,
    max_age_seconds:pair?maxAge??null:maxAge??market.max_age_seconds,results:[]
  };
  const net=await server.getNetwork();
  if(net.passphrase!==profile.passphrase)throw Error('RPC network passphrase mismatch');
  report.network_verified=true;
  const account=source?new S.Account(source,'0'):new S.Account(S.Keypair.random().publicKey(),'0');
  async function read(method,args=[]) {
    const tx=new S.TransactionBuilder(account,{fee:S.BASE_FEE,networkPassphrase:profile.passphrase}).addOperation(new S.Contract(entry.address).call(method,...args)).setTimeout(60).build();
    const result=await server.simulateTransaction(tx);
    if(!S.rpc.Api.isSimulationSuccess(result)||!result.result)throw Error(result.error||'Simulation returned no result');
    return S.scValToNative(result.result.retval);
  }
  if(pair) {
    const result=await checkUsdcRound(read,entry.feeds?.[pair],maxAge);
    return {...report,results:[result],all_prices_fresh:result.status==='fresh',deployment_ready:false};
  }
  report.base=await read('base');report.decimals=await read('decimals');
  const listed=await read('assets');
  if(!Array.isArray(listed))throw Error('Invalid SEP-40 assets response');
  report.listed_assets=listed;
  for(const b of market.bindings) {
    const result={role:b.role,asset:b.asset,stellar_asset:b.stellar_asset,identity_source:b.identity_source};
    if(!b.stellar_asset){report.results.push({...result,status:'asset_identity_missing'});continue;}
    result.listed=listed.some(a=>Array.isArray(a)&&a[0]==='Stellar'&&a[1]===b.stellar_asset);
    try {
      const value=await read('lastprice',[assetArg(b.stellar_asset)]);
      result.price_check=assessPrice(value,Math.floor(Date.now()/1000),report.max_age_seconds);
      result.status=!result.listed?'not_listed':result.price_check.status;
    } catch(e) {result.status='query_failed';result.error=e.message;}
    report.results.push(result);
  }
  report.all_prices_fresh=report.results.length===2&&report.results.every(r=>r.status==='fresh');
  // Fresh quotes alone do not establish correct base/precision, issuer approval, or operational readiness.
  report.deployment_ready=false;
  report.remaining_requirements=['Reviewed base/decimals and max_age policy','Factory address and immutable adapter preparation','Issuer authorization and end-to-end verification'];
  return report;
}
async function main() {
  const args=process.argv.slice(2);const option=(name,fallback)=>{const i=args.indexOf(name);return i<0?fallback:args[i+1];};
  const network=option('--network','mainnet');if(!['mainnet','testnet'].includes(network))throw Error('Invalid network');
  const profile=JSON.parse(await readFile(option('--profile',`config/oracles/${network}.json`),'utf8'));
  if(profile.network!==network)throw Error('Profile/network mismatch');
  const pair=option('--pair',undefined);
  if(args.includes('--pair') && (!pair || args.includes('--provider') || args.includes('--dataset')))
    throw Error('Use --pair USDC/USD without provider or dataset overrides');
  const provider=option('--provider',profile.preferred_oracle.provider);
  const dataset=option('--dataset',profile.preferred_oracle.dataset);
  if(!profile.providers[provider])throw Error('Unknown provider');
  profile.preferred_oracle={provider,dataset};
  const rawAge=option('--max-age',undefined);const maxAge=rawAge===undefined?undefined:Number(rawAge);
  if(rawAge!==undefined&&(!Number.isSafeInteger(maxAge)||maxAge<=0))throw Error('--max-age must be a positive integer');
  const report=await inspect(profile,{maxAge,source:option('--source',undefined),pair});
  const out=option('--out',`out/oracles/${pair?'usdc-usd':'repo'}-feed-health.${network}.json`);
  await mkdir(resolve(out,'..'),{recursive:true});
  await writeFile(out,JSON.stringify(report,(_,v)=>typeof v==='bigint'?v.toString():v,2)+'\n');
  console.log(JSON.stringify({report:out,provider:report.provider,results:report.results,all_prices_fresh:report.all_prices_fresh},null,2));
  if(!report.all_prices_fresh)process.exitCode=2;
}
if(process.argv[1]&&import.meta.url===pathToFileURL(resolve(process.argv[1])).href)main().catch(e=>{console.error(e.message);process.exitCode=1;});
