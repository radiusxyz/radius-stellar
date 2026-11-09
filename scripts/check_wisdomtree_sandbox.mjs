// Read-only preflight: no signatures, token requests, approvals or transactions.
import {readFile, writeFile} from 'node:fs/promises';
import {pathToFileURL} from 'node:url';
import * as S from '@stellar/stellar-sdk';
export async function inspect({holder, vault}={}) {
  const p=JSON.parse(await readFile(new URL('../config/assets/repo-wisdomtree-sandbox.json',import.meta.url)));
  if(p.network!=='testnet'||p.network_passphrase!==S.Networks.TESTNET) throw new Error('Testnet profile required');
  const a=new S.Asset(p.collateral.stellar_code,p.collateral.issuer);
  if(a.contractId(S.Networks.TESTNET)!==p.collateral.sac_address) throw new Error('SAC identity mismatch');
  if(holder&&!S.StrKey.isValidEd25519PublicKey(holder))throw new Error('holder must be a G account');
  if(vault&&!S.StrKey.isValidContract(vault))throw new Error('vault must be a C contract');
  const rpc=new S.rpc.Server('https://soroban-testnet.stellar.org');
  if((await rpc.getNetwork()).passphrase!==S.Networks.TESTNET)throw new Error('RPC network mismatch');
  const get=async url=>{const r=await fetch(url,{signal:AbortSignal.timeout(20000)});if(!r.ok)throw new Error(`Public lookup HTTP ${r.status}`);return r.json();};
  const assets=await get(`https://horizon-testnet.stellar.org/assets?asset_code=${a.code}&asset_issuer=${a.issuer}`);
  const source=new S.Account(S.Keypair.random().publicKey(),'0');
  const read=async(method,args=[])=>{
    const tx=new S.TransactionBuilder(source,{fee:'100',networkPassphrase:S.Networks.TESTNET}).setTimeout(60).addOperation(new S.Contract(p.collateral.sac_address).call(method,...args)).build();
    const sim=await rpc.simulateTransaction(tx);
    return S.rpc.Api.isSimulationSuccess(sim)&&sim.result?{ok:true,value:S.scValToNative(sim.result.retval)}:{ok:false,error:sim.error??'No simulation result'};
  };
  const report={checked_at:new Date().toISOString(),network:'testnet',asset:p.collateral,asset_listed:assets._embedded.records.length>0,flags:assets._embedded.records[0]?.flags,token:{symbol:await read('symbol'),decimals:await read('decimals')},holder:null,vault:null,connect:{status:'credentials_not_provided'},ready_to_execute:false};
  if(holder){const account=await get(`https://horizon-testnet.stellar.org/accounts/${holder}`);report.holder={address:holder,trustline:account.balances.find(b=>b.asset_code===a.code&&b.asset_issuer===a.issuer)??null};}
  if(vault)report.vault={address:vault,authorized:await read('authorized',[new S.Address(vault).toScVal()]),balance:await read('balance',[new S.Address(vault).toScVal()])};
  const token=process.env.WISDOMTREE_SANDBOX_ACCESS_TOKEN;
  if(token){
    const r=await fetch('https://api.sandbox.wisdomtreeconnect.com/api/organizations/me',{headers:{Authorization:`Bearer ${token}`},redirect:'error',signal:AbortSignal.timeout(20000)});
    // Never persist tokens or unrestricted organization response bodies.
    report.connect={status:r.ok?'authenticated':'authentication_failed',http_status:r.status};
    if(r.ok){const body=await r.json();report.connect.organization_guid=body.guid??null;report.connect.client_organization_count=Array.isArray(body.client_organizations)?body.client_organizations.length:null;}
  }
  report.remaining=['Confirm organization role and wallet approval workflow','Obtain Sandbox WTGXX and issuer authorization','Resolve RCASH and deploy separate Radius Testnet environment','Execute and record repo transactions'];
  return report;
}
if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
  try {
    const opts={};let out;
    for(let i=2;i<process.argv.length;i+=2){const k=process.argv[i],v=process.argv[i+1];if(!v||!['--holder','--vault','--out'].includes(k))throw new Error('Usage: --holder G... --vault C... --out report.json');if(k==='--out')out=v;else opts[k.slice(2)]=v;}
    const report=await inspect(opts);const text=JSON.stringify(report,(_,v)=>typeof v==='bigint'?v.toString():v,2)+'\n';
    if(out)await writeFile(out,text);console.log(text);
  }catch(e){console.error(e.message);process.exitCode=1;}
}
