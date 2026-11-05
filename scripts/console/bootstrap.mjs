// 재실행 시 성공한 단계는 건너뛰고 같은 Testnet 계정과 배포 주소를 재사용한다.
import { Engine } from './engine.mjs';
import { acquireLock } from './lock.mjs';
const release=await acquireLock();
const engine=await new Engine().load();
const record=engine.record.bind(engine);
engine.record=async item=>{console.log(`[${item.actor}] ${item.label}`);return record(item);};
try { await engine.bootstrap();console.log('Testnet 준비 완료:',engine.state.markets.map(m=>({market:m.id,lendingVault:m.lendingVault,collateralVault:m.collateralVault}))); }
catch(e){console.error(e.message);process.exitCode=1;}
finally { await release(); }
