import test from 'node:test';
import assert from 'node:assert/strict';
import {assessPrice,assetArg} from './check_repo_feeds.mjs';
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
