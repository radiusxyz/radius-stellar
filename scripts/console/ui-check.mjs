// 브라우저 검사는 명시적인 fixture로 UI 상태·접근 제한을 확인한다. 실제 Testnet 검증과 구분한다.
import { chromium } from '@playwright/test';import {createApp} from './server.mjs';import {mkdir} from 'node:fs/promises';
const id='CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAD2KM';
const fixture={ready:true,accounts:{borrower:'GBORROWER',lender:'GLENDER'},contracts:{cash:id,collateral:id},markets:[{id,label:'UI 검증 Repo',holder:'borrower',lender:'lender',collateral:id,lendingVault:id,collateralVault:id,assetDecimals:7,collateralDecimals:7,shareDecimals:13,maturity:1900000000}],transactions:[]};
const app=createApp({state:fixture,publicState:()=>fixture,snapshot:async()=>({market:id,ledger:123,readAt:new Date().toISOString(),values:{risk:{due:'909000000',ltv_bps:'9090',lltv_bps:9500,liquidatable:false},matured:false,cash:'1000000000',debt:'909000000',totalAssets:'1909000000',lenderShares:'1000000000000000',collateral:'1000000000',recorded:'1000000000',free:'0',holderCash:'900000000',holderCollateral:'0',lenderCash:'99000000000',due:'909000000',authorized:true,allocations:[{market:id,amount:'1000000000'}],position:{principal:'900000000',due:'909000000',opened:1}},errors:{}})}, {port:4322});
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
 await page.getByRole('button',{name:'＋ 시장 만들기'}).click();await page.locator('#lower-market').selectOption(id);await page.waitForTimeout(3200);if(await page.locator('#lower-market').inputValue()!==id)throw Error('poll resets selection');await page.locator('#close-market').click();
 await mkdir('out/console',{recursive:true});await page.screenshot({path:'out/console/desktop.png',fullPage:true});await page.setViewportSize({width:390,height:844});await page.screenshot({path:'out/console/mobile.png',fullPage:true});
 if(await page.evaluate(()=>document.documentElement.scrollWidth>window.innerWidth))throw Error('mobile overflow');if(errors.length)throw Error(errors.join('\n'));console.log('브라우저 UI/모바일/CSRF 검사 통과 (fixture)');
}finally{await browser?.close();await new Promise(r=>app.close(r));}
