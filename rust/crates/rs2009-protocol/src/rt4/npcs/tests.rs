use super::*;
use crate::{
    rt4::{masks, scene},
    PacketReader,
};

fn tile() -> Tile {
    Tile {
        x: 3222,
        y: 3218,
        plane: 0,
    }
}
fn actor() -> Actor {
    Actor {
        generation: 4,
        view: NpcView {
            index: 7,
            npc_id: 1,
            x: 3220,
            y: 3221,
            plane: 0,
            hp_pct: 100,
            talkable: 0,
        },
    }
}
fn attack() -> Mask<'static> {
    Mask {
        animation: Some((422, 2)),
        ..Default::default()
    }
}
fn fixture(name: &str) -> Vec<u8> {
    let text = include_str!("../../../tests/fixtures/npc530-reference.hex");
    let hex = text
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name} ")))
        .unwrap();
    hex.as_bytes()
        .chunks_exact(2)
        .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
        .collect()
}
fn observed(actor: Actor) -> Npcs {
    let mut wire = Npcs::default();
    wire.encode(tile(), &[actor], None).unwrap();
    wire
}
#[test]
fn original_java_reference_packets_are_byte_exact() {
    let n = actor();
    let arrival = Npcs::default()
        .encode(tile(), &[n], Some((n, attack())))
        .unwrap();
    assert_eq!(arrival, [fixture("arrival")]);
    for (name, mask) in [
        ("retained", attack()),
        (
            "cancel",
            Mask {
                animation: Some((65535, 255)),
                ..Default::default()
            },
        ),
        (
            "combined",
            Mask {
                primary: Some((201, 2, 127)),
                secondary: Some((5, 1)),
                animation: Some((8754, 6)),
                speech: Some("Hi€"),
            },
        ),
    ] {
        let bytes = observed(n)
            .encode(tile(), &[n], Some((n, mask)))
            .unwrap()
            .remove(0);
        assert_eq!(bytes, fixture(name), "{name}");
        assert_eq!(scene::npcs(tile(), &[n.view], &bytes).unwrap().len(), 1);
        // One retained, stationary, masked NPC + sentinel = four byte bit header.
        let update = masks::read_npc(&mut PacketReader::new(&bytes[4..])).unwrap();
        let (id, delay) = mask.animation.unwrap();
        assert_eq!(
            update.animation,
            Some(masks::Animation {
                id: (id != 65535).then_some(id),
                delay
            })
        );
        if name == "combined" {
            assert_eq!(
                update.primary,
                Some(masks::Hit {
                    damage: 201,
                    kind: 2
                })
            );
            assert_eq!(update.secondary, Some(masks::Hit { damage: 5, kind: 1 }));
            assert_eq!(update.speech.as_deref(), Some("Hi€"));
            assert_eq!(update.health, Some(127));
        }
    }
    for (name, delta) in [("walk", 1), ("run", 2)] {
        let mut next = n;
        next.view.x += delta;
        let bytes = observed(n)
            .encode(tile(), &[next], Some((next, attack())))
            .unwrap()
            .remove(0);
        assert_eq!(bytes, fixture(name));
        assert_eq!(
            scene::npcs(tile(), &[n.view], &bytes).unwrap()[0].x,
            next.view.x
        );
    }
    assert_eq!(
        observed(n).encode(tile(), &[n], None).unwrap(),
        [fixture("unchanged")]
    );
    assert_eq!(
        observed(n).encode(tile(), &[], None).unwrap(),
        [fixture("reset"), fixture("remove")]
    );
    let many: Vec<_> = (0..255)
        .map(|index| Actor {
            view: NpcView { index, ..n.view },
            ..n
        })
        .collect();
    let mut wire = Npcs::default();
    wire.encode(tile(), &many, None).unwrap();
    assert_eq!(
        wire.encode(tile(), &many, Some((many[254], attack())))
            .unwrap(),
        [fixture("capacity")]
    );
}

#[test]
fn changed_lives_retire_java_objects_in_separate_packets_and_old_masks_are_ignored() {
    let n = actor();
    let next = Actor {
        generation: n.generation + 1,
        ..n
    };
    let frames = observed(n)
        .encode(tile(), &[next], Some((next, attack())))
        .unwrap();
    assert_eq!(
        frames,
        [fixture("reset"), fixture("remove"), fixture("replace")]
    );
    let departed = scene::npcs(tile(), &[n.view], &frames[1]).unwrap();
    assert!(departed.is_empty());
    assert_eq!(
        scene::npcs(tile(), &departed, &frames[2]).unwrap()[0].index,
        n.view.index
    );
    let frames = observed(n)
        .encode(tile(), &[next], Some((n, attack())))
        .unwrap();
    assert_eq!(frames[0], fixture("reset"));
    assert_eq!(frames[1], fixture("remove"));
    assert_eq!(frames[2], scene::npc_snapshot(tile(), &[next.view]));
    let morph = Actor {
        view: NpcView {
            npc_id: 2,
            ..n.view
        },
        ..n
    };
    assert_eq!(observed(n).encode(tile(), &[morph], None).unwrap().len(), 3);
}

#[test]
fn snapshots_do_not_replay_actions_and_lists_stay_bounded() {
    let n = actor();
    let mut wire = observed(n);
    let mut hp = n;
    hp.view.hp_pct = 50;
    assert_eq!(
        wire.encode(tile(), &[hp], None).unwrap(),
        [fixture("unchanged")]
    );
    assert_eq!(wire.get(n.view.index), Some(hp));
    let mut many: Vec<_> = (0..300)
        .map(|index| Actor {
            view: NpcView { index, ..n.view },
            ..n
        })
        .collect();
    many.insert(
        0,
        Actor {
            view: NpcView {
                index: 32767,
                ..n.view
            },
            ..n
        },
    );
    many.insert(
        0,
        Actor {
            view: NpcView { plane: 1, ..n.view },
            ..n
        },
    );
    many.insert(
        0,
        Actor {
            view: NpcView {
                npc_id: 16384,
                ..n.view
            },
            ..n
        },
    );
    let mut bounded = Npcs::default();
    bounded.encode(tile(), &many, None).unwrap();
    assert_eq!(bounded.previous.len(), 255);
    let old = bounded.previous.clone();
    for text in ["bad\0chat", "bad\nchat", &"a".repeat(81)] {
        assert!(bounded
            .encode(
                tile(),
                &[Actor { generation: 8, ..n }],
                Some((
                    n,
                    Mask {
                        speech: Some(text),
                        ..Default::default()
                    }
                ))
            )
            .is_err());
        assert_eq!(bounded.previous, old);
    }
}

#[test]
fn forced_chat_matches_independent_original_source_fixtures() {
    let n = actor();
    let maximum = "a".repeat(80);
    for (name, text) in [
        ("speech-retained", "Hello there!"),
        ("speech-empty", ""),
        ("speech-max", maximum.as_str()),
    ] {
        let bytes = observed(n)
            .encode(
                tile(),
                &[n],
                Some((
                    n,
                    Mask {
                        speech: Some(text),
                        ..Default::default()
                    },
                )),
            )
            .unwrap()
            .remove(0);
        assert_eq!(bytes, fixture(name));
        let update = masks::read_npc(&mut PacketReader::new(&bytes[4..])).unwrap();
        assert_eq!(update.speech.as_deref(), Some(text));
        assert!(update.animation.is_none());
        assert!(update.primary.is_none());
    }
    let mask = Mask {
        speech: Some("Hello there!"),
        ..Default::default()
    };
    assert_eq!(
        Npcs::default()
            .encode(tile(), &[n], Some((n, mask)))
            .unwrap(),
        [fixture("speech-arrival")]
    );
    let moved = Actor {
        view: NpcView {
            x: n.view.x + 1,
            ..n.view
        },
        ..n
    };
    assert_eq!(
        observed(n)
            .encode(tile(), &[moved], Some((moved, mask)))
            .unwrap(),
        [fixture("speech-walk")]
    );
}
