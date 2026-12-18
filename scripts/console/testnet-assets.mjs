// External Testnet assets only. No test token minting, KYC writes or mock NAV.
import assert from 'node:assert/strict';
import { readFile, writeFile, copyFile, rename } from 'node:fs/promises';
import { constants } from 'node:fs';
import { pathToFileURL } from 'node:url';
import * as S from '@stellar/stellar-sdk';
import { Engine, ROOT, predictAddress } from './engine.mjs';
import { deploymentOrder, constructorConfigs, protocolSettings, assetPolicyCalls } from './deployment.mjs';
import { acquireLock } from './lock.mjs';

const directory = ROOT + 'out/testnet-assets';
const active = ROOT + 'out/wtgxx-sandbox-kyc/deployment/state.json';
const profile = ROOT + 'config/assets/repo-wisdomtree-sandbox.json';
const namespace = 'radius-testnet-usdc-usdm1-wtgxx-v1';
const codes = {cash:'USDC', usdm1:'USDM1', collateral:'WTGXX'};
const order = deploymentOrder.filter(n => !['permission_adapter','price_feed_adapter','nav_oracle'].includes(n));
const json = async file => JSON.parse(await readFile(file, 'utf8'));
const salt = name => S.hash(Buffer.from(namespace + ':' + name));

export function assetIds(config) {
  assert.equal(config.network, 'testnet');
  assert.equal(config.network_passphrase, S.Networks.TESTNET);
  const ids = {};
  for (const [key, code] of Object.entries(codes)) {
    const item = config[key];
    assert.equal(item.stellar_code, code);
    const id = new S.Asset(code, item.issuer).contractId(S.Networks.TESTNET);
    assert.equal(id, item.sac_address, code + ' issuer/SAC mismatch');
    ids[key] = id;
  }
  return ids;
}

export async function verify(e, c, policy) {
  const read = (key, method, args) => e.read(c[key], method, args);
  assert.equal(await read('market_registry','is_factory',{factory:c.market_factory}), true);
  assert.equal(await read('market_factory','market_registry'), c.market_registry);
  assert.equal(await read('participant_registry','permission_adapter'), c.permission_adapter);
  assert.equal(await read('collateral_vault_factory','router'), c.repo_router);
  assert.equal(await read('collateral_vault_factory','market_factory'), c.market_factory);
  const fixed = await read('fixed_price_adapter','config');
  assert.equal(fixed.factory, c.market_factory);
  assert.deepEqual(fixed.assets, [c.collateral,c.cash,c.usdm1]);
  const cfg = (method, args) => read('protocol_config',method,args);
  const profile = await cfg('collateral_profile',{asset:c.collateral});
  assert.equal(profile.price_adapter, c.fixed_price_adapter);
  assert.equal(profile.participants, c.participant_registry);
  assert.equal(profile.collateral_vault_factory, c.collateral_vault_factory);
  const limits = await cfg('policy');
  assert.equal(Number(limits.max_term),policy.maxTerm);
  assert.equal(limits.max_apr,policy.maxApr);
  for (const [i,ltv] of policy.borrowLtv.entries()) {
    assert.equal(await cfg('borrow_ltv',{asset:c.collateral,depth:i+1}),ltv);
  }
  for (const key of Object.keys(codes)) {
    const asset = c[key];
    const entry = await read('market_factory','asset_config',{asset});
    assert.equal(entry.base_asset, asset);
    assert.equal(entry.depth, 0);
    const lending = await cfg('lending_policy',{asset});
    if (key === 'collateral') {
      assert.ok(lending == null);
      continue;
    }
    assert.equal(lending.min_debt, policy.minDebt);
    assert.equal(lending.day_count_basis, policy.dayCountBasis);
    const quote = await read('fixed_price_adapter','quote',{asset:c.collateral,cash:asset,amount:10000000n});
    assert.equal(quote,10000000n);
    console.log(codes[key], 'min_debt',lending.min_debt,'basis',lending.day_count_basis,'WTGXX quote',quote);
  }
  const nav = await cfg('nav_policy',{asset:c.collateral});
  console.log('WTGXX NAV policy',nav ?? 'not configured');
}

async function run(mode) {
  const before = await readFile(active,'utf8');
  const previous = JSON.parse(before);
  assert.equal(previous.version,2);
  assert.equal(previous.network,'testnet');
  const {issuer} = previous.accounts;
  const {permission_adapter} = previous.contracts;
  const ids = assetIds(await json(profile));
  assert.equal(previous.contracts.collateral,ids.collateral);
  const c = {...ids, permission_adapter};
  for (const name of order) c[name] = predictAddress(issuer,salt(name));
  const e = await new Engine({directory}).load();
  assert.equal((await e.rpc.getNetwork()).passphrase,S.Networks.TESTNET);
  assert.equal(await e.read(permission_adapter,'updater'),issuer);
  for (const [key,code] of Object.entries(codes)) {
    assert.equal(await e.read(c[key],'symbol'),code);
    assert.equal(await e.read(c[key],'decimals'),7);
    console.log(code,c[key]);
  }
  const policy = protocolSettings();
  if (mode === 'check') {
    for (const [key,id] of Object.entries(c)) assert.equal(previous.contracts[key],id,key);
    return verify(e,c,policy);
  }
  if (previous.deploymentNamespace === namespace) {
    assert.deepEqual(previous.contracts,c);
    return verify(e,c,policy);
  }
  assert.equal(previous.deploymentNamespace,'radius-wtgxx-sandbox-kyc-20261217-v1');
  assert.equal(previous.ready,false);
  assert.equal(previous.markets.length,0);
  assert.equal(previous.vaults.length,0);
  assert.ok(previous.transactions.every(t=>['success','failed'].includes(t.status)));
  const hashes = {}, specs = {};
  for (const name of [...order,'repo_market','lending_vault','collateral_vault','permission_adapter']) {
    const wasm = await readFile(ROOT+'artifacts/radius_'+name+'.wasm');
    hashes[name] = S.hash(wasm).toString('hex');
    assert.equal(hashes[name],previous.hashes[name],name+' WASM changed');
    specs[name] = await S.contract.Spec.fromWasm(wasm);
  }
  const config = constructorConfigs({issuer},c,hashes,{policy});
  const steps = order.map(name=>['deploy-'+name,S.Operation.createCustomContract({
    address:new S.Address(issuer),salt:salt(name),wasmHash:Buffer.from(hashes[name],'hex'),
    constructorArgs:specs[name].funcArgsToScVals('__constructor',config[name])
  })]);
  const calls = [...assetPolicyCalls(c,policy),['approve-factory',c.market_registry,'bootstrap_factory',{factory:c.market_factory}]];
  for (const [label,id,method,args] of calls) {
    const name = Object.keys(c).find(key=>c[key]===id);
    steps.push([label,new S.Contract(id).call(method,...specs[name].funcArgsToScVals(method,args))]);
  }
  console.log(namespace, c.market_factory, steps.map(([label])=>label));
  if (mode === 'plan') return;
  const backup = directory+'/previous-state.json';
  try { await copyFile(active,backup,constants.COPYFILE_EXCL); }
  catch (err) { if (err.code!=='EEXIST') throw err; }
  assert.equal(await readFile(backup,'utf8'),before);
  const plan = {deploymentNamespace:namespace,network:'testnet',accounts:{issuer},contracts:c,hashes};
  if (e.state.deploymentNamespace) {
    for (const [k,v] of Object.entries(plan)) assert.deepEqual(e.state[k],v,k);
  } else {
    assert.equal(e.state.transactions.length,0);
    Object.assign(e.state,plan);
  }
  e.keys.issuer = S.Keypair.fromSecret((await json(ROOT+'out/console/keys.json')).issuer);
  assert.equal(e.keys.issuer.publicKey(),issuer);
  const finish = e.finish.bind(e);
  e.finish = (tx,item) => {
    assert.equal(tx.source,issuer);
    assert.equal(tx.operations.length,1);
    assert.ok(BigInt(tx.fee)<100000000n,'Unexpected Testnet fee');
    return finish(tx,item);
  };
  for (const [label,op] of steps) {
    const last = e.state.transactions.find(t=>t.label===label);
    if (last && ['submitting','pending'].includes(last.status)) await e.recheck(last.hash);
    if (last?.status==='success') continue;
    if (last && !['failed','simulating'].includes(last.status)) throw Error('Unconfirmed transaction '+last.hash);
    const result = await e.transact(label,'issuer',[op]);
    console.log(label,result.ledger,e.state.transactions[0].hash);
  }
  await verify(e,c,policy);
  // Keep address-book activation distinct from market readiness.
  e.state.kycDeploymentComplete = true;
  e.state.assetPoliciesVerified = true;
  e.state.ready = false;
  await e.save();
  assert.equal(await readFile(active,'utf8'),before,'Active deployment changed');
  await writeFile(active+'.new',await readFile(directory+'/state.json'),{mode:0o600,flag:'wx'});
  await rename(active+'.new',active);
  console.log('Verified and published Testnet address book',active);
}

if (process.argv[1] && import.meta.url===pathToFileURL(process.argv[1]).href) {
  const mode = process.argv[2] || 'plan';
  assert.ok(['plan','apply','check'].includes(mode));
  const release = mode==='apply' ? await acquireLock() : null;
  try { await run(mode); } finally { await release?.(); }
}
