"""Verify distributables and resolve the patched plugin against bundled DFHack."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from bundle import CONFIG, extract, verify_tree

archives = [p for p in Path(sys.argv[1]).iterdir()
            if p.name.endswith(('.zip', '.tar.gz'))]
assert archives, 'No release archives found'
for archive in archives:
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        extract(archive, root)
        manifest = verify_tree(root)
        if manifest['platform'] == 'Linux-64bit' and sys.platform == 'linux':
            plugin = root / CONFIG['platforms']['Linux-64bit']['plugin']
            environment = os.environ.copy()
            environment['LD_LIBRARY_PATH'] = str(root / 'hack')
            result = subprocess.run(['ldd', '-r', str(plugin)], env=environment,
                                    text=True, capture_output=True, check=True)
            print(result.stdout)
            if 'not found' in result.stdout or 'undefined symbol:' in result.stdout:
                raise SystemExit('Patched plugin has unresolved dependencies')
        print(f'Verified {archive.name} with {len(manifest["files"])} files')
