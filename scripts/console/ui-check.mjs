// 브라우저 검사는 명시적인 fixture로 UI 상태·접근 제한을 확인한다. 실제 Testnet 검증과 구분한다.
import { chromium } from '@playwright/test';import {createApp} from './server.mjs';import {mkdir} from 'node:fs/promises';
const id='CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAD2KM';
const fixture={ready:true,accounts:{borrower:'GBORROWER',lender:'GLENDER'},contracts:{cash:id,collateral:id},markets:[{id,label:'UI 검증 Repo',holder:'borrower',lender:'lender',collateral:id,lendingVault:id,collateralVault:id,assetDecimals:7,collateralDecimals:7,shareDecimals:13,maturity:1900000000}],transactions:[]};
const submissions=[];
const previews=[];
const app=createApp({state:fixture,action:async input=>submissions.push(input),
 previewBorrow:async input=>{
   previews.push(input);
   if(input.principal==='0')throw Error('잘못된 원금');
   return {market:id,ledger:124,maturity:'1900000000',p2:'1701234567'};
 },
 prepareWalletOpen:async input=>{submissions.push(input);return {address:input.address,id:'draft',xdr:'unsigned',networkPassphrase:'Test SDF Network ; September 2015'};},
 submitWalletOpen:async input=>submissions.push(input),publicState:()=>fixture,snapshot:async()=>({market:id,ledger:123,readAt:new Date().toISOString(),values:{risk:{due:'909000000',ltv_bps:'9090',lltv_bps:9500,liquidatable:false},matured:false,cash:'1000000000',debt:'909000000',totalAssets:'1909000000',lenderShares:'1000000000000000',collateral:'1000000000',recorded:'1000000000',free:'0',holderCash:'900000000',holderCollateral:'0',lenderCash:'99000000000',due:'909000000',authorized:true,allocations:[{market:id,amount:'1000000000'}],position:{principal:'900000000',due:'909000000',opened:1}},errors:{}})}, {port:4322});
await new Promise(r=>app.listen(4322,'127.0.0.1',r));
let browser;try{
 const denied=await fetch('http://127.0.0.1:4322/api/action',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'});if(denied.status!==403)throw Error('CSRF gate failed');
 browser=await chromium.launch({channel:'chrome',headless:true});const page=await browser.newPage({viewport:{width:1440,height:1100}});const errors=[];page.on('pageerror',e=>errors.push(e.message));
 await page.route('**/testnet-verification.json',route=>route.fulfill({contentType:'application/json',body:JSON.stringify({updatedAt:new Date().toISOString(),cases:[{name:'fixture'}],transactions:[{label:'별도 검증 예시',actor:'lender',status:'success',hash:'a'.repeat(64),ledger:456,createdAt:new Date().toISOString()}]})}));
 await page.goto('http://127.0.0.1:4322');await page.locator('#cash').filter({hasText:'100'}).waitFor();
 if(!(await page.locator('#market-risk').textContent()).includes('90.90% / LLTV 95.00% · 임계값 이내'))throw Error('LLTV display');
 if(await page.locator('#liquidation-ltv').inputValue()!=='9500')throw Error('LLTV default');
 if(await page.locator('#lenderShares').textContent()!=='100 rlVault')throw Error('13-decimal share display');
 await page.locator('#verification-transactions tr > td:first-child').filter({hasText:'별도 검증 예시'}).waitFor();if(await page.locator('#transactions').getByText('별도 검증 예시').count())throw Error('verification and console history mixed');
 if(await page.locator('#action').inputValue()!=='create_market')throw Error('initial market selection');
 if(await page.locator('#action optgroup').count()!==12)throw Error('numbered groups');
 await page.locator('#execute').click();if(!await page.locator('#market-dialog').isVisible())throw Error('create market submit routing');
 await page.locator('#close-market').click();
 await page.locator('button[data-flow="9"]').click();if(await page.locator('#action').inputValue()!=='freeze')throw Error('flow selection');
 if(await page.locator('#flows button').count()!==12)throw Error('flow count');
 await page.locator('button[data-flow="0"]').click();await page.locator('[data-flow-action="create_market"]').click();
 if(!await page.locator('#market-dialog').isVisible())throw Error('market flow dialog');
 await page.locator('#close-market').click();
 await page.locator('button[data-flow="5"]').click();await page.locator('[data-flow-action="withdraw_collateral"]').click();
 if(await page.locator('#action').inputValue()!=='withdraw_collateral')throw Error('flow action routing');
 if(!(await page.locator('#action-context').textContent()).includes('5.B'))throw Error('step context');
 if(!(await page.locator('#action option:checked').textContent()).includes('5.B'))throw Error('step option');
 if(!(await page.locator('[data-flow-action="withdraw_collateral"]').textContent()).includes('5.B'))throw Error('step button');
 await page.getByRole('button',{name:'＋ 시장 만들기'}).click();await page.locator('#lower-market').selectOption(id);await page.waitForTimeout(3200);if(await page.locator('#lower-market').inputValue()!==id)throw Error('poll resets selection');if(!await page.locator('#liquidation-ltv').isDisabled())throw Error('LLTV must be inherited');await page.locator('#lower-market').selectOption('');if(await page.locator('#liquidation-ltv').isDisabled())throw Error('LLTV must be editable');await page.locator('#close-market').click();
 // 콘솔 예치량을 독립적으로 입력하고 지갑 대역의 signTransaction 호출 수를 측정함
 await page.route('**/_astro/index.min.*.js',route=>route.fulfill({contentType:'application/javascript',body:`
   export default {
     requestAccess:async()=>({address:'GBORROWER'}),
     getNetwork:async()=>({networkPassphrase:'Test SDF Network ; September 2015'}),
     signTransaction:async(xdr,opts)=>{
       if(xdr!=='unsigned'||opts.address!=='GBORROWER')throw Error('unexpected draft');
       window.signCalls=(window.signCalls||0)+1;
       return {signerAddress:opts.address,signedTxXdr:'signed'};
     }
   };
 `}));
 let confirmation='';
 page.on('dialog',dialog=>{confirmation=dialog.message();return dialog.accept();});
 await page.locator('button[data-flow="4"]').click();
 await page.locator('#deposit-input').fill('50');
 await page.locator('#amount-input').fill('100');
 await page.locator('#principal').fill('80');
 await page.locator('#open-signer').selectOption('wallet');
 if(await page.locator('#position-p2').innerText()!=='90.9 RCASH')throw Error('confirmed P2');
 await page.locator('#preview-borrow').click();
 await page.locator('#preview-p2').filter({hasText:'170.1234567 RCASH'}).waitFor();
 if(submissions.length||await page.evaluate(()=>window.signCalls))throw Error('preview must not sign or submit');
 await page.locator('#principal').fill('0');
 if(await page.locator('#preview-p2').innerText()!=='—')throw Error('stale P2');
 await page.locator('#preview-borrow').click();
 await page.locator('#preview-status').filter({hasText:'잘못된 원금'}).waitFor();
 await page.locator('#principal').fill('80');
 const response=page.waitForResponse(r=>r.url().endsWith('/api/open/submit'),{timeout:10000});
 await page.locator('#execute').click();await response;
 const [open,signed]=submissions;
 if(previews.length!==3||!confirmation.includes('170.1234567 RCASH'))throw Error('missing refreshed preview in confirmation');
 for(const k of ['market','deposit_amount','amount','principal'])if(previews.at(-1)[k]!==open[k])throw Error('preview inputs differ');
 if(submissions.length!==2||open.action!=='open'||open.deposit_amount!=='50'||open.amount!=='100'||open.principal!=='80'||signed.signedXdr!=='signed'||signed.id!=='draft')throw Error('wallet open submission');
 if(await page.evaluate(()=>window.signCalls)!==1)throw Error('expected one signTransaction');
 if(!(await page.locator('#signature-status').textContent()).includes('1회'))throw Error('signature display');
 await mkdir('out/console',{recursive:true});await page.screenshot({path:'out/console/desktop.png',fullPage:true});await page.setViewportSize({width:390,height:844});await page.screenshot({path:'out/console/mobile.png',fullPage:true});
 if(await page.evaluate(()=>document.documentElement.scrollWidth>window.innerWidth))throw Error('mobile overflow');if(errors.length)throw Error(errors.join('\n'));console.log('브라우저 UI/모바일/CSRF 검사 통과 (fixture)');
}finally{await browser?.close();await new Promise(r=>app.close(r));}
