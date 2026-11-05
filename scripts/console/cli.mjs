// UI와 동일한 실행 엔진을 사용하는 Testnet CLI. 키를 출력하지 않는다.
import {Engine} from './engine.mjs';
import { acquireLock } from './lock.mjs';
const release=await acquireLock();
const engine=await new Engine().load();const [command,...args]=process.argv.slice(2);
const output=v=>console.log(JSON.stringify(v,(_,v)=>typeof v==='bigint'?v.toString():v,2));
try {
 if(command==='status')output(engine.publicState());
 else if(command==='snapshot')output(await engine.snapshot(args[0]||engine.state.markets[0]?.id));
 else if(command==='recheck')output(await engine.recheck(args[0]));
 else if(command==='action'||command==='market') {
  if(!engine.state.ready)throw new Error('먼저 npm run console:bootstrap을 실행하세요.');
  if(engine.state.transactions.some(t=>['pending','submitting'].includes(t.status)))throw new Error('미확정 거래를 recheck로 확인하세요.');
  const input=JSON.parse(args[0]||'{}');
  if(command==='action'){input.market ||= engine.state.markets[0]?.id;output(await engine.action(input));}
  else output(await engine.createMarket(input));
 } else console.log('사용법: node scripts/console/cli.mjs status|snapshot [시장주소]|recheck <해시>|action <JSON>|market <JSON>');
} catch(e){console.error(e.message);process.exitCode=1;}
finally { await release(); }
