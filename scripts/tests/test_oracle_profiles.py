import copy, importlib.util,json,unittest
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('oracle_profiles',ROOT/'scripts/oracle_profiles.py');module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
class OracleProfiles(unittest.TestCase):
 def load(self,net):return json.loads((ROOT/f'config/oracles/{net}.json').read_text())
 def test_both_catalogs_valid(self):
  for n in ['mainnet','testnet']:self.assertEqual(module.validate(self.load(n)),[])
 def test_wrong_network_hash_rejected(self):
  p=self.load('testnet');p['network_id']=self.load('mainnet')['network_id'];self.assertTrue(module.validate(p))
 def test_unconfirmed_repo_feeds_never_prepare(self):
  for n in ['mainnet','testnet']:
   with self.assertRaises(ValueError):module.prepare(self.load(n),'reflector','external')
 def test_dia_mainnet_has_no_invented_address(self):
  p=self.load('mainnet');self.assertEqual(p['providers']['dia']['contracts'],[])
  with self.assertRaises(ValueError):module.prepare(p,'dia','oracle')
 def test_explicit_preparation_and_network_separation(self):
  p=self.load('testnet');m=p['markets']['repo_wtgxx_usdm1'];cs=p['providers']['reflector']['contracts'];m['factory']=cs[0]['address'];m['max_age_seconds']=300;m['oracle_base']={'Other':'USD'};m['oracle_decimals']=14
  for b,c,k in zip(m['bindings'],cs,['TEST_COLLATERAL','TEST_CASH']):b.update(stellar_asset=c['address'],provider='reflector',dataset='external',feed_key={'Other':k},support_confirmed=True,support_evidence_url='https://example.test/test-fixture-only')
  result=module.prepare(p,'reflector','external');self.assertEqual(result['mode']['Oracle']['network_id'],p['network_id']);self.assertEqual(result['mode']['Oracle']['feed'],cs[1]['address'])
  bad=copy.deepcopy(p);bad['markets']['repo_wtgxx_usdm1']['bindings'][0]['support_confirmed']=False
  with self.assertRaises(ValueError):module.prepare(bad,'reflector','external')
