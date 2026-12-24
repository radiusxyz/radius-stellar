import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import * as S from '@stellar/stellar-sdk';
import { ROOT } from './engine.mjs';
import { modules, constructorConfigs, assetPolicyCalls, protocolSettings } from './deployment.mjs';
import { assetIds, verify } from './testnet-assets.mjs';

const book = JSON.parse(await readFile(ROOT+'config/assets/repo-wisdomtree-sandbox.json'));
const ids = assetIds(book);
const addresses = Object.fromEntries(modules.map((n,i)=>[n,S.StrKey.encodeContract(Buffer.alloc(32,i+1))]));
const c = {...addresses,...ids};
const policy = protocolSettings();
const hashes = Object.fromEntries(modules.map(n=>[n,'01'.repeat(32)]));
const configs = constructorConfigs({issuer:book.cash.issuer},c,hashes,{policy});
const calls = assetPolicyCalls(c,policy);

test('Testnet asset identity includes network, code and issuer',()=>{
  assert.throws(()=>assetIds({...book,network:'mainnet'}));
  assert.throws(()=>assetIds({...book,cash:{...book.cash,issuer:book.usdm1.issuer}}));
  assert.throws(()=>assetIds({...book,usdm1:book.cash}));
  assert.throws(()=>assetIds({...book,collateral:{...book.collateral,sac_address:ids.cash}}));
});

test('USDC–WTGXX pilot configures one cash SAC without a USDM1 policy',()=>{
  const pair={...addresses,cash:ids.cash,collateral:ids.collateral};
  const config=constructorConfigs({issuer:book.cash.issuer},pair,hashes,{policy});
  const actions=assetPolicyCalls(pair,policy);
  assert.deepEqual(config.market_factory.base_assets,[ids.collateral,ids.cash]);
  assert.deepEqual(config.fixed_price_adapter.config.assets,[ids.collateral,ids.cash]);
  assert.deepEqual(actions.filter(x=>x[2]==='set_lending_asset').map(x=>x[3].asset),[ids.cash]);
  assert.deepEqual(actions.filter(x=>x[2]==='set_collateral').map(x=>x[3].asset),[ids.collateral]);
});

test('Factory and fixed adapter use the same three SACs and only cash can be lent',async()=>{
  assert.deepEqual(configs.market_factory.base_assets,[ids.collateral,ids.cash,ids.usdm1]);
  assert.deepEqual(configs.fixed_price_adapter.config.assets,configs.market_factory.base_assets);
  assert.deepEqual(calls.filter(x=>x[2]==='set_lending_asset').map(x=>x[3].asset),[ids.cash,ids.usdm1]);
  assert.deepEqual(calls.filter(x=>x[2]==='set_collateral').map(x=>x[3].asset),[ids.collateral]);
  assert.equal(calls.find(x=>x[2]==='set_collateral')[3].profile.liquidation_discount_bps,200);
  assert.deepEqual(calls.find(x=>x[2]==='set_grace_period_bounds')[3],{min:600n,max:2592000n});
  assert.deepEqual(calls.find(x=>x[2]==='set_lender_priority_period')[3],{period:86400n});
  assert.ok(calls.every(x=>x[1]===c.protocol_config && x[2]!=='set_nav_policy'));
  assert.equal(configs.nav_oracle,undefined);
  for (const name of ['market_factory','fixed_price_adapter','protocol_config']) {
    const spec=await S.contract.Spec.fromWasm(await readFile(ROOT+'artifacts/radius_'+name+'.wasm'));
    spec.funcArgsToScVals('__constructor',configs[name]);
    if(name==='protocol_config')for(const [,,fn,args] of calls)spec.funcArgsToScVals(fn,args);
  }
});

test('On-chain verification rejects a missing policy, a wrong quote and an old adapter',async()=>{
  const values={
    is_factory:true,market_registry:c.market_registry,permission_adapter:c.permission_adapter,
    router:c.repo_router,market_factory:c.market_factory,config:configs.fixed_price_adapter.config,
    collateral_profile:calls.find(x=>x[2]==='set_collateral')[3].profile,
    policy:{max_term:BigInt(policy.maxTerm),max_apr:policy.maxApr},
    borrow_ltv:({depth})=>policy.borrowLtv[depth-1],
    asset_config:({asset})=>({base_asset:asset,depth:0}),
    lending_policy:({asset})=>calls.find(x=>x[2]==='set_lending_asset'&&x[3].asset===asset)?.[3].policy,
    quote:10000000n,nav_policy:null,
  };
  const check=overrides=>verify({read:async(_,fn,args)=>{
    const value={...values,...overrides}[fn];
    return typeof value==='function'?value(args):value;
  }},c,policy);
  await check({});
  await assert.rejects(check({lending_policy:args=>args.asset===ids.usdm1?null:values.lending_policy(args)}));
  await assert.rejects(check({quote:({cash})=>cash===ids.usdm1?0n:10000000n}));
  await assert.rejects(check({config:{factory:c.market_factory,assets:[c.collateral,c.cash]}}));
});
