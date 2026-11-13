const table=document.getElementById('verification-transactions')!;
const status=document.getElementById('verification-status')!;
const esc=(x:unknown)=>String(x??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]!));
const labels:Record<string,string>={success:'원장 확정',failed:'실패',pending:'확정 대기',submitting:'제출 중',simulating:'시뮬레이션',interrupted_before_submission:'제출 전 중단'};
let loading=false;
async function refresh(){
 if(loading)return;loading=true;
 try{
  const response=await fetch('/testnet-verification.json',{cache:'no-store',signal:AbortSignal.timeout(10000)});
  if(!response.ok)throw Error('별도 검증 기록이 아직 없습니다.');
  const data=await response.json();
  status.textContent=`${new Date(data.updatedAt).toLocaleString('ko-KR',{timeZone:'Asia/Seoul'})} KST 갱신 · 검증 완료 ${data.cases.length}건 · 거래 ${data.transactions.length}건`;
  table.innerHTML=data.transactions.map((t:any)=>`<tr><td>${esc(t.label)}<small>${esc(new Date(t.createdAt).toLocaleString('ko-KR',{timeZone:'Asia/Seoul'}))}</small></td><td>${esc(t.actor)}</td><td>${esc(t.expectedRejection?'예상 거부':labels[t.status]||t.status)}${!t.hash?' · 미제출':''}${t.ledger?` · #${esc(t.ledger)}`:''}</td><td>${t.hash?`<a href="https://stellar.expert/explorer/testnet/tx/${encodeURIComponent(t.hash)}" target="_blank" rel="noreferrer">${esc(t.hash.slice(0,10))}… ↗</a>`:'원장 거래 없음'}</td><td><details><summary>기록</summary><pre>${esc(JSON.stringify(t,null,2))}</pre></details></td></tr>`).join('')||'<tr><td colspan="5">아직 제출한 거래가 없습니다.</td></tr>';
 }catch(error){status.textContent=(error as Error).message;}finally{loading=false;}
}
document.getElementById('refresh-verification')!.addEventListener('click',()=>void refresh());
void refresh();setInterval(()=>void refresh(),5000);
