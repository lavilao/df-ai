## Dwarf Fortress 53.18 / DFHack 53.18-r1

Development now takes place on `main`. The old df-ai C++ plugin and its build
system have been removed from this branch. Historical C++ releases and the
`develop` branch remain available.

## Ready to install

Requires **Dwarf Fortress 53.18, 64-bit**, supplied separately. Extract the archive
for your operating system into the game directory with the game closed. Each
archive includes **DFHack 53.18-r1**, df-ai Lua, blueprints, documentation and the
**compiled, patched autolabor plugin**. No local compilation is required.

- Linux users should download `Linux-64bit.tar.gz` and launch `./dfhack`.
- Windows users should download `Windows-64bit.zip` and launch the game.
- Run `enable df-ai` in DFHack's console. Help is available in `gui/launcher`.
- When upgrading from C++, remove `hack/plugins/df-ai.plug.so` or
  `hack/plugins/df-ai.plug.dll` before enabling Lua. Back up saves first.

## Included autolabor correction

GitHub Actions builds the dependency from pinned DFHack source for each platform.
The patch prevents invalid access when a make job has no workshop or remaining
material filters. DFHack upstream has an equivalent correction in commit
`96eedd893a149d56a3f6e5ba94b7de0300327309`, newer than the 53.18-r1 base.
The patch is rebuilt against the pinned 53.18-r1 source and official core.
See `df-ai-docs/AUTOLABOR.md` inside the package.

The packages contain SHA-256 manifests and build provenance. `SHA256SUMS`
verifies the downloaded assets. Linux receives a dynamic linking check.
Windows packages are compiled and checked on Windows CI.

## Validation and limits

Eight Lua suites, syntax checks, 167 blueprint/schema JSON files and packaging
tests run before packaging. The three-year survival report is preserved in
`test/live_logs/supervivencia-3-anos.md` in the repository. That trial used Linux
Classic 53.16, patched autolabor and a recovery after a crash. It is historical
evidence, not a three-year trial on 53.18. An equivalent prolonged Windows game
test is pending. A DFHack update can replace the patched plugin.
Use these binaries only with the pinned DF/DFHack versions.
