#!/usr/bin/env python3
"""Read-only ABI probing of the official contract catalog. Never submits a tx."""
import argparse, concurrent.futures, hashlib, json, subprocess, urllib.request
from pathlib import Path
# 설정의 공개 RPC를 읽어 공급자 인터페이스와 네트워크 정보를 확인한다. 거래는 제출하지 않는다.
ROOT=Path(__file__).resolve().parents[1]
# 공급자별로 반드시 존재해야 하는 함수명이다. 인자·반환 타입 전체나 실가격 지원까지 검증하지는 않는다.
EXPECTED={'Sep40':{'base','decimals','lastprice'},'Band':{'get_ref_data'},'Dia':{'read_oracle_value'},'Chainlink':{'latest_round'},'RedStone':{'read_price_data_for_feed'},'Pyth':{'verify_update'}}
# 하나의 공급자 주소에서 CLI로 인터페이스를 읽고 필수 함수명과 인터페이스 해시를 기록한다.
def probe(item):
 net,name,entry=item
 try:
  profile=json.loads((ROOT/f'config/oracles/{net}.json').read_text())
  cmd=['stellar','contract','info','interface','--rpc-url',profile['rpc_url'],'--network-passphrase',profile['passphrase'],'--contract-id',entry['address'],'--output','json']
  r=subprocess.run(cmd,cwd=ROOT,text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=40)
  if r.returncode:return net,name,entry['dataset'],{'status':'rpc_unavailable_or_contract_missing','error':r.stderr[-600:]}
  spec=json.loads(r.stdout);functions=[v['function_v0']['name']for v in spec if 'function_v0'in v]
  backend='Sep40' if name=='reflector' or entry['dataset']=='sep40' else {'redstone':'RedStone','band':'Band','dia':'Dia','pyth':'Pyth','chainlink':'Chainlink'}[name]
  missing=sorted(EXPECTED[backend]-set(functions))
  return net,name,entry['dataset'],{'status':'abi_compatible' if not missing else 'abi_mismatch','missing':missing,'functions':functions,'spec_sha256':hashlib.sha256(r.stdout.encode()).hexdigest()}
 except Exception as e:return net,name,entry['dataset'],{'status':'probe_error','error':str(e)}
# 선택한 네트워크의 모든 공급자 주소를 최대 4개씩 병렬 조회한다.
def main():
 ap=argparse.ArgumentParser();ap.add_argument('--network',choices=['mainnet','testnet','both'],default='both');a=ap.parse_args();nets=['mainnet','testnet']if a.network=='both'else[a.network];docs={n:json.loads((ROOT/f'config/oracles/{n}.json').read_text())for n in nets}
 tasks=[(net,name,c)for net,d in docs.items()for name,p in d['providers'].items()for c in p['contracts']]
 results=[]
 with concurrent.futures.ThreadPoolExecutor(max_workers=4)as pool:
  for net,name,dataset,result in pool.map(probe,tasks):
   address=next(c['address'] for c in docs[net]['providers'][name]['contracts'] if c['dataset']==dataset)
   results.append({'network':net,'provider':name,'dataset':dataset,'address':address,**result});print(net,name,dataset,result['status'],flush=True)
 # RPC가 돌려주는 passphrase를 설정과 비교하여 다른 네트워크 접속을 탐지한다.
 network_checks={}
 for net,p in docs.items():
  try:
   cmd=['stellar','network','info','--rpc-url',p['rpc_url'],'--network-passphrase',p['passphrase'],'--output','json']
   r=subprocess.run(cmd,cwd=ROOT,text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=30)
   if r.returncode:raise ValueError(r.stderr[-600:]+r.stdout[-600:])
   result=json.loads(r.stdout)
   network_checks[net]={'status':'matched' if result.get('passphrase')==p['passphrase'] else 'mismatch','rpc_url':p['rpc_url'],'protocol_version':result.get('protocol_version',result.get('protocolVersion'))}
  except Exception as e:network_checks[net]={'status':'probe_error','error':str(e)}
 # 성공·불일치·조회 실패를 함께 JSON에 저장한다. checked_date는 현재 코드에 고정된 날짜다.
 report={'network_checks':network_checks,'kind':'read_only_rpc_abi_probe','checked_date':'2026-11-05','transactions_submitted':0,'results':results}
 (ROOT/'out/oracles').mkdir(parents=True,exist_ok=True)
 (ROOT/'out/oracles/oracle-network-probe.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
