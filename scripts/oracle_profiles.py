#!/usr/bin/env python3
"""Validate network catalogs and prepare immutable adapter constructors. No writes to chains."""
import argparse, base64, binascii, hashlib, json, re
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
PASSES={'mainnet':'Public Global Stellar Network ; September 2015','testnet':'Test SDF Network ; September 2015'}
PROVIDERS={'redstone','reflector','band','dia','pyth','chainlink'}
def contract_id(value):
 try:
  raw=base64.b32decode(value);return len(raw)==35 and raw[0]==16 and int.from_bytes(raw[-2:],'little')==binascii.crc_hqx(raw[:-2],0)
 except (ValueError,TypeError,binascii.Error):return False

def validate(profile):
 errors=[];net=profile.get('network');expected=PASSES.get(net)
 if profile.get('passphrase')!=expected or not expected:errors.append('network/passphrase mismatch')
 if expected and profile.get('network_id')!=hashlib.sha256(expected.encode()).hexdigest():errors.append('network_id mismatch')
 if set(profile.get('providers',{}))!=PROVIDERS:errors.append('all six provider entries required')
 for name,p in profile.get('providers',{}).items():
  for c in p['contracts']:
   if not contract_id(c['address']):errors.append(f'{name}: invalid contract address')
 return errors

def prepare(profile,provider,dataset,market='repo_wtgxx_usdm1'):
 errors=validate(profile)
 if errors:raise ValueError('; '.join(errors))
 p=profile['providers'][provider];entry=next((e for e in p['contracts']if e['dataset']==dataset),None)
 if not entry:raise ValueError('No official address for provider/dataset on selected network')
 m=profile['markets'][market]
 if not contract_id(m.get('factory')):raise ValueError('market factory contract is required')
 age=m.get('max_age_seconds')
 if not isinstance(age,int) or isinstance(age,bool) or age<=0:raise ValueError('reviewed max_age_seconds is required')
 backend='Sep40' if provider=='reflector' or dataset=='sep40' else {'redstone':'RedStone','band':'Band','dia':'Dia','pyth':'Pyth','chainlink':'Chainlink'}[provider]
 decimals={'Band':9,'Dia':8,'RedStone':8,'Chainlink':18,'Pyth':18}.get(backend)
 if backend=='Sep40':
  decimals=m.get('oracle_decimals')
  if not isinstance(decimals,int)or not 0<=decimals<=18:raise ValueError('verified SEP-40 oracle_decimals required')
 base=m.get('oracle_base') if backend=='Sep40' else {'Other':'USD'}
 if not base:raise ValueError('verified SEP-40 oracle_base required')
 required_key={'Band':'Band','Dia':'Dia','RedStone':'RedStone','Chainlink':'Chainlink','Pyth':'Pyth'}
 bindings=[]
 if len(m.get('bindings',[]))!=2:raise ValueError('explicit collateral and cash bindings required')
 if {b.get('role')for b in m['bindings']}!={'collateral','cash'}:raise ValueError('one collateral and one cash role required')
 for b in m['bindings']:
  if not b.get('support_confirmed') or not b.get('support_evidence_url'):raise ValueError(f'{b["asset"]}: provider feed support evidence required; no substitutions')
  if b.get('provider')!=provider or b.get('dataset')!=dataset:raise ValueError('mixed providers/datasets are not allowed in one adapter')
  if not contract_id(b.get('stellar_asset')):raise ValueError('explicit Stellar token contract required')
  key=b.get('feed_key')
  if not isinstance(key,dict)or len(key)!=1:raise ValueError('explicit typed provider feed_key required')
  kind,value=next(iter(key.items()))
  if backend=='Sep40':
   if kind not in ['Stellar','Other']:raise ValueError('SEP-40 Stellar/Other identifier required')
   if kind=='Stellar'and not contract_id(value):raise ValueError('invalid Stellar feed key')
  elif kind!=required_key[backend]:raise ValueError('feed key does not match provider ABI')
  if backend=='Chainlink':
   if not isinstance(value,str)or len(value)!=64:raise ValueError('32-byte data_id hex required')
   try:bytes.fromhex(value)
   except ValueError:raise ValueError('invalid data_id hex')
  if backend=='Pyth'and(not isinstance(value,int)or isinstance(value,bool)or not 0<value<2**32):raise ValueError('positive Pyth feed_id required')
  if kind in ['Other','Band']and(not isinstance(value,str)or not re.fullmatch(r'[A-Za-z0-9_]{1,32}',value)):raise ValueError('valid Soroban Symbol required')
  if kind in ['Dia','RedStone']and(not isinstance(value,str)or not 0<len(value)<=128):raise ValueError('non-empty provider key of at most 128 characters required')
  bindings.append({'asset':b['stellar_asset'],'feed_asset':key})
 if bindings[0]['asset']==bindings[1]['asset']:raise ValueError('collateral and cash mappings must be distinct')
 if backend=='Pyth'and m.get('pyth_channel',2)not in range(4):raise ValueError('Pyth channel must be 0..3')
 return {'factory':m['factory'],'mode':{'Oracle':{'backend':{'Pyth':m.get('pyth_channel',2)}if backend=='Pyth'else backend,'network_id':profile['network_id'],'feed':entry['address'],'base':base,'decimals':decimals,'max_age':age,'bindings':bindings}}}

def main():
 a=argparse.ArgumentParser();a.add_argument('command',choices=['validate','prepare']);a.add_argument('--network',choices=PASSES,required=True);a.add_argument('--provider',choices=sorted(PROVIDERS));a.add_argument('--dataset');a.add_argument('--profile',type=Path);a.add_argument('--out',type=Path);args=a.parse_args()
 p=json.loads((args.profile or ROOT/f'config/oracles/{args.network}.json').read_text())
 if p.get('network')!=args.network:raise SystemExit('profile does not match requested network')
 errors=validate(p)
 if errors:raise SystemExit('; '.join(errors))
 if args.command=='validate':print(json.dumps({'network':args.network,'catalog_valid':True,'deployment_ready':False,'note':'catalog validity does not confirm market feed coverage'},indent=2));return
 if not args.provider or not args.dataset:a.error('--provider and --dataset required')
 try:result=prepare(p,args.provider,args.dataset)
 except ValueError as e:raise SystemExit(str(e))
 report_path=ROOT/'docs/oracle-network-probe.json'
 if not report_path.exists():raise SystemExit('run scripts/probe_oracles.py first')
 report=json.loads(report_path.read_text())
 entry=next((r for r in report['results']if r['network']==args.network and r['provider']==args.provider and r['dataset']==args.dataset),None)
 if not entry or entry['status']!='abi_compatible' or entry.get('address')!=result['mode']['Oracle']['feed']:raise SystemExit('selected official contract ABI has not been verified')
 if report.get('network_checks',{}).get(args.network,{}).get('status')!='matched':raise SystemExit('RPC network identity has not been verified')
 text=json.dumps(result,indent=2)+'\n'
 if args.out:args.out.parent.mkdir(parents=True,exist_ok=True);args.out.write_text(text)
 else:print(text)
if __name__=='__main__':main()
