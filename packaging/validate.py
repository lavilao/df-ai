"""Run the portable Lua and data regression checks used by CI."""
import json
from pathlib import Path
import shutil
import subprocess

root = Path(__file__).resolve().parents[1]
lua = shutil.which('lua5.3') or shutil.which('lua')
luac = shutil.which('luac5.3') or shutil.which('luac')
assert lua and luac, 'Lua 5.3 and luac 5.3 are required for development tests'
for path in sorted((root / 'hack/scripts').rglob('*.lua')):
    subprocess.run([luac, '-p', str(path)], check=True)
for name in ('ci_smoke', 'unit_fixes', 'test_room_dig', 'test_blueprint_engine',
             'test_parity_r310', 'test_qol_r311', 'test_live_resources', 'test_perf_bigmap'):
    subprocess.run([lua, f'test/{name}.lua'], cwd=root, check=True)
files = [p for folder in ('plans', 'rooms', 'schemas') for p in (root / folder).rglob('*.json')]
for path in files:
    json.loads(path.read_text())
print(f'{len(files)} JSON files validated')
