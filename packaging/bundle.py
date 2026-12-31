"""Combine verified official DFHack files, patched autolabor and df-ai Lua."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import shutil
import struct
import tarfile
import tempfile
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
CONFIG = json.loads((ROOT / 'packaging/dfhack.json').read_text())


def sha256(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def check_binary(path, platform):
    data = path.read_bytes()
    if platform == 'Linux-64bit':
        valid = (data[:6] == b'\x7fELF\x02\x01' and len(data) >= 20
                 and struct.unpack_from('<H', data, 18)[0] == 62)
    else:
        valid = False
        if data[:2] == b'MZ' and len(data) >= 64:
            offset = struct.unpack_from('<I', data, 60)[0]
            valid = (offset + 26 <= len(data)
                     and data[offset:offset+4] == b'PE\0\0'
                     and struct.unpack_from('<H', data, offset+4)[0] == 0x8664
                     and struct.unpack_from('<H', data, offset+24)[0] == 0x20b)
    if not valid:
        raise ValueError(f'Expected {platform} native binary at {path}')


def safe_path(name):
    path = PurePosixPath(name)
    if path.is_absolute() or '..' in path.parts or '\\' in name or ':' in name:
        raise ValueError(f'Unsafe archive path {name}')
    return path


def extract(archive, destination):
    if zipfile.is_zipfile(archive):
        with zipfile.ZipFile(archive) as contents:
            for entry in contents.infolist():
                safe_path(entry.filename)
                if (entry.external_attr >> 16) & 0o170000 == 0o120000:
                    raise ValueError('Unexpected symlink in Windows archive')
            contents.extractall(destination)
    else:
        with tarfile.open(archive) as contents:
            for entry in contents:
                safe_path(entry.name)
                if entry.issym() or entry.islnk():
                    safe_path(entry.linkname)
                elif not (entry.isdir() or entry.isfile()):
                    raise ValueError(f'Unsupported archive member {entry.name}')
            contents.extractall(destination, filter='data')


def verify_tree(root):
    manifest = json.loads((root / 'df-ai-docs/manifest.json').read_text())
    actual = {p.relative_to(root).as_posix() for p in root.rglob('*') if p.is_file()}
    actual.remove('df-ai-docs/manifest.json')
    if set(manifest['files']) != actual:
        raise ValueError('Package file list does not match manifest')
    if (manifest['release'] != CONFIG['release']
            or manifest['dfhack_version'] != CONFIG['version']
            or manifest['df_version'] != CONFIG['df_version']):
        raise ValueError('Package version does not match release configuration')
    for name, digest in manifest['files'].items():
        safe_path(name)
        if sha256(root / name) != digest:
            raise ValueError(f'Package checksum mismatch for {name}')
    platform = manifest['platform']
    spec = CONFIG['platforms'][platform]
    check_binary(root / spec['plugin'], platform)
    check_binary(root / spec['core'], platform)
    provenance = json.loads((root / 'df-ai-docs/autolabor-build.json').read_text())
    packaged_patch = root / 'df-ai-docs' / Path(CONFIG['patch']).name
    source_patch = ROOT / CONFIG['patch']
    if (provenance['plugin_sha256'] != sha256(root / spec['plugin'])
            or provenance['source_commit'] != CONFIG['source_commit']
            or provenance['patch_sha256'] != sha256(packaged_patch)
            or packaged_patch.read_text(encoding='utf-8') != source_patch.read_text(encoding='utf-8')
            or provenance['platform'] != platform
            or provenance['dfhack_version'] != CONFIG['version']
            or provenance['dfhack_build'] != CONFIG['version'] + '-0-g' + CONFIG['source_commit'][:8]
            or provenance['upstream_fix'] != CONFIG['upstream_fix']
            or provenance['df_ai_commit'] != manifest['df_ai_commit']):
        raise ValueError('Native plugin provenance does not match package')
    required = [spec['core'], spec['plugin'], 'hack/scripts/df-ai.lua',
                'hack/scripts/df-ai/camera.lua', 'hack/scripts/df-ai/uihelp.lua',
                'df-ai-blueprints/plans/generic01.json', 'hack/LICENSE.rst',
                'df-ai-docs/INSTALL.md', 'df-ai-docs/AUTOLABOR.md', 'dfhooks_dfhack.ini']
    required += (['dfhack', 'dfhack-run', 'libdfhooks.so'] if platform == 'Linux-64bit'
                 else ['hack/lua53.dll', 'dfhooks.dll'])
    for name in required:
        if not (root / name).is_file():
            raise ValueError(f'Missing required package file {name}')
    if platform == 'Linux-64bit':
        for name in ('dfhack', 'dfhack-run'):
            if not (root / name).stat().st_mode & 0o111:
                raise ValueError(f'Missing executable permission for {name}')
    if list((root / 'hack/plugins').glob('df-ai.plug.*')):
        raise ValueError('Obsolete C++ df-ai plugin included')
    for forbidden in ('dfhack-config', 'save', 'user', 'data'):
        if (root / forbidden).exists():
            raise ValueError(f'Package would overwrite player data in {forbidden}')
    for path in (root / 'df-ai-blueprints').rglob('*.json'):
        json.loads(path.read_text())
    return manifest


def bundle(platform, archive, stage, output):
    spec = CONFIG['platforms'][platform]
    if sha256(archive) != spec['sha256']:
        raise ValueError('Official DFHack archive SHA256 mismatch')
    provenance = json.loads((stage / 'autolabor-build.json').read_text())
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        extract(archive, root)
        shutil.copy2(stage / spec['plugin'], root / spec['plugin'])
        scripts = root / 'hack/scripts'
        shutil.copy2(ROOT / 'hack/scripts/df-ai.lua', scripts / 'df-ai.lua')
        shutil.copytree(ROOT / 'hack/scripts/df-ai', scripts / 'df-ai', dirs_exist_ok=True)
        for source, target in [('plans', 'plans'), ('rooms/templates', 'templates'),
                               ('rooms/instances', 'instances')]:
            shutil.copytree(ROOT / source, root / 'df-ai-blueprints' / target)
        docs = root / 'df-ai-docs'
        docs.mkdir()
        for name in ('README.md', 'INSTALL.md', 'LICENSE', 'CHANGELOG.md'):
            shutil.copy2(ROOT / name, docs / name)
        for name in ('README.md', 'INSTALL.md'):
            path = docs / name
            text = path.read_text(encoding='utf-8')
            text = text.replace('(docs/AUTOLABOR.md)', '(AUTOLABOR.md)')
            text = text.replace('(test/live_logs/supervivencia-3-anos.md)',
                '(https://github.com/lavilao/df-ai/blob/main/test/live_logs/supervivencia-3-anos.md)')
            path.write_text(text, encoding='utf-8')
        shutil.copy2(ROOT / 'docs/AUTOLABOR.md', docs / 'AUTOLABOR.md')
        shutil.copy2(ROOT / CONFIG['patch'], docs)
        shutil.copy2(stage / 'autolabor-build.json', docs)
        files = {p.relative_to(root).as_posix(): sha256(p)
                 for p in sorted(root.rglob('*')) if p.is_file()}
        manifest = {'release': CONFIG['release'], 'platform': platform,
                    'dfhack_version': CONFIG['version'], 'df_version': CONFIG['df_version'],
                    'official_archive_sha256': spec['sha256'],
                    'df_ai_commit': provenance['df_ai_commit'], 'files': files}
        (docs / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
        verify_tree(root)
        name = f"df-ai-{CONFIG['release']}-{platform}"
        if platform == 'Linux-64bit':
            result = output / (name + '.tar.gz')
            with tarfile.open(result, 'w:gz') as packed:
                for path in sorted(root.iterdir()):
                    packed.add(path, arcname=path.name)
        else:
            result = output / (name + '.zip')
            with zipfile.ZipFile(result, 'w', zipfile.ZIP_DEFLATED) as packed:
                for path in sorted(root.rglob('*')):
                    if path.is_file():
                        packed.write(path, path.relative_to(root))
        # Verify the actual distributable after a complete extraction.
        with tempfile.TemporaryDirectory() as unpacked:
            extract(result, Path(unpacked))
            verify_tree(Path(unpacked))
        (output / (result.name + '.sha256')).write_text(f'{sha256(result)}  {result.name}\n')
        print(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--platform', choices=CONFIG['platforms'], required=True)
    parser.add_argument('--stage', type=Path, required=True)
    parser.add_argument('--output', type=Path, default=Path('dist'))
    parser.add_argument('--archive', type=Path)
    args = parser.parse_args()
    archive = args.archive
    if archive is None:
        Path('build/downloads').mkdir(parents=True, exist_ok=True)
        archive = Path('build/downloads') / CONFIG['platforms'][args.platform]['archive']
        url = f"https://github.com/DFHack/dfhack/releases/download/{CONFIG['version']}/{archive.name}"
        urllib.request.urlretrieve(url, archive)
    bundle(args.platform, archive, args.stage, args.output)


if __name__ == '__main__':
    main()
