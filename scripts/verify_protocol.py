#!/usr/bin/env python3
"""13종 컨트랙트를 빌드하고 로컬 테스트 결과를 JSON·HTML 보고서로 남긴다.

실행: make protocol-test 또는 python3 scripts/verify_protocol.py
기존 WASM 재사용: python3 scripts/verify_protocol.py --skip-build

이 파일은 검증 작업을 순서대로 실행하는 진입점이다. 실제 예치·개시·상환·
청산 등의 호출과 검증 조건은 각 Rust 테스트에 정의되어 있다.
공개 Testnet/Mainnet 배포나 실제 지갑 서명 검증, 외부 감사를 수행하지 않는다.
"""
from pathlib import Path
import argparse, hashlib, json, os, re, subprocess, sys

# 실행한 터미널의 현재 위치와 관계없이 이 파일의 상위 저장소를 기준으로 작업한다.
ROOT = Path(__file__).resolve().parents[1]
# 빌드 결과와 해시를 보고서에 기록할 13종 컨트랙트 목록이다.
CONTRACTS = ['nav_oracle', 'price_feed_adapter', 'market_registry', 'protocol_config', 'collateral_vault', 'collateral_vault_factory', 'lending_vault',
             'permission_adapter', 'participant_registry', 'fixed_price_adapter', 'repo_router',
             'repo_market', 'market_factory']
# 모든 기본 계약과 공통 계산·별도 가격 어댑터·통합 크레이트를 빠짐없이 실행한다.
TEST_SUITES = ['nav_oracle', 'price_feed_adapter', 'market_registry', 'protocol_config', 'repo_types', 'collateral_vault', 'collateral_vault_factory',
               'lending_vault', 'permission_adapter', 'participant_registry', 'fixed_price_adapter',
               'price_adapter', 'repo_router', 'repo_market', 'market_factory',
               'integration_tests']
# Where each suite's crate lives in the workspace.
SUITE_DIRS = {name: f'contracts/{name}' for name in CONTRACTS} | {
    'repo_types': 'crates/repo_types', 'price_adapter': 'mocks/legacy_price_adapter', 'integration_tests': 'tests/integration'}

def run(args, log, env):
    """명령을 실행하고 전체 로그를 저장한다. 실패하면 검증을 즉시 중단한다."""
    # 표준 출력과 오류 출력을 합쳐 수집한다. 명령 종료 후 로그 파일에 쓰므로
    # 실행 중의 출력이 터미널에 실시간으로 표시되는 방식은 아니다.
    result = subprocess.run(args, cwd=ROOT, env=env, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    log.write_text(result.stdout)
    if result.returncode:
        # 실패 로그의 마지막 12,000문자를 보여 주고 원래 종료 코드를 전달한다.
        # 이 경우 아래의 새 JSON·HTML 보고서 생성 단계까지 진행하지 않는다.
        print(result.stdout[-12000:], file=sys.stderr)
        raise SystemExit(result.returncode)
    return result.stdout

def main():
    # 1. 실행 옵션과 로그 디렉터리 준비
    ap = argparse.ArgumentParser()
    ap.add_argument('--skip-build', action='store_true')
    options = ap.parse_args()
    out = ROOT / 'out/protocol-verification'
    out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    # Rust 테스트들이 같은 빌드 캐시를 사용하도록 출력 경로를 통일한다.
    # WASM 빌드 스크립트는 내부에서 별도의 target/protocol 경로를 설정한다.
    env['CARGO_TARGET_DIR'] = str(ROOT / 'target')
    if not options.skip_build:
        # 2. 13종 컨트랙트를 WASM으로 빌드하여 artifacts/에 저장한다.
        # --skip-build는 기존 WASM을 재사용하므로 소스 변경 후에는 생략하지 않는다.
        run(['bash', 'scripts/build_protocol.sh'], out / 'build.log', env)
    suites = []
    resources = {}
    # 3. 계약별 단위·Mock 호출 검사 → 실제 계약/WASM 통합 검증 순서로 실행한다.
    # 통합 묶음은 알려진 결함 재현도 포함하므로 통과 수와 설계 적합성을 구분한다.
    for name in TEST_SUITES:
        # --locked: Cargo.lock 변경 금지 / --offline: 네트워크 없이 캐시 사용
        # --nocapture: 테스트의 출력도 로그에 포함하여 자원 측정값을 수집
        text = run(['cargo', 'test', '--manifest-path', f'{SUITE_DIRS[name]}/Cargo.toml',
                    '--locked', '--offline', '--', '--nocapture'], out / f'{name}.log', env)
        # 단위 테스트·문서 테스트 등의 결과 줄에서 통과 개수를 합산한다.
        # 실패한 명령은 run()에서 중단되므로 여기까지 온 묶음의 failed는 0이다.
        # 테스트 모듈 연결 누락이나 출력 파싱 실패를 조용히 성공으로 처리하지 않는다.
        matches = re.findall(r'test result: ok\. (\d+) passed; (\d+) failed', text)
        passed = sum(int(x[0]) for x in matches)
        if passed == 0:
            raise SystemExit(f'{name}: 실행된 테스트가 없습니다. #[cfg(test)] mod test 연결과 테스트 결과를 확인하세요.')
        suites.append({'name': name, 'passed': passed, 'failed': 0})
        # 전체 WASM 테스트가 출력한 OPEN·REPAY 등의 동작별
        # CPU 명령어, 메모리, 원장 읽기·쓰기 등의 수치를 추출한다.
        # SDK 로컬 측정값이며 실제 네트워크 수수료나 현재 한도를 조회하지 않는다.
        for label, fields in re.findall(r'ALL_WASM_(\w+) InvocationResources \{ ([^}]+) \}', text):
            resources[label.lower()] = {k: int(v) for k, v in re.findall(r'(\w+): (-?\d+)', fields)}
        print(f'{name}: {suites[-1]["passed"]} passed', flush=True)
    # 4. scripts/tests의 Python 설정 테스트를 찾아 실행하고 개수를 집계한다.
    # 주로 오라클 설정 검증이며, 이 단계 자체가 실시간 가격 지원을 증명하지는 않는다.
    py = run(['python3', '-m', 'unittest', 'discover', '-s', 'scripts/tests', '-v'], out / 'python.log', env)
    count = re.search(r'Ran (\d+) tests', py)
    suites.append({'name': 'Python configuration', 'passed': int(count[1]) if count else 0, 'failed': 0})
    # Keeper는 RPC/CLI 대역으로 복원·연장·실패 보고를 검증한다. 네트워크 실행은 아니다.
    keeper = run(['node', '--test', '--test-reporter=tap', 'scripts/storage_keeper.test.mjs'], out / 'storage-keeper.log', env)
    count = re.search(r'# pass (\d+)', keeper)
    if not count or int(count[1]) == 0:
        raise SystemExit('Storage Keeper: 실행된 테스트 결과가 없습니다.')
    suites.append({'name': 'Storage Keeper (mock RPC/CLI)', 'passed': int(count[1]), 'failed': 0})
    # 5. 이번 검증에 대응하는 소스·의존성·설정 파일의 SHA-256을 기록한다.
    # 해시는 파일 내용의 식별값으로, 나중에 파일 변경 여부를 비교할 수 있다.
    # 기존 기준 해시와 비교해 합격 여부를 판정하는 과정은 아니다.
    hashes = {}
    for directory in list(SUITE_DIRS.values()) + ['vendor/openzeppelin', 'vendor/pyth']:
        for path in sorted((ROOT / directory).rglob('*')):
            # 빌드 캐시는 제외하고 Rust 소스와 Cargo 설정·잠금 파일만 수집한다.
            if path.is_file() and 'target' not in path.parts and (path.suffix == '.rs' or path.name in ['Cargo.toml','Cargo.lock']):
                hashes[str(path.relative_to(ROOT))] = hashlib.sha256(path.read_bytes()).hexdigest()
    # 오라클 JSON 설정과 고정 Rust 툴체인 설정도 식별 대상에 포함한다.
    for directory in ['config/oracles']:
        for path in sorted((ROOT / directory).glob('*.json')):
            hashes[str(path.relative_to(ROOT))] = hashlib.sha256(path.read_bytes()).hexdigest()
    hashes['rust-toolchain.toml'] = hashlib.sha256((ROOT / 'rust-toolchain.toml').read_bytes()).hexdigest()
    # 6. 12개 WASM 산출물의 파일 크기(바이트)와 SHA-256을 기록한다.
    artifacts = []
    for name in CONTRACTS:
        p = ROOT / f'artifacts/radius_{name}.wasm'
        artifacts.append({'name': name, 'bytes': p.stat().st_size, 'sha256': hashlib.sha256(p.read_bytes()).hexdigest()})
    # 7. 검증 범위, 통과 수, 산출물·소스 해시, 자원 측정값,
    # 실제 사용한 rustc 버전을 하나의 증빙 데이터로 묶는다.
    evidence = {'scope': 'local SDK integration, thirteen protocol WASMs with mocked authorization and price feed; no network deployment or audit',
                'suites': suites, 'total_passed': sum(s['passed'] for s in suites),
                'artifacts': artifacts, 'all_wasm_resources': resources, 'source_sha256': hashes,
                'rustc': subprocess.check_output(['rustc','--version'],cwd=ROOT,text=True).strip()}
    # 8. 기계가 읽을 JSON을 저장하고, 렌더러로 사람이 볼 HTML을 생성한다.
    # 같은 경로의 이전 보고서를 덮어쓴다. 앞 단계가 실패하면 이전 보고서가
    # 남을 수 있으므로 보고서 존재만으로 이번 실행 성공을 판단하지 않는다.
    (ROOT / 'out/protocol-verification/protocol-validation.json').write_text(json.dumps(evidence, ensure_ascii=False, indent=2) + '\n')
    subprocess.run([sys.executable, 'scripts/render_protocol_html.py'], cwd=ROOT, check=True)
    print(f'Total: {evidence["total_passed"]} passed; docs/protocol-implementation.ko.html generated')

if __name__ == '__main__':
    # 다른 모듈에서 import할 때는 실행하지 않고, 직접 실행할 때만 시작한다.
    main()
