# Revision-530 NPC forced-chat delivery

Issue #105, January 2, 2027. Baseline 675110b already included the bounded
0x20 writer, but had no world request or RT4 session delivery path.

Text-only evidence inspected from the local upstream.git object store at
88f3482b0f86f9d8e22bab6172950c664d512d33:

* Entity.java: sendChat registers EntityFlag.ForceChat.
* UpdateMasks.kt: register replaces elements[provider.ordinal]; reset clears
  transient contexts after preparation/rendering.
* NPCFlags530.kt: ForceChat uses presence 0x20, ordinal 6, putString(context),
  after hits, animation, facing, spot animation and type swap.
* IoBuffer.java: putString writes bytes followed by zero.
* NPCRenderer.kt: both retained actors and new additions can carry masks.
* Client reference Protocol.java: npcCombat reads gjstr and sets chatLoops=100.

WorldState::npc_force_chat queues an explicit request for a live NPC. The last
valid request per actor wins within a tick. World preparation consumes requests
once, updating the source position and checking the same actor/type/generation
still exists and is alive. Only RT4 sessions within 15 tiles on the same plane
receive the internal opcode-144 notification. This value is private transport
between the world and its session adapter, not an original-client opcode.
The adapter independently checks bounds, current life and visibility before
sending opcode 32 with the original 0x20 mask. Additions may carry speech.
Requests queued before death, replacement, morph or departure cannot speak as
the new life. Speech processing retains other actors with pending death events
using the same guard as existing action and hit handlers.

The pre-existing text bound remains 80 characters without control characters;
this is a bounded implementation choice, not a newly claimed original limit.
The existing CP1252 writer remains authoritative for the client string encoding.
No content caller or quest script is invented by this infrastructure slice.
The custom native client does not yet display these overhead messages.

The independent Java harness now has five additional forced-chat fixtures:
arrival, retained, walking, empty (clear), and 80-byte text. Rust compares actual
encoded bytes with them. The existing combined fixture checks CP1252 and order
relative to both hits and animation. Server tests cover world registration,
last-context replacement, real session-channel delivery, exact Java packet
bytes, no snapshot replay, retained action state, new-actor delivery, the
15/16-tile boundary, plane/native-session exclusion, malformed text, and stale,
dead, morphed, moved or missing actors. Existing NPC lifecycle tests are also
included in focused validation.

This does not close issue #105. Facing, spot animation, type-swap masks,
additional sequence layers, broader acceptance and a graphical original-client
playthrough remain outside this slice.

## Validation

All Cargo commands ran with the shared flock, target directory, two build jobs,
no incremental compilation, no dev/test debug info, and optimized bcrypt and
blowfish settings recorded in integration-2027-01-02.md.

* cargo test --manifest-path rust/Cargo.toml --locked -p rs2009-server --lib
  rt4::npcs::tests: 16 passed, 0 failed. Includes four new forced-chat delivery
  and lifecycle tests and all twelve existing action/hit/death regressions.
* cargo test --manifest-path rust/Cargo.toml --locked -p rs2009-protocol --lib
  npc: 21 passed, 0 failed, 1 existing cache-dependent test ignored. Includes
  strict internal-notification validation and independent speech fixtures.
* bash rust/tests/npc530-reference.sh: all 16 independent Java fixtures matched.
* cargo fmt --manifest-path rust/Cargo.toml --all -- --check: passed.
* git diff --check: passed.

No full workspace run is claimed for this slice. No production content invokes
npc_force_chat yet; the production API, preparation and delivery path are in
place, and tests invoke that path through an actual RT4 session channel.
