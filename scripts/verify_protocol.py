#!/usr/bin/env python3
"""Build the nine contracts, run local suites and publish reviewable evidence."""
from pathlib import Path
import argparse, hashlib, json, os, re, subprocess, sys

ROOT = Path(__file__).resolve().parents[1]
CONTRACTS = ['collateral_vault', 'collateral_vault_factory', 'lending_vault',
             'participant_registry', 'price_adapter', 'repo_router',
             'repo_market', 'market_factory', 'maturity_controller']

def run(args, log, env):
    result = subprocess.run(args, cwd=ROOT, env=env, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    log.write_text(result.stdout)
    if result.returncode:
        print(result.stdout[-12000:], file=sys.stderr)
        raise SystemExit(result.returncode)
    return result.stdout

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--skip-build', action='store_true')
    options = ap.parse_args()
    out = ROOT / 'out/protocol-verification'
    out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env['CARGO_TARGET_DIR'] = str(ROOT / 'collateral_vault/target')
    if not options.skip_build:
        run(['bash', 'scripts/build_protocol.sh'], out / 'build.log', env)
    suites = []
    resources = {}
    for name in ['collateral_vault', 'collateral_vault_factory', 'lending_vault', 'integration_tests']:
        text = run(['cargo', 'test', '--manifest-path', f'{name}/Cargo.toml',
                    '--locked', '--offline', '--', '--nocapture'], out / f'{name}.log', env)
        matches = re.findall(r'test result: ok\. (\d+) passed; (\d+) failed', text)
        suites.append({'name': name, 'passed': sum(int(x[0]) for x in matches), 'failed': 0})
        for label, fields in re.findall(r'ALL_WASM_(\w+) InvocationResources \{ ([^}]+) \}', text):
            resources[label.lower()] = {k: int(v) for k, v in re.findall(r'(\w+): (-?\d+)', fields)}
        print(f'{name}: {suites[-1]["passed"]} passed', flush=True)
    py = run(['python3', '-m', 'unittest', 'discover', '-s', 'scripts/tests', '-v'], out / 'python.log', env)
    count = re.search(r'Ran (\d+) tests', py)
    suites.append({'name': 'Python configuration', 'passed': int(count[1]) if count else 0, 'failed': 0})
    hashes = {}
    for directory in CONTRACTS + ['repo_types', 'integration_tests', 'vendor/openzeppelin', 'vendor/pyth']:
        for path in sorted((ROOT / directory).rglob('*')):
            if path.is_file() and 'target' not in path.parts and (path.suffix == '.rs' or path.name in ['Cargo.toml','Cargo.lock']):
                hashes[str(path.relative_to(ROOT))] = hashlib.sha256(path.read_bytes()).hexdigest()
    for directory in ['config/oracles']:
        for path in sorted((ROOT / directory).glob('*.json')):
            hashes[str(path.relative_to(ROOT))] = hashlib.sha256(path.read_bytes()).hexdigest()
    hashes['rust-toolchain.toml'] = hashlib.sha256((ROOT / 'rust-toolchain.toml').read_bytes()).hexdigest()
    artifacts = []
    for name in CONTRACTS:
        p = ROOT / f'artifacts/radius_{name}.wasm'
        artifacts.append({'name': name, 'bytes': p.stat().st_size, 'sha256': hashlib.sha256(p.read_bytes()).hexdigest()})
    evidence = {'scope': 'local SDK integration, all nine WASM flow included; no network deployment or audit',
                'suites': suites, 'total_passed': sum(s['passed'] for s in suites),
                'artifacts': artifacts, 'all_wasm_resources': resources, 'source_sha256': hashes,
                'rustc': subprocess.check_output(['rustc','--version'],cwd=ROOT,text=True).strip()}
    (ROOT / 'docs/protocol-validation.json').write_text(json.dumps(evidence, ensure_ascii=False, indent=2) + '\n')
    subprocess.run([sys.executable, 'scripts/render_protocol_html.py'], cwd=ROOT, check=True)
    print(f'Total: {evidence["total_passed"]} passed; docs/protocol-implementation.ko.html generated')

if __name__ == '__main__':
    main()
