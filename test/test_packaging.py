"""Packaging unit tests use synthetic binary headers, never release binaries."""
import copy
import io
import json
from pathlib import Path
import stat
import struct
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'packaging'))
import bundle


def binary_header(platform):
    data = bytearray(128)
    if platform == 'Linux-64bit':
        data[:6] = b'\x7fELF\x02\x01'
        struct.pack_into('<H', data, 18, 62)
    else:
        data[:2] = b'MZ'
        struct.pack_into('<I', data, 60, 64)
        data[64:68] = b'PE\0\0'
        struct.pack_into('<H', data, 68, 0x8664)
        struct.pack_into('<H', data, 88, 0x20b)
    return bytes(data)


class PackageTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)

    def fixture(self, platform):
        config = copy.deepcopy(bundle.CONFIG)
        spec = config['platforms'][platform]
        files = {spec['core']: binary_header(platform),
                 spec['plugin']: b'unpatched placeholder',
                 'hack/LICENSE.rst': b'DFHack license',
                 'hack/scripts/placeholder.lua': b'-- official script',
                 'dfhooks_dfhack.ini': b'loader'}
        if platform == 'Linux-64bit':
            files.update({'dfhack': b'#!/bin/sh\n', 'dfhack-run': b'ELF launcher',
                          'libdfhooks.so': b'loader'})
        else:
            files.update({'dfhooks.dll': b'loader', 'hack/lua53.dll': b'lua'})
        archive = self.root / 'official.zip'
        with zipfile.ZipFile(archive, 'w') as contents:
            for name, data in files.items():
                entry = zipfile.ZipInfo(name)
                entry.external_attr = (stat.S_IFREG | 0o755) << 16
                contents.writestr(entry, data)
        # Linux tar preserves executable modes, unlike Windows zip extraction.
        if platform == 'Linux-64bit':
            archive = self.root / 'official.tar.gz'
            with tarfile.open(archive, 'w:gz') as contents:
                for name, data in files.items():
                    entry = tarfile.TarInfo(name)
                    entry.size = len(data)
                    entry.mode = 0o755
                    contents.addfile(entry, io.BytesIO(data))
        spec['sha256'] = bundle.sha256(archive)
        stage = self.root / 'plugin'
        plugin = stage / spec['plugin']
        plugin.parent.mkdir(parents=True, exist_ok=True)
        plugin.write_bytes(binary_header(platform))
        provenance = dict(dfhack_version=config['version'], source_commit=config['source_commit'],
                          dfhack_build=config['version'] + '-0-g' + config['source_commit'][:8],
                          upstream_fix=config['upstream_fix'], platform=platform,
                          patch_sha256=bundle.sha256(bundle.ROOT / config['patch']),
                          plugin_sha256=bundle.sha256(plugin), df_ai_commit='f' * 40,
                          build_url='https://example.test/synthetic-unit-test')
        (stage / 'autolabor-build.json').write_text(json.dumps(provenance))
        return config, archive, stage

    def check_bundle(self, platform):
        config, archive, stage = self.fixture(platform)
        with patch.object(bundle, 'CONFIG', config):
            output = self.root / 'dist'
            bundle.bundle(platform, archive, stage, output)
            packages = [p for p in output.iterdir() if not p.name.endswith('.sha256')]
            self.assertEqual(len(packages), 1)
            unpacked = self.root / 'unpacked'
            unpacked.mkdir()
            bundle.extract(packages[0], unpacked)
            manifest = bundle.verify_tree(unpacked)
            self.assertGreaterEqual(len(manifest['files']), 180)
            self.assertEqual(manifest['platform'], platform)
            self.assertEqual(manifest['df_version'], config['df_version'])
            self.assertTrue(packages[0].with_name(packages[0].name + '.sha256').is_file())
            manifest_path = unpacked / 'df-ai-docs/manifest.json'
            manifest['df_version'] = '0.47.05'
            manifest_path.write_text(json.dumps(manifest))
            with self.assertRaisesRegex(ValueError, 'version does not match'):
                bundle.verify_tree(unpacked)
            manifest['df_version'] = config['df_version']
            manifest_path.write_text(json.dumps(manifest))
            if platform == 'Windows-64bit':
                # Git on Windows can check out patch files with CRLF. The
                # provenance hashes their exact bytes and content must also
                # match the source when verified from a Linux checkout.
                native_patch = unpacked / 'df-ai-docs' / Path(config['patch']).name
                text = native_patch.read_text(encoding='utf-8')
                native_patch.write_bytes(text.replace('\n', '\r\n').encode('utf-8'))
                info = unpacked / 'df-ai-docs/autolabor-build.json'
                data = json.loads(info.read_text())
                data['patch_sha256'] = bundle.sha256(native_patch)
                info.write_text(json.dumps(data))
                for path in (native_patch, info):
                    manifest['files'][path.relative_to(unpacked).as_posix()] = bundle.sha256(path)
                (unpacked / 'df-ai-docs/manifest.json').write_text(json.dumps(manifest))
                bundle.verify_tree(unpacked)
            (unpacked / 'hack/scripts/df-ai.lua').write_text('-- damaged')
            with self.assertRaisesRegex(ValueError, 'checksum mismatch'):
                bundle.verify_tree(unpacked)

    def test_linux_bundle_round_trip_and_tamper_detection(self):
        self.check_bundle('Linux-64bit')

    def test_windows_bundle_round_trip_and_tamper_detection(self):
        self.check_bundle('Windows-64bit')

    def test_reject_unverified_official_archive(self):
        config, archive, stage = self.fixture('Linux-64bit')
        with archive.open('ab') as stream:
            stream.write(b'changed')
        with patch.object(bundle, 'CONFIG', config):
            with self.assertRaisesRegex(ValueError, 'SHA256 mismatch'):
                bundle.bundle('Linux-64bit', archive, stage, self.root / 'dist')

    def test_reject_unpatched_plugin_provenance(self):
        config, archive, stage = self.fixture('Windows-64bit')
        (stage / config['platforms']['Windows-64bit']['plugin']).write_bytes(b'unpatched')
        with patch.object(bundle, 'CONFIG', config):
            with self.assertRaises(ValueError):
                bundle.bundle('Windows-64bit', archive, stage, self.root / 'dist')

    def test_reject_platform_mismatch_and_truncated_binary(self):
        plugin = self.root / 'plugin'
        plugin.write_bytes(binary_header('Windows-64bit'))
        bundle.check_binary(plugin, 'Windows-64bit')
        with self.assertRaises(ValueError):
            bundle.check_binary(plugin, 'Linux-64bit')
        plugin.write_bytes(b'MZ')
        with self.assertRaises(ValueError):
            bundle.check_binary(plugin, 'Windows-64bit')

    def test_reject_archive_path_traversal(self):
        for name in ('../escape', '/absolute', 'C:/drive', 'hack/../../escape', 'hack\\escape'):
            with self.subTest(name=name), self.assertRaises(ValueError):
                bundle.safe_path(name)
        archive = self.root / 'unsafe.zip'
        with zipfile.ZipFile(archive, 'w') as contents:
            contents.writestr('../escape', 'bad')
        with self.assertRaises(ValueError):
            bundle.extract(archive, self.root / 'extracted')
        self.assertFalse((self.root / 'escape').exists())

    def test_reject_unsafe_tar_link(self):
        archive = self.root / 'unsafe.tar'
        with tarfile.open(archive, 'w') as contents:
            entry = tarfile.TarInfo('hack/link')
            entry.type = tarfile.SYMTYPE
            entry.linkname = '../../escape'
            contents.addfile(entry)
        with self.assertRaises(ValueError):
            bundle.extract(archive, self.root / 'extracted')

    def test_no_legacy_cpp_mod_files(self):
        self.assertFalse(list(bundle.ROOT.glob('*.cpp')))
        self.assertFalse(list(bundle.ROOT.glob('*.h')))
        self.assertFalse((bundle.ROOT / 'CMakeLists.txt').exists())
        self.assertTrue((bundle.ROOT / bundle.CONFIG['patch']).is_file())


if __name__ == '__main__':
    unittest.main()
