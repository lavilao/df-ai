"""Build the pinned DFHack autolabor dependency on GitHub runners."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]


def run(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source', type=Path, required=True)
    parser.add_argument('--build', type=Path, required=True)
    parser.add_argument('--stage', type=Path, required=True)
    parser.add_argument('--platform', choices=('Linux-64bit', 'Windows-64bit'), required=True)
    args = parser.parse_args()
    config = json.loads((ROOT / 'packaging/dfhack.json').read_text())
    source, build, stage = (p.resolve() for p in (args.source, args.build, args.stage))
    if run('git', '-C', str(source), 'rev-parse', 'HEAD') != config['source_commit']:
        raise SystemExit('DFHack checkout does not match the pinned commit')
    description = run('git', '-C', str(source), 'describe', '--tags', '--abbrev=8', '--long')
    expected = config['version'] + '-0-g' + config['source_commit'][:8]
    if description != expected:
        raise SystemExit(f'DFHack release tag missing or incorrect, expected {expected}')
    patch = ROOT / 'test/live_logs/autolabor-53.16-r3.patch'
    subprocess.run(['git', 'apply', '--check', str(patch)], cwd=source, check=True)
    subprocess.run(['git', 'apply', str(patch)], cwd=source, check=True)
    subprocess.run([
        'cmake', '-S', str(source), '-B', str(build), '-G', 'Ninja',
        '-DCMAKE_BUILD_TYPE=Release', '-DDFHACK_BUILD_ARCH=64',
        '-DBUILD_DOCS=OFF', '-DBUILD_TESTS=OFF', '-DBUILD_STONESENSE=OFF',
        '-DBUILD_DFLAUNCH=OFF', '-DINSTALL_DATA_FILES=OFF', '-DINSTALL_SCRIPTS=OFF',
    ], check=True)
    subprocess.run(['cmake', '--build', str(build), '--target', 'autolabor',
                    '--config', 'Release', '--parallel', '2'], check=True)
    # Install only this plugin. CMake rewrites its Linux RPATH to $ORIGIN/.. .
    subprocess.run(['cmake', '--install', str(build / 'plugins/autolabor'),
                    '--config', 'Release', '--prefix', str(stage)], check=True)
    plugin = stage / config['platforms'][args.platform]['plugin']
    if not plugin.is_file():
        raise SystemExit(f'Missing compiled plugin {plugin}')
    provenance = {
        'dfhack_version': config['version'],
        'dfhack_build': description,
        'source_commit': config['source_commit'],
        'upstream_fix': config['upstream_fix'],
        'patch_sha256': hashlib.sha256(patch.read_bytes()).hexdigest(),
        'plugin_sha256': hashlib.sha256(plugin.read_bytes()).hexdigest(),
        'platform': args.platform,
        'df_ai_commit': run('git', '-C', str(ROOT), 'rev-parse', 'HEAD'),
        'build_url': os.environ.get('GITHUB_SERVER_URL', '') + '/'
            + os.environ.get('GITHUB_REPOSITORY', '') + '/actions/runs/'
            + os.environ.get('GITHUB_RUN_ID', ''),
    }
    (stage / 'autolabor-build.json').write_text(json.dumps(provenance, indent=2) + '\n')


if __name__ == '__main__':
    main()
