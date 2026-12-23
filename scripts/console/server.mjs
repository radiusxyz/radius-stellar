// localhost 전용 검증 서버. 미리 정의한 동작만 허용하며 임의 계약 호출·명령 실행 API는 제공하지 않는다.
import http from 'node:http';
import { readFile, stat } from 'node:fs/promises';
import { resolve, extname, sep } from 'node:path';
import { randomBytes } from 'node:crypto';
import { pathToFileURL } from 'node:url';
import { acquireLock } from './lock.mjs';
import { Engine, ROOT } from './engine.mjs';
const stringify=v=>JSON.stringify(v,(_,v)=>typeof v==='bigint'?v.toString():v);
export function createApp(engine,{port=4321,dist=resolve(ROOT,'apps/web/dist')}={}) {
  const csrf=randomBytes(24).toString('hex');let job=null,preparing=false;
  return http.createServer(async(req,res)=>{
    const send=(status,data)=>{res.writeHead(status,{'Content-Type':'application/json; charset=utf-8','Cache-Control':'no-store'});res.end(stringify(data));};
    const hosts=[`localhost:${port}`,`127.0.0.1:${port}`];
    if(!hosts.includes(req.headers.host))return send(403,{error:'localhost에서만 접근할 수 있습니다.'});
    if(req.headers.origin && !hosts.map(h=>`http://${h}`).includes(req.headers.origin))return send(403,{error:'다른 출처의 요청을 거부했습니다.'});
    res.setHeader('X-Content-Type-Options','nosniff');res.setHeader('X-Frame-Options','DENY');
    try {
      const url=new URL(req.url,`http://${req.headers.host}`);
      if(url.pathname==='/api/state' && req.method==='GET')return send(200,{...engine.publicState(),csrf,job});
      if(url.pathname==='/api/snapshot' && req.method==='GET')return send(200,await engine.snapshot(url.searchParams.get('market')));
      if(url.pathname.startsWith('/api/') && req.method==='POST') {
        if(req.headers['x-console-token']!==csrf || !req.headers['content-type']?.startsWith('application/json'))return send(403,{error:'검증 화면에서 요청하세요.'});
        let text='';for await(const chunk of req){text+=chunk;if(text.length>(url.pathname==='/api/open/submit'?65536:8192))return send(413,{error:'요청이 너무 큽니다.'});}
        const input=JSON.parse(text||'{}');
        if(preparing || job?.status==='running')return send(409,{error:'현재 거래가 끝난 뒤 실행하세요.'});
        if(!engine.state.ready)return send(409,{error:'npm run console:bootstrap으로 Testnet을 먼저 준비하세요.'});
        if(url.pathname!=='/api/recheck' && engine.state.transactions.some(t=>['submitting','pending'].includes(t.status)))return send(409,{error:'미확정 거래가 있습니다. 거래 해시를 재조회해 결과를 확인하세요.'});
        if(url.pathname==='/api/open/preview')return send(200,await engine.previewBorrow(input));
        if(url.pathname==='/api/open/prepare') {
          preparing=true;
          try {return send(200,await engine.prepareWalletOpen(input));}
          finally {preparing=false;}
        }
        let work;
        if(url.pathname==='/api/open/submit')work=()=>engine.submitWalletOpen(input);
        else if(url.pathname==='/api/action')work=()=>engine.action(input);
        else if(url.pathname==='/api/market')work=()=>engine.createMarket(input);
        else if(url.pathname==='/api/recheck')work=()=>engine.recheck(input.hash);
        else return send(404,{error:'없는 API입니다.'});
        job={id:randomBytes(8).toString('hex'),status:'running',startedAt:new Date().toISOString()};
        const current=job;
        Promise.resolve().then(work).then(result=>{current.status='success';current.result=result;}).catch(e=>{current.status='failed';current.error=e.message;}).finally(()=>{current.finishedAt=new Date().toISOString();});
        return send(202,{job});
      }
      if(req.method!=='GET')return send(405,{error:'허용하지 않는 요청입니다.'});
      const path=resolve(dist,'.'+decodeURIComponent(url.pathname==='/'?'/index.html':url.pathname));
      if(!path.startsWith(dist+sep))return send(403,{error:'허용하지 않는 경로입니다.'});
      if(!(await stat(path)).isFile())return send(404,{error:'파일이 없습니다.'});
      const types={'.html':'text/html; charset=utf-8','.js':'text/javascript; charset=utf-8','.css':'text/css; charset=utf-8','.svg':'image/svg+xml','.json':'application/json'};
      res.writeHead(200,{'Content-Type':types[extname(path)]||'application/octet-stream'});res.end(await readFile(path));
    } catch(e) {send(e.code==='ENOENT'?404:400,{error:e.message});}
  });
}
if(process.argv[1] && import.meta.url===pathToFileURL(resolve(process.argv[1])).href) {
  const release=await acquireLock();
  for(const signal of ['SIGINT','SIGTERM'])process.on(signal,async()=>{await release();process.exit(0);});
  const port=Number(process.env.CONSOLE_PORT||4321);const engine=await new Engine().load();
  createApp(engine,{port}).listen(port,'127.0.0.1',()=>console.log(`Radius Testnet 검증 화면: http://127.0.0.1:${port}`));
}
