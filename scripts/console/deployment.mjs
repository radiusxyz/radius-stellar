import * as S from '@stellar/stellar-sdk';
import {units} from './amounts.mjs';
// v5부터 코드 관리자와 신규 마켓의 WASM 버전을 지정함
export const DEPLOYMENT_VERSION=5;
export const SUPPORTED_VERSIONS=[2,3,4,DEPLOYMENT_VERSION];
export const modules=['collateral_vault','collateral_vault_factory','lending_vault','permission_adapter','participant_registry','fixed_price_adapter','repo_router','repo_market','market_factory','protocol_config','market_registry','price_feed_adapter','nav_oracle'];
// 생성 시 실제 계약 존재가 필요한 의존성부터 배포한다. 순환 주소는 미리 예측한다.
export const deploymentOrder=['market_registry','protocol_config','permission_adapter','participant_registry','repo_router','fixed_price_adapter','collateral_vault_factory','price_feed_adapter','nav_oracle','market_factory'];
const integer=(v,min,max,label)=>{if(!Number.isSafeInteger(v)||v<min||v>max)throw Error(`${label} 범위를 확인하세요.`);return v;};
export function bootstrapSettings(input) {
  if(!input?.nav || !S.StrKey.isValidContract(input.nav.feed||'')) throw Error('CONSOLE_BOOTSTRAP_CONFIG에 실제 Testnet NAV feed 주소와 feedAsset을 설정하세요. 임의 가격원으로 대체하지 않습니다.');
  const nav=input.nav, a=nav.feedAsset;
  if(!a||!['Stellar','Other'].includes(a.kind)||typeof a.value!=='string' || (a.kind==='Stellar'?!S.StrKey.isValidContract(a.value):! /^[A-Za-z0-9_]{1,32}$/.test(a.value)))throw Error('NAV feedAsset 식별자를 확인하세요.');
  const {codeAdmin}=input;
  if(codeAdmin!==undefined && (typeof codeAdmin!=='string'||(!S.StrKey.isValidContract(codeAdmin)&&!S.StrKey.isValidEd25519PublicKey(codeAdmin))))throw Error('codeAdmin에 Stellar G 또는 C 주소를 지정하세요.');
  return {codeAdmin,nav:{feed:nav.feed,feedAsset:{kind:a.kind,value:a.value},decimals:integer(nav.decimals,0,18,'피드 decimals'),maxAge:integer(nav.maxAge??3600,60,259200,'maxAge'),floor:units(nav.floor??'0.95'),sourceDelay:integer(nav.sourceDelay??3600,1,31536000,'sourceDelay')},policy:protocolSettings(input.policy)};
}
export function protocolSettings(p={}) {
  const dayCountBasis=p.dayCountBasis??360;
  if(![360,365].includes(dayCountBasis))throw Error('dayCountBasis는 360 또는 365여야 합니다.');
  const ltv=p.borrowLtv??[9200,9100,9000];
  if(!Array.isArray(ltv)||ltv.length<1||ltv.length>3)throw Error('borrowLtv는 단계별 1~3개 값이어야 합니다.');
  ltv.forEach((v,i)=>{integer(v,1,10000,'LTV');if(i&&v>=ltv[i-1])throw Error('상위 단계 LTV는 하위보다 작아야 합니다.');});
  // 청산 기한(초)과 담보 할인(bps). 범위는 ProtocolConfig의 하한·상한과 같음
  const graceMin=integer(p.gracePeriodMin??600,600,2592000,'gracePeriodMin'), graceMax=integer(p.gracePeriodMax??2592000,600,2592000,'gracePeriodMax');
  if(graceMin>graceMax)throw Error('gracePeriodMin은 gracePeriodMax 이하여야 합니다.');
  const liquidationDiscountBps=integer(p.liquidationDiscountBps??200,1,1500,'liquidationDiscountBps');
  return {dayCountBasis,borrowLtv:[...ltv],minDebt:units(p.minDebt??'0.1'),maxTerm:integer(p.maxTerm??31536000,60,315360000,'maxTerm'),maxApr:integer(p.maxApr??10000,1,4294967295,'maxApr'),factoryDelay:integer(p.factoryDelay??3600,1,31536000,'factoryDelay'),gracePeriodMin:graceMin,gracePeriodMax:graceMax,lenderPriorityPeriod:integer(p.lenderPriorityPeriod??86400,0,2592000,'lenderPriorityPeriod'),liquidationDiscountBps};
}
export function constructorConfigs(accounts,c,hashes,settings) {
  const {nav,policy:p,codeAdmin=accounts.issuer}=settings;
  const assets=[c.collateral,c.cash,...(c.usdm1?[c.usdm1]:[])];
  return {
    market_registry:{admin_address:accounts.issuer,factory_delay:BigInt(p.factoryDelay)},
    protocol_config:{admin_address:accounts.issuer,max_depth:p.borrowLtv.length},
    permission_adapter:{updater:accounts.issuer,upgrade_admin:codeAdmin},
    participant_registry:{admin:accounts.issuer,factory:c.market_factory,permission_adapter:c.permission_adapter},
    repo_router:{factory:c.market_factory,registry:c.participant_registry,vault_factory:c.collateral_vault_factory},
    fixed_price_adapter:{config:{factory:c.market_factory,assets}},
    collateral_vault_factory:{wasm_hash:Buffer.from(hashes.collateral_vault,'hex'),router:c.repo_router,market_factory:c.market_factory},
    ...(nav && {
      price_feed_adapter:{config:{collateral:c.collateral,feed:nav.feed,feed_asset:{tag:nav.feedAsset.kind,values:[nav.feedAsset.value]},network_id:S.hash(Buffer.from(S.Networks.TESTNET)),decimals:nav.decimals,max_age:BigInt(nav.maxAge)}},
      nav_oracle:{owner:codeAdmin,collateral:c.collateral,initial_source:c.price_feed_adapter,source_delay:BigInt(nav.sourceDelay)},
    }),
    market_factory:{router:c.repo_router,registry:c.participant_registry,vault_factory:c.collateral_vault_factory,protocol_config:c.protocol_config,market_registry:c.market_registry,market_hash:Buffer.from(hashes.repo_market,'hex'),vault_hash:Buffer.from(hashes.lending_vault,'hex'),base_assets:assets,code_admin:codeAdmin},
  };
}
// 현금 대여 정책과 담보 정책만 등록한다. KYC와 NAV는 별도 설정이다.
export function assetPolicyCalls(c,p) {
  const cashPolicies = [['policy-lending', c.cash]];
  if (c.usdm1) cashPolicies.push(['policy-lending-usdm1', c.usdm1]);
  return [
    ['policy-max-term',c.protocol_config,'set_max_term',{max_term:BigInt(p.maxTerm)}],
    ['policy-max-apr',c.protocol_config,'set_max_apr',{max_apr:p.maxApr}],
    ['policy-grace',c.protocol_config,'set_grace_period_bounds',{min:BigInt(p.gracePeriodMin),max:BigInt(p.gracePeriodMax)}],
    ['policy-lender-priority',c.protocol_config,'set_lender_priority_period',{period:BigInt(p.lenderPriorityPeriod)}],
    ...cashPolicies.map(([label,asset])=>[
      label,c.protocol_config,'set_lending_asset',
      {asset,policy:{min_debt:p.minDebt,day_count_basis:p.dayCountBasis}},
    ]),
    ['policy-collateral',c.protocol_config,'set_collateral',{asset:c.collateral,profile:{collateral_vault_factory:c.collateral_vault_factory,price_adapter:c.fixed_price_adapter,participants:c.participant_registry,liquidation_discount_bps:p.liquidationDiscountBps}}],
    ...p.borrowLtv.map((ltv,i)=>[`policy-ltv-${i+1}`,c.protocol_config,'set_borrow_ltv',{asset:c.collateral,depth:i+1,ltv_bps:ltv}]),
  ];
}
// 모의 자산 콘솔에서 재담보 차입을 포함해 차입자로 전환할 계정에만 담보 승인을 준비함
export function policyCalls(c,accounts,settings) {
  return [
    ...assetPolicyCalls(c,settings.policy),
    ['policy-nav',c.protocol_config,'set_nav_policy',{asset:c.collateral,policy:{adapter:c.nav_oracle,floor:settings.nav.floor}}],
    ...Object.entries(accounts).filter(([role])=>role!=='issuer').map(([role,participant])=>[
      `permission-${role}-collateral`,c.permission_adapter,'set_approval',
      {participant,asset:c.collateral,valid_until:(1n<<64n)-1n},
    ]),
    ['approve-factory',c.market_registry,'bootstrap_factory',{factory:c.market_factory}],
  ];
}
