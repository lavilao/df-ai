# df-ai

Watch Dwarf Fortress play itself. df-ai automates fortress planning, construction,
production, population management, trade and embark through DFHack's Lua API.

**Lua is the main version of the project.** Development takes place on `main`,
targeting **Dwarf Fortress 53.18 and DFHack 53.18-r1**.

## Install

Download a complete package from [Releases](https://github.com/lavilao/df-ai/releases/latest).
Choose Linux or Windows, 64-bit, and extract its contents into your Dwarf Fortress
53.18 directory with the game closed. The package includes DFHack, Lua scripts,
blueprints and the compiled autolabor correction. The game is supplied separately.
No local compilation is required.

Launch `./dfhack` on Linux or start the game on Windows. Open the DFHack console
and run the following command.

```text
enable df-ai
```

See [installation and upgrade instructions](INSTALL.md), including removal of an
old `df-ai.plug.so` or `df-ai.plug.dll` when upgrading from C++. Back up saves first.

## Controls and help

- `df-ai status` shows the current state.
- `df-ai enable camera` and `df-ai disable camera` control camera following.
- `disable df-ai` stops the bot.
- Search for `df-ai` in `gui/launcher` to read in-game help.

Settings are saved in `dfhack-config/df-ai.json`. Existing fortress plans retain
their saved layout. New fortresses use the blueprints in `df-ai-blueprints/`.

## Included autolabor patch

The packages include a native DFHack correction for a crash reproduced during
the survival trial. GitHub Actions compiles the plugin for each supported
platform from pinned source. Read the [patch note](docs/AUTOLABOR.md) for provenance,
the equivalent upstream fix, compatibility and update precautions.

## Development and tests

The mod lives in `hack/scripts/df-ai.lua` and `hack/scripts/df-ai/`. Plans, room
templates and schemas remain in `plans/`, `rooms/` and `schemas/`.

With Lua 5.3 and Python 3.12 installed, run these regression checks.

```sh
python3 packaging/validate.py
python3 -m unittest discover -s test -p 'test_packaging.py' -v
```

GitHub Actions also compiles the patched dependency, assembles complete packages
and checks their contents and hashes. A version tag publishes the verified assets.

The [three-year survival report](test/live_logs/supervivencia-3-anos.md) records
the historical DF 53.16 Linux Classic run and its recovery limitations; it does
not establish prolonged survival on 53.18. Windows packages are
compiled and checked in CI. An equivalent prolonged Windows game test is pending.

## Historical versions

The former C++ mod is preserved in Git history, the `develop` branch and previous
releases. Its source, build system and bundled headers have been removed from
`main`. Historical comparisons remain in `test/live_logs/`.

## License

df-ai uses the [zlib license](LICENSE). Bundled DFHack files retain their original
licenses in `hack/`.
