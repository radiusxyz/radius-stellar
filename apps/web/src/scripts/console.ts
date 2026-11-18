// 서버가 반환한 원장 상태만 표시한다. 화면에서 잔액을 임의 증감시키지 않는다.
type Market={id:string;label:string;lender:string;holder:string;lendingVault:string;collateralVault:string;collateral:string;maturity:number;lowerMarket:string|null};
type Snapshot={market:string;readAt:string;ledger:number;values:Record<string,any>;errors:Record<string,string>};
type Tx={id:string;label:string;actor:string;status:string;createdAt:string;hash?:string;ledger?:number;market?:string;error?:string;before?:Snapshot;after?:Snapshot};
type State={ready:boolean;accounts:Record<string,string>;contracts:Record<string,string>;markets:Market[];transactions:Tx[];csrf:string;job?:{id:string;status:string;error?:string}};
const $=<T extends HTMLElement=HTMLElement>(id:string)=>document.getElementById(id) as T;
const esc=(v:unknown)=>String(v??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]!));
const short=(s:string)=>s?`${s.slice(0,7)}…${s.slice(-6)}`:'—';
const role=(s:string)=>({issuer:'발행자 / 관리자',borrower:'차입자',lender:'대여자',liquidator:'청산인'}[s]||s);
const date=(s:unknown)=>s?new Date(typeof s==='number'?s*1000:String(s)).toLocaleString('ko-KR'):'—';
const fmt=(v:unknown)=>{if(v===undefined||v===null)return '—';try{const n=BigInt(String(v));const sign=n<0n?'-':'';const abs=n<0n?-n:n;const frac=(abs%10000000n).toString().padStart(7,'0').replace(/0+$/,'');return sign+(abs/10000000n).toLocaleString('en-US')+(frac?'.'+frac:'');}catch{return '—';}};
const explorer=(id:string,tx=false)=>`https://stellar.expert/explorer/testnet/${tx?'tx':'contract'}/${encodeURIComponent(id)}`;
const flows=[
 ['1','시장 생성','MarketFactory.create_market(params) · 대여자 승인으로 시장 조건을 고정합니다.',['lender.require_auth → 담보·현금 자격 조회','RepoMarket + LendingVault 배포','현금 SAC 승인과 담보 Vault 준비는 별도 거래'],'deposit_cash'],
 ['2','현금 공급','LendingVault.deposit · 고정 대여자가 현금을 예치하고 지분을 받습니다.',['현금 보유 승인·잔고 확인','대여자 현금 → LendingVault','대여자 지분과 Available Cash 확인'],'deposit_cash'],
 ['3','담보 Vault 준비','CollateralVaultFactory · 보유자와 자산별 Vault를 준비합니다. 현재 실행기는 시장 생성 후 이 절차를 이어서 수행합니다.',['Vault 주소 예측 또는 기존 Vault 조회','mock 발행자의 보유 승인','보유자 승인 배포 또는 기존 Vault 재사용'],'deposit_collateral'],
 ['3-A','담보 사전 예치','CollateralVault.deposit · 담보는 자유 담보 잔고(Unencumbered Balance)에 들어갑니다.',['보유자 승인과 토큰 잔고 확인','담보 전송 → 자유 잔고 증가','시장별 Allocation은 아직 증가하지 않음'],'deposit_collateral'],
 ['4','Repo 개시','RepoRouter.open · 현재 콘솔은 사전 예치된 담보를 사용합니다.',['사용자 승인·자격·만기 검사','lock → Allocation 증가 → open_position','P1 지급 → P2 기록 → 최종 LTV 검사, 실패 시 전체 롤백'],'open'],
 ['5','상환과 담보 반환','RepoMarket.repay → release · 상환과 담보 반환은 별도 거래입니다.',['잔여 상환액과 보유자 현금 확인','전액 상환 → 시장 할당을 자유 잔고로 해제','withdraw → 보유자에게 담보 반환. 만기 자동 실행 없음'],'repay'],
 ['6','부도와 청산','MaturityController → RepoMarket.liquidate · 실제 Testnet 시간과 권한 조건을 검사합니다.',['만기 또는 치유 기한 경과 → 부도 선언','청구권자 할인 0 / 제3자는 우선 기간·ladder 검사','현금 정산 → 담보 압류·전송 → 잔여 채무 확인'],'default'],
 ['7','재담보 · Step-in','LendingVault 지분으로 상위 시장을 만들고 청구권 승계를 확인합니다.',['새 시장 담보로 하위 LendingVault 지분 선택','하위 대여자를 보유자로 지정 → 현금 공급·지분 예치·개시','상위 시장 부도·청산 → 지분 취득. 하위 시장 선택 후 권한 확인'],'deposit_collateral'],
 ['8','여러 Repo 운영','하나의 CollateralVault에서 시장별 Allocation을 분리합니다.',['같은 보유자·담보로 다른 시장 생성','시장별 현금 공급 → 담보 할당·개시','한 시장 정산 후 다른 시장의 할당·채무 유지 확인'],'open'],
 ['9','발행자 동결 · 복구','mock SAC 관리자 기능입니다. 공식 WisdomTree Sandbox 발행자 권한을 대신하지 않습니다.',['동결 → 담보 송수신 차단','현금 상환·할당 해제 → 동결 중 인출 실패 확인','승인 복구 → 자유 담보 인출'],'freeze'],
 ['10','발행자 회수 · 치유','clawback → sync_balance → check_margin · 회수 자체는 마진콜을 자동 호출하지 않습니다.',['실제 담보 회수 → 장부와 차이 확인','동기화·담보 검사 → cure_until 기록','담보 예치·top_up 또는 미치유 시 부도 선언'],'clawback'],
 ['11','대여자 지분 환매','LendingVault.withdraw · 현금 수량을 지정하면 필요한 지분을 소각합니다.',['대여자 지분과 Available Cash 확인','현금 인출 → 지분 소각','대여자 현금 증가와 지분 감소 확인'],'withdraw_cash'],
] as const;
const flowActions=[['create_market'],['deposit_cash'],['inspect'],['deposit_collateral'],['open'],['repay','repay_accrued','withdraw_collateral'],['default','liquidate','settle_exhausted'],['create_market','deposit_cash','deposit_collateral','open','default','liquidate'],['create_market','deposit_cash','deposit_collateral','open','repay'],['freeze','repay','withdraw_collateral','restore'],['clawback','sync','margin','deposit_collateral','top_up','default'],['withdraw_cash']];
const actions:Record<string,{label:string;help:string;amount?:boolean;principal?:boolean;actor?:boolean;signer:string}>={
 deposit_cash:{label:'현금 예치 → LendingVault',help:'고정 대여자의 USDM1 (mock: RCASH)를 현금 볼트로 보내고 대여자에게 지분을 발행합니다.',amount:true,signer:'lender'},
 deposit_collateral:{label:'담보 / 지분 예치 → CollateralVault',help:'보유자의 담보를 자유 잔액으로 예치합니다. 재담보 시장에서는 현금이 아닌 하위 DV 지분 수량입니다.',amount:true,signer:'holder'},
 open:{label:'Repo 개시 · 담보 잠금 + 원금 지급',help:'이미 예치된 자유 담보를 사용합니다(deposit_amount=0). 현재 상환 완료 포지션을 같은 시장에서 재개시할 수 없으므로 새 시장을 만드세요.',amount:true,principal:true,signer:'holder'},
 repay:{label:'전액 상환 · 담보 배정 해제',help:'현재 잔여 상환액을 차입자 지갑에서 지급합니다. 만기 전 일반 상환도 약정 P2 기준입니다.',signer:'holder'},
 repay_accrued:{label:'발생 이자 상환 · 차입자 + 대여자',help:'만기 전 부도 없는 포지션만 가능합니다. 최근 원장 시각을 이자 계산 기준으로 고정하고 차입자·대여자가 공동 승인합니다. 최신 시장 계약이 필요합니다.',signer:'both'},
 withdraw_collateral:{label:'자유 담보 인출',help:'담보 볼트의 자유 잔액만 보유자에게 돌려줍니다. 동결 중이면 전송 실패를 확인할 수 있습니다.',amount:true,signer:'holder'},
 withdraw_cash:{label:'대여자 현금 인출',help:'대여자가 가진 지분 가치와 볼트의 유휴 현금 한도 내에서 출금합니다.',amount:true,signer:'lender'},
 margin:{label:'담보 부족 검사',help:'실제 잔고를 동기화하고 담보가 부족하면 보충 기한을 기록합니다.',signer:'holder'},
 top_up:{label:'자유 담보 추가 배정',help:'미리 예치한 자유 담보를 현재 시장에 추가로 잠급니다. 부족분이 해소되면 보충 기한이 해제됩니다.',amount:true,signer:'holder'},
 default:{label:'부도 선언',help:'통지 기간 중에는 현재 청구권자만 선언할 수 있습니다. 실제 Testnet 시간 경과가 필요합니다.',actor:true,signer:'actor'},
 liquidate:{label:'청산 / Step-in',help:'청산인이 입력한 USDM1 (mock: RCASH)를 지급하고 담보를 받습니다. 지분 담보를 수령하면 하위 시장의 청구권자가 됩니다.',amount:true,actor:true,signer:'actor'},
 freeze:{label:'발행자 · 담보 볼트 동결',help:'WTGXX (mock: RCOLL) SAC에서 볼트 보유 승인을 철회합니다. 이 볼트를 공유하는 모든 시장에 영향을 줍니다.',signer:'issuer'},
 restore:{label:'발행자 · 담보 볼트 승인 복구',help:'WTGXX (mock: RCOLL) SAC에서 보유 승인을 복구합니다.',signer:'issuer'},
 clawback:{label:'발행자 · 담보 회수',help:'볼트의 WTGXX (mock: RCOLL) 잔고를 소각·회수합니다. 이후 담보 부족 검사를 실행해 장부에 반영하세요.',amount:true,signer:'issuer'},
 sync:{label:'실제 담보 잔고 동기화',help:'기부·회수로 발생한 실제 잔고와 장부 차이를 반영합니다. 시장별 부족 여부는 담보 검사에서 판단합니다.',signer:'holder'},
 settle_exhausted:{label:'담보 소진 채권 정산',help:'부도 선언 후 현재 시장의 실제 담보 배정이 0인 경우에만 잔여 채권을 손실로 처리합니다.',signer:'holder'},
};
let selectedFlow=0;
let state:State|null=null;let busy=false;let polling=false;let snapshotBusy=false;let selected=localStorage.getItem('radius-market')||'';let lastJob='';
function notice(text:string,error=false){$('notice').textContent=text;$('notice').classList.toggle('error',error);}
async function api(path:string,body?:unknown){const r=await fetch(path,{...(body?{}:{signal:AbortSignal.timeout(60000)}),headers:body?{'Content-Type':'application/json','X-Console-Token':state?.csrf||''}:{},...(body?{method:'POST',body:JSON.stringify(body)}:{})});const v=await r.json();if(!r.ok)throw new Error(v.error||`HTTP ${r.status}`);return v;}
function current(){return state?.markets.find(m=>m.id===selected);}
function toggleBusy(){for(const id of ['execute','new-market'])$(id).toggleAttribute('disabled',busy||!state?.ready);$('execute').textContent=busy?'거래 실행 / 원장 확정 대기…':($<HTMLSelectElement>('action').value==='create_market'?'시장 생성 입력창 열기 →':$<HTMLSelectElement>('action').value==='inspect'?'주소·잔고 조회 →':'Testnet에서 실행 →');}
// 현금과 DV 지분은 같은 소수점 정밀도를 사용하지만 서로 다른 자산이다.
const collateralUnit=(m:Market|undefined)=>m?.lowerMarket?'DV SHARE':'WTGXX (mock: RCOLL)';
const amountUnit=(action:string,m=current())=>['deposit_cash','withdraw_cash','liquidate'].includes(action)?'USDM1 (mock: RCASH)':collateralUnit(m);
const valueUnit=(key:string,m:Market|undefined)=>key==='lenderShares'?'DV SHARE':['collateral','recorded','free','holderCollateral'].includes(key)?collateralUnit(m):'USDM1 (mock: RCASH)';
const withUnit=(value:unknown,unit:string)=>`${fmt(value)} ${unit}`;
function actionLabel(key:string){return key==='create_market'?'시장 생성 입력':key==='inspect'?'주소·잔고 조회':actions[key].label;}
function stepLabel(i:number,n:number){return flows[i][0]+'.'+String.fromCharCode(65+n);}
function renderActionOptions(i:number){
 $('action').innerHTML=flows.map((f,j)=>'<optgroup label="'+esc(f[0]+' · '+f[1])+'">'+flowActions[j].map((k,n)=>'<option data-flow="'+j+'" value="'+k+'">'+stepLabel(j,n)+' · '+esc(actionLabel(k))+'</option>').join('')+'</optgroup>').join('');
}
function chooseAction(key:string){
 const select=$<HTMLSelectElement>('action');
 const index=Array.from(select.options).findIndex(o=>o.value===key&&Number(o.dataset.flow)===selectedFlow);
 select.selectedIndex=index;

}
function actionChanged(){const action=$<HTMLSelectElement>('action').value;const a=actions[action]||{label:actionLabel(action),help:action==='create_market'?'시장 조건 입력창을 엽니다. 생성 거래는 입력창에서 제출합니다.':'현재 시장의 주소·잔고를 조회합니다. 거래 서명은 필요 없습니다.',signer:action==='create_market'?'시장 입력창에서 지정':'조회 · 서명 불필요',amount:false,principal:false,actor:false};const index=flowActions[selectedFlow].indexOf(action);$('action-context').textContent=index>=0?stepLabel(selectedFlow,index)+' · '+flows[selectedFlow][1]:'다른 흐름의 동작 · 현재 안내 순서와 별도';$('amount-unit').textContent=amountUnit(action);$('amount-title').textContent=action==='open'?'배정할 담보 수량':['deposit_cash','deposit_collateral'].includes(action)?'예치 수량':action==='liquidate'?'지급할 현금':'수량';document.querySelectorAll<HTMLElement>('[data-unit]').forEach(el=>el.textContent=valueUnit(el.dataset.unit!,current()));$('amount-label').hidden=!a.amount;$('principal-label').hidden=!a.principal;$('actor-label').hidden=!a.actor;$('action-help').textContent=a.help;const m=current();const signer=a.signer==='holder'?m?.holder:a.signer==='lender'?m?.lender:a.signer==='actor'?$<HTMLSelectElement>('actor').value:a.signer;const names=signer==='both'?`${role(m?.holder||'borrower')} + ${role(m?.lender||'lender')}`:role(signer||'');$('signer').textContent=names;toggleBusy();}
function selectFlow(i:number){selectedFlow=i;renderActionOptions(i);const f=flows[i];$('flow-number').textContent=`FLOW ${f[0]}`;$('flow-title').textContent=f[1];$('flow-description').textContent=f[2];$('flow-steps').innerHTML=f[3].map((s,n)=>`<li>검사·처리 ${n+1} · ${esc(s)}</li>`).join('');chooseAction(flowActions[i][0]);document.querySelectorAll('#flows button').forEach((b,n)=>b.classList.toggle('active',n===i));$('flow-actions').innerHTML=flowActions[i].map((key,n)=>`<button type="button" class="secondary" data-flow-action="${key}">${stepLabel(i,n)} · ${esc(actionLabel(key))}</button>`).join('');actionChanged();}
function renderState(){if(!state)return;const list=state.markets;if(!list.some(m=>m.id===selected))selected=list[0]?.id||'';$('market').innerHTML=list.length?list.map(m=>`<option value="${esc(m.id)}" ${m.id===selected?'selected':''}>${esc(m.label)} · ${short(m.id)}</option>`).join(''):'<option value="">배포된 시장 없음</option>';
$('repo-markets').innerHTML=list.length?list.map(m=>`<tr><td><button type="button" class="secondary" data-repo-market="${esc(m.id)}" ${m.id===selected?'aria-current="true"':''}>${esc(m.label)}${m.id===selected?' · 선택됨':''}</button><div class="address">${esc(short(m.id))}</div></td><td>${esc(collateralUnit(m))} / USDM1 (mock: RCASH)</td><td>${esc(role(m.holder))} / ${esc(role(m.lender))}</td><td>${esc(date(Number(m.maturity)))}</td><td>${Number(m.maturity)*1000<=Date.now()?'만기 도래':'만기 전'}</td><td><a href="${explorer(m.id)}" target="_blank" rel="noreferrer">계약 ↗</a></td></tr>`).join(''):'<tr><td colspan="6">생성된 Repo 시장이 없습니다. 시장 만들기로 첫 시장을 생성하세요.</td></tr>';
const previousLower=$<HTMLSelectElement>('lower-market').value;
$('lower-market').innerHTML='<option value="">WTGXX (mock: RCOLL) · 기초 담보</option>'+list.map(m=>`<option value="${esc(m.id)}">${esc(m.label)} · LendingVault 지분</option>`).join('');
$<HTMLSelectElement>('lower-market').value=previousLower;
const m=current();$('market-meta').textContent=m?`${date(Number(m.maturity))} · ${role(m.holder)} ↔ ${role(m.lender)}`:'Testnet 배포를 먼저 완료하세요.';$('collateral-symbol').textContent=m?.lowerMarket?'DV SHARE':'WTGXX (mock: RCOLL)';
for(const [el,id] of [['lv-address',m?.lendingVault],['cv-address',m?.collateralVault]]){const a=$<HTMLAnchorElement>(el!);a.textContent=short(id||'');if(id)a.href=explorer(id);else a.removeAttribute('href');}
$('connection').textContent=state.ready?'Testnet 연결 준비 완료':'배포 준비 중';
$('addresses').innerHTML=[...Object.entries(state.accounts).map(([k,v])=>`<div>${esc(role(k))}<a href="https://stellar.expert/explorer/testnet/account/${esc(v)}" target="_blank" rel="noreferrer">${esc(v)}</a></div>`),...Object.entries(state.contracts).map(([k,v])=>`<div>${esc(k)}<a href="${explorer(v)}" target="_blank" rel="noreferrer">${esc(v)}</a></div>`)].join('');
const txs=state.transactions.slice(0,100);$('transactions').innerHTML=txs.length?txs.map(t=>`<tr><td>${esc(t.label)}<small>${esc(date(t.createdAt))}</small></td><td>${esc(role(t.actor))}</td><td><span class="badge ${esc(t.status)}">${esc(({success:'원장 확정',failed:'실패',simulating:'시뮬레이션',pending:'확정 대기',submitting:'제출 중'} as Record<string,string>)[t.status]||t.status)}</span></td><td>${t.hash?`<a href="${explorer(t.hash,true)}" target="_blank" rel="noreferrer">${short(t.hash)} ↗</a>`:'미제출'}</td><td><button class="secondary" data-tx="${esc(t.id)}">${t.before?'잔액 비교':'상세'}</button></td></tr>`).join(''):'<tr><td colspan="5" class="empty">아직 실행한 거래가 없습니다.</td></tr>';
actionChanged();toggleBusy();}
async function refreshSnapshot(){if(!selected||snapshotBusy)return;snapshotBusy=true;$('read-time').textContent='원장 조회 중… Testnet RPC 응답을 기다리고 있습니다.';$('refresh').setAttribute('disabled','');const id=selected;try{const s:Snapshot=await api(`/api/snapshot?market=${encodeURIComponent(id)}`);if(selected!==id)return;if(!s)throw new Error('선택한 시장을 찾을 수 없습니다. 시장 목록을 새로고침하세요.');const v=s.values;for(const k of ['cash','debt','totalAssets','lenderShares','collateral','recorded','free','holderCash','holderCollateral','lenderCash','due'])$(k).textContent=['cash','collateral','holderCash'].includes(k)?fmt(v[k]):withUnit(v[k],valueUnit(k,current()));$('authorized').textContent=v.authorized===true?'승인됨':v.authorized===false?'동결됨':current()?.lowerMarket?'지분 수령 정책 적용':'조회 실패';const p=v.position;$('position-status').textContent=!p?'미개시':p.due==='0'?'상환 / 정산 완료':p.default_at?'부도':p.cure_until?'담보 보충 중':'진행 중';$('position-principal').textContent=withUnit(p?.principal,'USDM1 (mock: RCASH)');$('cure').textContent=date(Number(p?.cure_until)||null);$('default-at').textContent=date(Number(p?.default_at)||null);
$('allocations').innerHTML=Array.isArray(v.allocations)&&v.allocations.length?v.allocations.map((a:any)=>`<div class="allocation-row"><span>${esc(state?.markets.find(m=>m.id===a.market)?.label||short(a.market))}${a.market===selected?' · 현재 시장':''}</span><strong>${withUnit(a.amount,collateralUnit(current()))}</strong></div>`).join(''):'<div class="empty">활성 배정 없음</div>';
$('read-time').textContent=`원장 #${s.ledger.toLocaleString()} · ${date(s.readAt)}`;if(Object.keys(s.errors).length)notice('일부 조회 실패: '+Object.keys(s.errors).join(', ')+' · 실패한 값은 — 로 표시합니다.',true);
}catch(e){$('read-time').textContent='조회 실패 · 표시된 잔액은 이전 조회 값일 수 있습니다.';notice((e as Error).name==='TimeoutError'?'잔고 조회가 60초를 초과했습니다. Testnet RPC 응답이 지연되고 있습니다. 잠시 후 잔액 새로고침을 눌러주세요.':(e as Error).message,true);}finally{snapshotBusy=false;$('refresh').removeAttribute('disabled');if(selected!==id)void refreshSnapshot();}}
async function poll(){if(polling)return;polling=true;try{state=await api('/api/state');busy=state!.job?.status==='running';renderState();const j=state!.job;if(j&&j.status!=='running'&&j.id!==lastJob){lastJob=j.id;notice(j.status==='success'?'동작이 완료되었습니다. 원장 잔액을 다시 조회합니다.':j.error||'실행 실패',j.status==='failed');await refreshSnapshot();}else if(busy)notice('거래를 시뮬레이션하고 서명·제출 중입니다. 확정 전에는 다시 실행하지 마세요.');}catch(e){$('connection').textContent='서버 연결 실패';notice(`로컬 검증 서버가 필요합니다. 저장소에서 npm run console을 실행하세요.\n${(e as Error).message}`,true);}finally{polling=false;}}
async function submit(path:string,body:unknown){if(busy)return;busy=true;toggleBusy();try{await api(path,body);notice('실행 요청을 받았습니다. 거래 해시와 확정 상태가 아래 기록에 표시됩니다.');await poll();}catch(e){busy=false;toggleBusy();notice((e as Error).message,true);}}
function showTx(id:string){const t=state?.transactions.find(t=>t.id===id);if(!t)return;const labels:Record<string,string>={cash:'DV 실제 현금',debt:'DV 미상환 채권',totalAssets:'DV 총자산',lenderShares:'대여자 지분',collateral:'CV 실제 잔고',recorded:'CV 장부 잔고',free:'CV 자유 담보',due:'상환액',holderCash:'차입자 현금',holderCollateral:'차입자 담보',lenderCash:'대여자 현금'};const txMarket=state?.markets.find(m=>m.id===t.market);const rows=Object.entries(labels).map(([k,l])=>{const a=t.before?.values[k],b=t.after?.values[k];let d;try{if(a!==undefined&&b!==undefined)d=BigInt(b)-BigInt(a);}catch{}return `<tr><td>${l} · ${valueUnit(k,txMarket)}</td><td>${fmt(a)}</td><td>${fmt(b)}</td><td class="${d!==undefined&&d>0n?'delta-up':d!==undefined&&d<0n?'delta-down':''}">${d===undefined?'—':(d>0n?'+':'')+fmt(d)}</td></tr>`;}).join('');$('tx-detail').innerHTML=`<p>${esc(t.label)} · ${esc(t.status)} ${t.ledger?`· 원장 #${t.ledger}`:''}</p>${t.error?`<p class="notice error">${esc(t.error)}</p>`:''}${t.hash?`<p><a href="${explorer(t.hash,true)}" target="_blank" rel="noreferrer">${esc(t.hash)} ↗</a></p><button class="secondary" id="recheck">RPC에서 거래 상태 재조회</button>`:''}${t.before?`<div class="table-scroll"><table><thead><tr><th>항목</th><th>실행 전</th><th>실행 후</th><th>변화</th></tr></thead><tbody>${rows}</tbody></table></div>`:''}<details><summary>원본 기록 JSON</summary><pre>${esc(JSON.stringify(t,null,2))}</pre></details>`;$('recheck')?.addEventListener('click',()=>{$<HTMLDialogElement>('tx-dialog').close();void submit('/api/recheck',{hash:t.hash});});$<HTMLDialogElement>('tx-dialog').showModal();}
$('flows').innerHTML=flows.map((f,i)=>`<button data-flow="${i}">${f[0]} &nbsp; ${f[1]}</button>`).join('');$('action').innerHTML=Object.entries(actions).map(([k,a])=>`<option value="${k}">${a.label}</option>`).join('');
$('flows').addEventListener('click',e=>{const b=(e.target as HTMLElement).closest<HTMLButtonElement>('[data-flow]');if(b)selectFlow(Number(b.dataset.flow));});
$('flow-actions').addEventListener('click',e=>{
 const button=(e.target as HTMLElement).closest<HTMLButtonElement>('[data-flow-action]');if(!button)return;
 const key=button.dataset.flowAction!;
 if(key==='create_market'){if(!state?.ready||busy){notice('서버 준비 및 진행 중인 거래를 확인하세요.',true);return;}$<HTMLDialogElement>('market-dialog').showModal();return;}
 if(key==='inspect'){void refreshSnapshot();return;}
 chooseAction(key);actionChanged();$('action-form').scrollIntoView({behavior:'smooth',block:'center'});
});
$('action').addEventListener('change',()=>{
 const select=$<HTMLSelectElement>('action');const key=select.value;
 const flow=Number(select.selectedOptions[0].dataset.flow);
 selectFlow(flow);chooseAction(key);actionChanged();
});$('actor').addEventListener('change',actionChanged);
$('market').addEventListener('change',()=>{selected=$<HTMLSelectElement>('market').value;localStorage.setItem('radius-market',selected);for(const k of ['cash','debt','totalAssets','lenderShares','collateral','recorded','free','holderCash','holderCollateral','lenderCash','due','authorized','position-principal','cure','default-at','position-status'])$(k).textContent='—';$('allocations').textContent='조회 중…';$('read-time').textContent='선택한 시장 조회 중…';renderState();void refreshSnapshot();});
$('repo-markets').addEventListener('click',e=>{const button=(e.target as HTMLElement).closest<HTMLButtonElement>('[data-repo-market]');if(!button)return;const select=$<HTMLSelectElement>('market');select.value=button.dataset.repoMarket!;select.dispatchEvent(new Event('change'));$('market-meta').scrollIntoView({behavior:'smooth',block:'center'});});
$('refresh').addEventListener('click',()=>void refreshSnapshot());
$('action-form').addEventListener('submit',e=>{e.preventDefault();if(busy||!state?.ready)return;const action=$<HTMLSelectElement>('action').value;
 if(action==='create_market'){$<HTMLDialogElement>('market-dialog').showModal();return;}
 if(action==='inspect'){void refreshSnapshot();return;}
 const a=actions[action];if(!confirm(`${current()?.label}\n${a.label}\n${a.amount?'수량: '+$<HTMLInputElement>('amount-input').value+' '+amountUnit(action)+'\n':''}${a.principal?'대출 원금: '+$<HTMLInputElement>('principal').value+' USDM1 (mock: RCASH)\n':''}서명: ${$('signer').textContent}\nTestnet 거래를 제출할까요?`))return;void submit('/api/action',{market:selected,action,amount:$<HTMLInputElement>('amount-input').value,principal:$<HTMLInputElement>('principal').value,actor:$<HTMLSelectElement>('actor').value});});
$('new-market').addEventListener('click',()=>$<HTMLDialogElement>('market-dialog').showModal());$('close-market').addEventListener('click',()=>$<HTMLDialogElement>('market-dialog').close());$('close-tx').addEventListener('click',()=>$<HTMLDialogElement>('tx-dialog').close());
$('market-form').addEventListener('submit',e=>{e.preventDefault();$<HTMLDialogElement>('market-dialog').close();void submit('/api/market',{label:$<HTMLInputElement>('market-name').value,lender:$<HTMLDetailsElement>('market-advanced').open?$<HTMLSelectElement>('market-lender').value:'lender',holder:$<HTMLDetailsElement>('market-advanced').open?$<HTMLSelectElement>('market-holder').value:'borrower',lowerMarket:$<HTMLSelectElement>('lower-market').value,duration:$<HTMLInputElement>('duration').value,yearBasisDays:$<HTMLInputElement>('year-basis-days').value});});
$('transactions').addEventListener('click',e=>{const b=(e.target as HTMLElement).closest<HTMLButtonElement>('[data-tx]');if(b)showTx(b.dataset.tx!);});
$('export').addEventListener('click',()=>{if(!state)return;const {csrf,...data}=state;const url=URL.createObjectURL(new Blob([JSON.stringify(data,null,2)],{type:'application/json'}));const a=document.createElement('a');a.href=url;a.download='radius-testnet-transactions.json';a.click();URL.revokeObjectURL(url);});
selectFlow(0);void poll().then(()=>{if(state?.ready){notice('실제 Testnet 배포에 연결했습니다. 시장을 선택하고 잔액을 확인하세요.');void refreshSnapshot();}});setInterval(()=>void poll(),2500);
