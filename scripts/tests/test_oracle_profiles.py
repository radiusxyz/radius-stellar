# 오라클 설정 변환의 로컬 회귀 테스트다. RPC 접속이나 온체인 배포를 수행하지 않는다.
import copy, importlib.util,json,unittest
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
# 검사할 스크립트를 모듈로 로드하여 validate·prepare 함수를 직접 호출한다.
spec=importlib.util.spec_from_file_location('oracle_profiles',ROOT/'scripts/oracle_profiles.py');module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
class OracleProfiles(unittest.TestCase):
 # 네트워크별 저장된 JSON 카탈로그를 읽는다.
 def load(self,net):return json.loads((ROOT/f'config/oracles/{net}.json').read_text())
 # Mainnet과 Testnet 카탈로그의 기본 형식을 검사한다.
 def test_both_catalogs_valid(self):
  for n in ['mainnet','testnet']:self.assertEqual(module.validate(self.load(n)),[])
 # 다른 네트워크의 해시가 섞인 설정을 거부하는지 검사한다.
 def test_wrong_network_hash_rejected(self):
  p=self.load('testnet');p['network_id']=self.load('mainnet')['network_id'];self.assertTrue(module.validate(p))
 # 실제 지원 증거가 없는 Repo 자산으로 생성자 설정을 만들지 못하는지 확인한다.
 def test_unconfirmed_repo_feeds_never_prepare(self):
  for n in ['mainnet','testnet']:
   with self.assertRaises(ValueError):module.prepare(self.load(n),'reflector','external')
 # 미등록 공급자 주소를 임의로 만들어 배포 준비를 통과시키지 않는지 확인한다.
 def test_dia_mainnet_has_no_invented_address(self):
  p=self.load('mainnet');self.assertEqual(p['providers']['dia']['contracts'],[])
  with self.assertRaises(ValueError):module.prepare(p,'dia','oracle')
 # 테스트용 명시적 매핑으로 생성자 변환을 확인하고 지원 확인을 철회하면 거부되는지 검사한다.
 def test_explicit_preparation_and_network_separation(self):
  p=self.load('testnet');m=p['markets']['repo_wtgxx_usdm1'];cs=p['providers']['reflector']['contracts'];m['factory']=cs[0]['address'];m['max_age_seconds']=300;m['oracle_base']={'Other':'USD'};m['oracle_decimals']=14
  for b,c,k in zip(m['bindings'],cs,['TEST_COLLATERAL','TEST_CASH']):b.update(stellar_asset=c['address'],provider='reflector',dataset='external',feed_key={'Other':k},support_confirmed=True,support_evidence_url='https://example.test/test-fixture-only')
  result=module.prepare(p,'reflector','external');self.assertEqual(result['mode']['Oracle']['network_id'],p['network_id']);self.assertEqual(result['mode']['Oracle']['feed'],cs[1]['address'])
  bad=copy.deepcopy(p);bad['markets']['repo_wtgxx_usdm1']['bindings'][0]['support_confirmed']=False
  with self.assertRaises(ValueError):module.prepare(bad,'reflector','external')
