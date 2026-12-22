import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {assessPrice,assetArg,checkUsdcRound,inspect} from './check_repo_feeds.mjs';
import * as S from '@stellar/stellar-sdk';
test('price checks reject missing, stale, future and nonpositive quotes',()=>{
 assert.equal(assessPrice(null,100,10).status,'missing_price');
 assert.equal(assessPrice({price:1n,timestamp:90n},100,10).status,'fresh');
 assert.equal(assessPrice({price:1n,timestamp:89n},100,10).status,'stale');
 assert.equal(assessPrice({price:1n,timestamp:101n},100,10).status,'invalid_timestamp');
 assert.equal(assessPrice({price:0n,timestamp:90n},100,10).status,'non_positive_price');
 assert.equal(assessPrice({price:1n,timestamp:90n},100,null).status,'freshness_policy_missing');
});
test('exact Stellar asset identity is encoded, never replaced with a ticker',()=>{
 const address='CAC743NYRBMS76L2DCPAXZTOEF6EJPKPVEC5OX2SXY7HOWNXISSLUE2C';
 assert.deepEqual(S.scValToNative(assetArg(address)),['Stellar',address]);
 assert.throws(()=>assetArg('USDM1'));
});
const profile=JSON.parse(readFileSync(new URL('../config/oracles/testnet.json',import.meta.url)));
const feed=profile.providers.chainlink.contracts.find(c=>c.dataset==='data_feeds').feeds['USDC/USD'];
test('USDC/USD reads only the configured Chainlink round and preserves precision',async()=>{
  const calls=[];
  const result=await checkUsdcRound(async(method,[id,decimals])=>{
    calls.push(method);
    assert.equal('0x'+id.bytes().toString('hex'),feed.data_id);
    if(method==='description')return 'USDC/USD';
    if(method==='decimals')return 18;
    assert.equal(decimals.u32(),18);
    return {answer:999770010000000001n,round_id:93n,timestamp:1n};
  },feed,60);
  assert.deepEqual(calls,['description','decimals','latest_round']);
  assert.equal(result.price_usd,'0.999770010000000001');
  assert.equal(result.status,'stale');
});
test('USDC/USD rejects wrong markets, missing rounds and provider failures without fallback',async()=>{
  await assert.rejects(checkUsdcRound(async()=>'ETH/USD',feed,60),/metadata mismatch/);
  const read=async method=>({description:'USDC/USD',decimals:18,latest_round:null})[method];
  await assert.rejects(checkUsdcRound(read,feed,60),/Missing Chainlink round/);
  await assert.rejects(checkUsdcRound(async()=>{throw Error('RPC unavailable')},feed,60),/RPC unavailable/);
  await assert.rejects(inspect(profile,{pair:'USDM1/USD'}),/Only Testnet USDC/);
  await assert.rejects(inspect({...profile,network:'mainnet'},{pair:'USDC/USD'}),/Only Testnet USDC/);
});
