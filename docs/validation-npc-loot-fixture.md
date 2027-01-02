# Deterministic NPC death-loot regression, January 2, 2027

The complete rescue workspace run on unchanged baseline code recorded one
failure: `world::tests::npc_death_drops_ground_items_and_frames` expected the
Man to die during 200 random melee ticks. The fixture allowed retaliation and
wandering; winning that duel and keeping the original corpse tile were not
preconditions guaranteed by the test. The original test passed all 30 subsequent
isolated diagnostic runs. Its original failure remains preserved in
`validation/rescue-2027-01-02-workspace.log.gz`; no specific observed failure
cause or reproducibility rate is claimed.

The death-loot regression now fixes the NPC position and queues an explicit
one-damage lethal Wind Strike against a one-HP actor. One real world tick
processes the existing authoritative delayed-impact/death/drop pipeline. It
checks that no bones existed before impact, the actor dies, bones exist at the
corpse tile and exactly one decoded bones spawn reaches the attached session.
It also checks that a later tick does not replay that spawn. This isolates the
death-loot contract from random duel outcomes and unrelated spawn frames. The
adjacent melee/XP/respawn test still covers the ordinary attack route. No
production combat or loot behavior changes.

The changed regression passed 30 consecutive isolated runs. A focused server
selection passed all 17 tests: `world::npc_audio`,
`world::tests::attack_npc_kills_and_grants_xp` and
`world::tests::walking_cancels_combat`. The build used the locked server library
and the rescue target/debug/bcrypt settings recorded in
[integration-2027-01-02.md](integration-2027-01-02.md). These checks do not claim
a passing full workspace rerun.

Detailed outputs are retained in `validation/loot-fixture-before-2027-01-02.log.gz`
and `validation/loot-fixture-after-2027-01-02.log.gz`.

A subsequent complete server-library run on commit `a3a6f7236d96510667e27f4aaa995a2ead042db4`
passed: **651 passed, 0 failed, 5 ignored**, in 329.92 seconds. This covers the
server library, including the revised regression; it does not rerun the other
workspace crates. The same locked rescue build settings were used. Full output:
`validation/loot-fixture-server-2027-01-02.log.gz`.
