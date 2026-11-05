// CLI와 웹 서버가 같은 계정 sequence와 상태 파일을 동시에 수정하지 않도록 프로세스 잠금을 유지한다.
import {mkdir,open,readFile,unlink} from 'node:fs/promises';
import {ROOT} from './engine.mjs';
export async function acquireLock(){
 const path=`${ROOT}out/console/process.lock`;await mkdir(`${ROOT}out/console`,{recursive:true,mode:0o700});
 for(let attempt=0;attempt<2;attempt++){
  try{const f=await open(path,'wx',0o600);await f.writeFile(String(process.pid));await f.close();return async()=>{try{if((await readFile(path,'utf8'))===String(process.pid))await unlink(path);}catch(e){if(e.code!=='ENOENT')throw e;}};}
  catch(e){if(e.code!=='EEXIST')throw e;let pid;try{pid=Number(await readFile(path,'utf8'));}catch(err){if(err.code==='ENOENT')continue;throw err;}
   if(!Number.isInteger(pid)||pid<=0)throw Error('잠금 파일이 유효하지 않습니다. 실행 중인 콘솔을 확인하세요.');
   try{process.kill(pid,0);throw Error('검증 서버 또는 CLI가 실행 중입니다. 서버를 종료한 뒤 CLI를 실행하세요.');}catch(err){if(err.code!=='ESRCH')throw err;await unlink(path);}
  }
 }
 throw Error('다른 프로세스가 검증 상태를 사용 중입니다.');
}
