# Bounded revision-530 NPC action masks

This slice uses only text Java/Kotlin sources from 2009scape commit
88f3482b0f86f9d8e22bab6172950c664d512d33 in /tmp/rs530-source-golem:

- Server/src/main/core/game/world/update/NPCRenderer.kt: retained list, additions, sentinel, mask order.
- Server/src/main/core/game/world/update/flag/NPCFlags530.kt: Animate (0x10), PrimaryHit (0x40), SecondaryHit (0x02), ForceChat (0x20).
- Server/src/main/core/net/packet/IoBuffer.java: p1/p2, neg/sub byte transforms, putBits.
- Client reference/client/src/main/java/rt4/Protocol.java: clearAreaNPCs, loadAreaNPCs, npcCombat, animateNpc. The client's running marker bit is authoritative; the server reference renderer omits this bit in its run branch.
- Client reference/client/src/main/java/rt4/NpcList.java: method879 client-cycle action progression.

Npc530Reference.java is a minimal independent Java codec harness. Run
./tests/npc530-reference.sh from rust/ to regenerate its output in a temporary
file and compare all sixteen committed hex fixtures. Rust protocol tests compare
actual encoded packets directly with those same Java-produced fixtures. The
fixtures include retained/added action masks, delay/cancellation, both hit
transforms, forced chat ordering, walking/running, removal, replacement, and
255 retained NPCs. They are packet bytes, with no cache or media assets.

The adapter now receives authoritative native opcode-133 actions for RT4
sessions and preserves actors through snapshots. Animation IDs are validated
against the existing local cache; a missing definition cannot enter the Java
client's player. Cancellation does not require a cache. The Java client keeps
its own priority/replay/delay behavior; a shadow cursor bounds accepted death
actors to sequence completion or eighteen seconds (thirty game ticks). Changed
generations and types first receive an explicit action cancellation, followed
by removal and readdition packets. The client can preserve its Java Npc object
even across removal packets processed in the same client loop; cancellation
prevents old action priority from leaking into the new life. Departures also
receive explicit cancellation before removal, covering buffered re-entry. The Java harness
also exercises these original same-loop retention and priority rules.
Dead, retired, out-of-view, respawned and mismatched lives reject stale events.
The adapter's priority cursor uses the same original action rules as the native
client; it does not derive actions or damage from HP percentages.

Runtime NPC hits and RT4 forced-chat delivery are now connected to explicit
world events. Forced chat uses Entity.sendChat / UpdateMasks.register semantics:
the last request per actor in a world tick replaces the earlier context, and
preparation consumes it once. The internal world notification uses opcode 144;
it is sent only to RT4 sessions and is never a revision-530 wire opcode.
NPC masks still use opcode 32 with forced-chat flag 0x20 and NUL-terminated
text. The client owns its original 100-cycle overhead lifetime.

Remaining issue #105 work includes other NPC masks (facing, spot animation, type swaps, sequence layers), and any
broader issue acceptance criteria. This slice has synthetic-cache lifecycle
regressions and Java codec parity fixtures, but no graphical original-client
playthrough. It does not establish full issue #105 acceptance.

The transport uses fair Tokio selection among client input, queued events and
snapshots. A snapshot checks whether events remain queued while holding the
world read guard. Previously observed dead lives remain visible while those
notifications are pending, so a snapshot or the first of several deaths cannot
retire an actor before its own event arrives. Draining the queue retires actors
that have no valid action definition. The regression suite exercises two actual
same-tick poison deaths and a snapshot before their notifications are consumed.
The authenticated Zones::update call continues to protect private crest drops.
