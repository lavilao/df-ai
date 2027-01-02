use super::*;

fn fixture() -> (WorldState, Sync, packets::NpcSequence, Instant) {
    let mut w = WorldState::new(Default::default(), rs2009_db::Db::open_in_memory().unwrap());
    w.terrain = None;
    w.login_player("listener", "pw").unwrap();
    let index = w.npcs.iter().find(|n| n.npc_id == 1).unwrap().index;
    w.npcs.retain(|n| n.index == index);
    let n = &mut w.npcs[0];
    n.wander_radius = 0;
    n.wander_cooldown = 200;
    n.hp = 100;
    let pos = n.position;
    w.players.get_mut("listener").unwrap().position = pos;
    let action = packets::NpcSequence {
        index,
        npc_id: 1,
        generation: 0,
        sequence: 422,
        delay: 2,
        x: pos.x,
        y: pos.y,
        plane: pos.plane,
        death: false,
    };
    let mut sync = Sync::default();
    let now = Instant::now();
    sync.snapshot_at(&w, tile(action), now, &mut Vec::new())
        .unwrap();
    (w, sync, action, now)
}
fn tile(action: packets::NpcSequence) -> Tile {
    Tile {
        x: action.x,
        y: action.y,
        plane: action.plane,
    }
}
fn seq(priority: u8, replay_mode: u8) -> SeqDef {
    SeqDef {
        frame_ids: vec![0x10001, 0x10002],
        frame_lengths: vec![2, 2],
        priority,
        replay_mode,
        replay_offset: None,
        ..Default::default()
    }
}
fn decoded(out: &[u8]) -> Vec<Vec<u8>> {
    let mut offset = 0;
    let mut frames = Vec::new();
    while offset < out.len() {
        assert_eq!(out[offset], 32);
        let len = u16::from_be_bytes([out[offset + 1], out[offset + 2]]) as usize;
        frames.push(out[offset + 3..offset + 3 + len].to_vec());
        offset += 3 + len;
    }
    frames
}
fn poison_kill(w: &mut WorldState) {
    w.npcs[0].hp = 1;
    w.npcs[0].poison_severity = 20;
    w.npcs[0].poison_ticks = 1;
    w.step_tick();
    assert!(!w.npcs[0].alive());
}
#[test]
fn actions_retain_actor_and_client_delay_across_snapshots_without_hp_inference() {
    let (mut w, mut sync, action, now) = fixture();
    let mut out = Vec::new();
    sync.event_with_definition(&w, tile(action), action, Some(seq(5, 1)), now, &mut out)
        .unwrap();
    let bytes = decoded(&out);
    assert_eq!(bytes.len(), 1);
    assert_eq!(&bytes[0][4..], &[0x10, 1, 166, 2]);
    out.clear();
    w.npcs[0].hp = 50;
    sync.snapshot_at(&w, tile(action), now + Duration::from_millis(20), &mut out)
        .unwrap();
    assert_eq!(decoded(&out), [vec![1, 0]]);
    assert_eq!(sync.playing[&action.index].delay, 1);
    assert_eq!(sync.wire.get(action.index).unwrap().generation, 0);
    assert_eq!(sync.playing[&action.index].id, 422);
    out.clear();
    sync.event(&w, tile(action), None, action, &mut out)
        .unwrap();
    assert!(out.is_empty(), "no cache-valid definition: no request");
    let clear = packets::NpcSequence {
        sequence: 65535,
        ..action
    };
    sync.event(&w, tile(action), None, clear, &mut out).unwrap();
    assert_eq!(&decoded(&out)[0][4..], &[0x10, 255, 255, 2]);
    assert!(sync.playing.is_empty());
}
#[test]
fn replay_and_priority_match_original_action_selection() {
    let (_, mut sync, action, now) = fixture();
    let actor = sync.wire.get(action.index).unwrap();
    assert!(sync.request(actor, action, Some(seq(9, 1)), now));
    sync.advance(now + Duration::from_millis(60));
    assert_eq!(sync.playing[&action.index].cycle, 1);
    let lower = packets::NpcSequence {
        sequence: 404,
        ..action
    };
    assert!(!sync.request(actor, lower, Some(seq(8, 1)), now));
    assert_eq!(sync.playing[&action.index].id, 422);
    assert!(sync.request(actor, action, Some(seq(9, 1)), now));
    assert_eq!(
        (
            sync.playing[&action.index].frame,
            sync.playing[&action.index].cycle,
            sync.playing[&action.index].delay
        ),
        (0, 0, 2)
    );
    sync.playing.get_mut(&action.index).unwrap().loops = 7;
    sync.playing.get_mut(&action.index).unwrap().cycle = 2;
    assert!(sync.request(actor, action, Some(seq(9, 2)), now));
    assert_eq!(
        (
            sync.playing[&action.index].cycle,
            sync.playing[&action.index].loops
        ),
        (2, 0)
    );
    sync.playing.get_mut(&action.index).unwrap().loops = 7;
    assert!(sync.request(actor, action, Some(seq(9, 0)), now));
    assert_eq!(sync.playing[&action.index].loops, 7);
    assert!(sync.request(
        actor,
        packets::NpcSequence {
            sequence: 65535,
            ..action
        },
        None,
        now
    ));
    assert!(sync.playing.is_empty());
}
#[test]
fn death_is_bounded_and_old_events_cannot_animate_respawn_or_reused_index() {
    let (mut w, mut sync, action, now) = fixture();
    poison_kill(&mut w);
    assert_eq!(w.npc_generation(action.index), 1);
    let death = packets::NpcSequence {
        sequence: 9055,
        death: true,
        ..action
    };
    let mut out = Vec::new();
    sync.event_with_definition(&w, tile(action), action, Some(seq(5, 1)), now, &mut out)
        .unwrap();
    assert!(
        out.is_empty(),
        "ordinary queued action on dead life is stale"
    );
    sync.event_with_definition(&w, tile(action), death, Some(seq(10, 1)), now, &mut out)
        .unwrap();
    assert_eq!(&decoded(&out)[0][4..], &[0x10, 35, 95, 2]);
    out.clear();
    sync.snapshot_at(&w, tile(action), now + Duration::from_millis(80), &mut out)
        .unwrap();
    assert_eq!(decoded(&out), [vec![1, 0]]); // delayed death still playing
    out.clear();
    sync.event_with_definition(
        &w,
        tile(action),
        death,
        Some(seq(10, 1)),
        now + Duration::from_millis(80),
        &mut out,
    )
    .unwrap();
    assert!(out.is_empty(), "duplicate death cannot restart corpse");
    sync.snapshot_at(&w, tile(action), now + Duration::from_millis(140), &mut out)
        .unwrap();
    assert_eq!(
        decoded(&out),
        [vec![1, 159, 255, 192, 16, 255, 255, 0], vec![1, 0xe0]]
    );
    out.clear();
    sync.event_with_definition(
        &w,
        tile(action),
        death,
        Some(seq(10, 1)),
        now + Duration::from_millis(140),
        &mut out,
    )
    .unwrap();
    assert!(out.is_empty(), "retired life remains retired");
    w.npcs[0].respawn_at = Some(0);
    w.step_tick();
    assert_eq!(w.npc_generation(action.index), 2);
    sync.snapshot_at(&w, tile(action), now + Duration::from_millis(160), &mut out)
        .unwrap();
    assert_eq!(sync.wire.get(action.index).unwrap().generation, 2);
    out.clear();
    sync.event_with_definition(
        &w,
        tile(action),
        death,
        Some(seq(10, 1)),
        now + Duration::from_millis(160),
        &mut out,
    )
    .unwrap();
    assert!(out.is_empty());
    let fresh = packets::NpcSequence {
        generation: 2,
        ..action
    };
    sync.event_with_definition(
        &w,
        tile(action),
        fresh,
        Some(seq(5, 1)),
        now + Duration::from_millis(160),
        &mut out,
    )
    .unwrap();
    assert!(!out.is_empty());
    out.clear();
    w.npcs[0].npc_id = 2;
    sync.event_with_definition(
        &w,
        tile(action),
        fresh,
        Some(seq(5, 1)),
        now + Duration::from_millis(180),
        &mut out,
    )
    .unwrap();
    assert!(out.is_empty(), "reused index/type mismatch");
}
#[test]
fn respawn_retires_corpse_before_same_index_addition_and_departure_rejects_actions() {
    let (mut w, mut sync, action, now) = fixture();
    poison_kill(&mut w);
    let death = packets::NpcSequence {
        sequence: 9055,
        death: true,
        ..action
    };
    sync.event_with_definition(
        &w,
        tile(action),
        death,
        Some(seq(10, 1)),
        now,
        &mut Vec::new(),
    )
    .unwrap();
    w.npcs[0].respawn_at = Some(0);
    w.step_tick();
    let mut out = Vec::new();
    sync.snapshot_at(&w, tile(action), now + Duration::from_millis(20), &mut out)
        .unwrap();
    let frames = decoded(&out);
    assert_eq!(frames.len(), 3);
    assert_eq!(&frames[0][4..], &[0x10, 255, 255, 0]);
    assert_eq!(frames[1], [1, 0xe0]);
    assert!(sync.playing.is_empty());
    out.clear();
    let far = Tile {
        x: action.x + 100,
        ..tile(action)
    };
    sync.snapshot_at(&w, far, now + Duration::from_millis(40), &mut out)
        .unwrap();
    assert!(sync.wire.get(action.index).is_none());
    out.clear();
    let fresh = packets::NpcSequence {
        generation: 2,
        ..action
    };
    sync.event_with_definition(
        &w,
        far,
        fresh,
        Some(seq(5, 1)),
        now + Duration::from_millis(40),
        &mut out,
    )
    .unwrap();
    assert!(out.is_empty());
}
#[test]
fn looping_death_is_limited_to_thirty_ticks() {
    let (mut w, mut sync, action, now) = fixture();
    poison_kill(&mut w);
    let mut looping = seq(10, 1);
    looping.replay_offset = Some(2);
    looping.max_loops = 255;
    looping.frame_lengths = vec![5000, 5000];
    sync.event_with_definition(
        &w,
        tile(action),
        packets::NpcSequence {
            death: true,
            ..action
        },
        Some(looping),
        now,
        &mut Vec::new(),
    )
    .unwrap();
    let mut out = Vec::new();
    sync.snapshot_at(&w, tile(action), now + DEATH_MAX, &mut out)
        .unwrap();
    assert_eq!(
        decoded(&out),
        [vec![1, 159, 255, 192, 16, 255, 255, 0], vec![1, 0xe0]]
    );
}

#[test]
fn actual_rt4_channel_death_event_survives_native_removal_and_snapshot() {
    let (mut w, mut sync, action, now) = fixture();
    let (tx, mut rx) = mpsc::unbounded_channel();
    w.attach_rt4("listener", tx);
    while rx.try_recv().is_ok() {}
    poison_kill(&mut w);
    let events: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    let action_slot = events
        .iter()
        .position(|f| f[0] == packets::OPCODE_NPC_SEQUENCE)
        .unwrap();
    let removal_slot = events
        .iter()
        .position(|f| f == &packets::encode_npc_remove(action.index))
        .unwrap();
    assert!(action_slot < removal_slot);
    let death = packets::NpcSequence::decode(&events[action_slot][1..]).unwrap();
    assert!(death.death);
    assert_eq!(death.generation, 0);
    let mut out = Vec::new();
    sync.event_with_definition(&w, tile(action), death, Some(seq(10, 1)), now, &mut out)
        .unwrap();
    assert_eq!(&decoded(&out)[0][4..], &[0x10, 35, 95, 0]);
    out.clear();
    sync.snapshot_at(&w, tile(action), now + Duration::from_millis(20), &mut out)
        .unwrap();
    assert_eq!(decoded(&out), [vec![1, 0]]);
}

#[test]
fn delayed_polls_keep_long_action_priority_and_movement_precedes_new_masks() {
    let (mut w, mut sync, action, now) = fixture();
    let mut long = seq(10, 1);
    long.frame_lengths = vec![5000, 5000];
    long.new_movement_mode = 1;
    sync.event_with_definition(&w, tile(action), action, Some(long), now, &mut Vec::new())
        .unwrap();
    sync.advance(now + Duration::from_secs(19));
    assert_eq!(sync.playing[&action.index].id, action.sequence);
    w.npcs[0].position.x += 1;
    let next = packets::NpcSequence {
        sequence: 404,
        x: action.x + 1,
        ..action
    };
    let mut out = Vec::new();
    let mut movement_sensitive = seq(5, 1);
    movement_sensitive.new_movement_mode = 1;
    sync.event_with_definition(
        &w,
        tile(action),
        next,
        Some(movement_sensitive),
        now + Duration::from_secs(19),
        &mut out,
    )
    .unwrap();
    assert_eq!(
        sync.playing[&action.index].id, 404,
        "move cancels old priority before mask"
    );
    assert_eq!(
        sync.playing[&action.index].delay, 2,
        "new action not cancelled by its own move"
    );
    assert!(!out.is_empty());
}

#[test]
fn queued_simultaneous_deaths_survive_snapshots_and_each_others_notifications() {
    let (mut w, mut sync, action, now) = fixture();
    let mut second = w.npcs[0].clone();
    second.index += 1;
    second.position.x += 1;
    let second_index = second.index;
    w.npcs.push(second);
    sync.snapshot_at(&w, tile(action), now, &mut Vec::new())
        .unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    w.attach_rt4("listener", tx);
    while rx.try_recv().is_ok() {}
    for npc in &mut w.npcs {
        npc.hp = 1;
        npc.poison_severity = 20;
        npc.poison_ticks = 1;
    }
    w.step_tick();
    let frames: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    let deaths: Vec<_> = frames
        .iter()
        .filter(|f| f[0] == packets::OPCODE_NPC_SEQUENCE)
        .filter_map(|f| packets::NpcSequence::decode(&f[1..]))
        .filter(|event| event.death)
        .collect();
    assert_eq!(deaths.len(), 2);
    // The fair select may choose a snapshot before either queued death.
    sync.pending_events(true);
    sync.snapshot_at(&w, tile(action), now, &mut Vec::new())
        .unwrap();
    assert!(sync.wire.get(action.index).is_some());
    assert!(sync.wire.get(second_index).is_some());
    for death in deaths {
        let hit = frames
            .iter()
            .filter(|f| f[0] == packets::OPCODE_NPC_HIT)
            .filter_map(|f| packets::NpcHit::decode(&f[1..]))
            .find(|h| h.index == death.index)
            .unwrap();
        let mut hit_out = Vec::new();
        sync.hit(&w, tile(action), hit, &mut hit_out).unwrap();
        assert!(
            !hit_out.is_empty(),
            "other actors' deaths cannot consume this hit"
        );
        let mut out = Vec::new();
        sync.event_with_definition(&w, tile(action), death, Some(seq(10, 1)), now, &mut out)
            .unwrap();
        assert!(!out.is_empty());
        assert!(sync.playing[&death.index].death);
    }
    assert_eq!(sync.playing.len(), 2);
    sync.pending_events(false);
    sync.snapshot_at(
        &w,
        tile(action),
        now + Duration::from_millis(20),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(sync.playing.len(), 2);
    // A drained queue without usable definitions cannot retain a dead actor.
    sync.playing.clear();
    sync.snapshot_at(
        &w,
        tile(action),
        now + Duration::from_millis(40),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(sync.wire.get(action.index).is_none());
    assert!(sync.wire.get(second_index).is_none());
}

fn hit_packet(action: packets::NpcSequence) -> packets::NpcHit {
    packets::NpcHit {
        index: action.index,
        npc_id: action.npc_id,
        generation: action.generation,
        serial: 1,
        x: action.x,
        y: action.y,
        plane: action.plane,
        primary: (0, 0),
        secondary: Some((5, 2)),
        health: 127,
    }
}
#[test]
fn hits_use_exact_masks_without_cache_and_reject_duplicate_and_invalid_lives() {
    let (mut w, mut sync, action, _) = fixture();
    let hit = hit_packet(action);
    let mut out = Vec::new();
    sync.hit(&w, tile(action), hit, &mut out).unwrap();
    assert_eq!(&decoded(&out)[0][4..], &[0x42, 0, 0, 1, 251, 126]);
    out.clear();
    sync.hit(&w, tile(action), hit, &mut out).unwrap();
    assert!(out.is_empty());
    for invalid in [
        packets::NpcHit {
            generation: 1,
            serial: 2,
            ..hit
        },
        packets::NpcHit {
            npc_id: 2,
            serial: 2,
            ..hit
        },
        packets::NpcHit {
            plane: 1,
            serial: 2,
            ..hit
        },
        packets::NpcHit {
            x: hit.x + 16,
            serial: 2,
            ..hit
        },
    ] {
        sync.hit(&w, tile(action), invalid, &mut out).unwrap();
        assert!(out.is_empty());
    }
    w.npcs[0].position.plane = 1;
    sync.hit(
        &w,
        tile(action),
        packets::NpcHit { serial: 2, ..hit },
        &mut out,
    )
    .unwrap();
    assert!(out.is_empty());
    w.npcs[0].position.plane = 0;
    let far = Tile {
        x: action.x + 40,
        ..tile(action)
    };
    sync.snapshot(&w, far, &mut out).unwrap();
    out.clear();
    sync.hit(
        &w,
        tile(action),
        packets::NpcHit { serial: 2, ..hit },
        &mut out,
    )
    .unwrap();
    assert!(
        out.is_empty(),
        "departed actors are never reintroduced by hits"
    );
}
#[test]
fn actual_poison_hits_precede_queued_deaths_and_survive_pending_snapshot() {
    let (mut w, mut sync, action, now) = fixture();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    w.attach_session("listener", tx);
    while rx.try_recv().is_ok() {}
    poison_kill(&mut w);
    sync.pending_events(true);
    sync.snapshot_at(&w, tile(action), now, &mut Vec::new())
        .unwrap();
    let mut seen = false;
    while let Ok(frame) = rx.try_recv() {
        let mut out = Vec::new();
        if let Some(hit) = (frame[0] == 138)
            .then(|| packets::NpcHit::decode(&frame[1..]))
            .flatten()
        {
            assert_eq!((hit.primary, hit.health, hit.generation), ((1, 2), 0, 0));
            sync.hit(&w, tile(action), hit, &mut out).unwrap();
            assert_eq!(&decoded(&out)[0][4..], &[0x40, 1, 254, 128]);
            seen = true;
        } else if frame[0] == 133 {
            let death = packets::NpcSequence::decode(&frame[1..]).unwrap();
            assert!(seen);
            sync.event_with_definition(&w, tile(action), death, Some(seq(10, 1)), now, &mut out)
                .unwrap();
            assert!(!out.is_empty());
            out.clear();
            sync.hit(&w, tile(action), hit_packet(action), &mut out)
                .unwrap();
            assert!(out.is_empty(), "death closes the hit queue for this life");
        }
    }
    assert!(seen);
    w.npcs[0].respawn_at = Some(0);
    w.step_tick();
    sync.snapshot(&w, tile(action), &mut Vec::new()).unwrap();
    let mut out = Vec::new();
    sync.hit(&w, tile(action), hit_packet(action), &mut out)
        .unwrap();
    assert!(out.is_empty());
}

#[test]
fn actual_public_attack_delivers_hit_frame_to_exact530_without_definitions() {
    let (mut w, mut sync, action, _) = fixture();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    w.attach_rt4("listener", tx);
    while rx.try_recv().is_ok() {}
    assert!(w.attack_npc("listener", action.index));
    w.step_tick();
    let frames: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    let hit = frames
        .iter()
        .filter(|f| f[0] == packets::OPCODE_NPC_HIT)
        .find_map(|f| packets::NpcHit::decode(&f[1..]))
        .unwrap();
    assert_eq!(hit.index, action.index);
    let mut out = Vec::new();
    sync.hit(&w, tile(action), hit, &mut out).unwrap();
    assert_eq!(
        &decoded(&out)[0][4..],
        &[
            0x40,
            hit.primary.0,
            0u8.wrapping_sub(hit.primary.1),
            128u8.wrapping_sub(hit.health)
        ]
    );
    assert!(
        sync.playing.is_empty(),
        "hits never need action definitions"
    );
}

#[test]
fn world_backlog_retains_dead_actor_across_snapshots_until_final_hit_and_death() {
    let (mut w, _, action, now) = fixture();
    let pos = rs2009_db::saves::Position {
        x: 3222,
        y: 3648,
        plane: 0,
    };
    assert!(crate::conditions::in_multi_combat(pos));
    w.npcs[0].position = pos;
    w.players.get_mut("listener").unwrap().position = pos;
    let action = packets::NpcSequence {
        x: pos.x,
        y: pos.y,
        ..action
    };
    let mut sync = Sync::default();
    sync.snapshot_at(&w, tile(action), now, &mut Vec::new())
        .unwrap();
    for i in 0..5 {
        let name = format!("attacker{i}");
        w.login_player(&name, "pw").unwrap();
        w.players.get_mut(&name).unwrap().position = pos;
        assert!(w.attack_npc(&name, action.index));
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    w.attach_rt4("listener", tx);
    while rx.try_recv().is_ok() {}
    w.step_tick();
    let first: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|f| f[0] == 138)
        .map(|f| packets::NpcHit::decode(&f[1..]).unwrap())
        .collect();
    assert_eq!(first.len(), 1);
    assert!(first[0].secondary.is_some());
    sync.hit(&w, tile(action), first[0], &mut Vec::new())
        .unwrap();
    for player in w.players.values_mut() {
        player.combat_target = None;
    }
    w.npcs[0].hp = 1;
    w.npcs[0].poison_severity = 20;
    w.npcs[0].poison_ticks = 1;
    w.step_tick();
    assert!(!w.npcs[0].alive());
    let rows: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(!rows
        .iter()
        .filter(|f| f[0] == 133)
        .any(|f| packets::NpcSequence::decode(&f[1..]).unwrap().death));
    // The network channel has drained. Only the world FIFO now retains this
    // observed life, including snapshots long after the previous event.
    sync.pending_events(false);
    sync.snapshot_at(
        &w,
        tile(action),
        now + Duration::from_millis(600),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(sync.wire.get(action.index).unwrap().generation, 0);
    let second = rows.iter().find(|f| f[0] == 138).unwrap();
    let second = packets::NpcHit::decode(&second[1..]).unwrap();
    let mut out = Vec::new();
    sync.hit(&w, tile(action), second, &mut out).unwrap();
    assert!(!out.is_empty());
    sync.snapshot_at(
        &w,
        tile(action),
        now + Duration::from_millis(900),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(sync.wire.get(action.index).is_some());
    // A spectator which never observed this life cannot be introduced by its
    // delayed impacts or by world-FIFO retention.
    let mut newcomer = Sync::default();
    newcomer
        .snapshot(&w, tile(action), &mut Vec::new())
        .unwrap();
    let mut out = Vec::new();
    newcomer.hit(&w, tile(action), second, &mut out).unwrap();
    assert!(out.is_empty());
    w.step_tick();
    let rows: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    let mut hit_seen = false;
    let mut death_seen = false;
    sync.pending_events(true);
    sync.snapshot(&w, tile(action), &mut Vec::new()).unwrap();
    for frame in rows {
        let mut out = Vec::new();
        if frame[0] == 138 {
            let hit = packets::NpcHit::decode(&frame[1..]).unwrap();
            assert_eq!(
                hit.secondary,
                Some((1, 2)),
                "lethal poison follows all real strikes"
            );
            sync.hit(&w, tile(action), hit, &mut out).unwrap();
            assert!(!out.is_empty());
            hit_seen = true;
            out.clear();
            sync.hit(&w, tile(action), hit, &mut out).unwrap();
            assert!(out.is_empty(), "serial dedup survives tick carryover");
        } else if frame[0] == 133 {
            let death = packets::NpcSequence::decode(&frame[1..]).unwrap();
            assert!(hit_seen && death.death);
            sync.event_with_definition(&w, tile(action), death, Some(seq(10, 1)), now, &mut out)
                .unwrap();
            assert!(!out.is_empty());
            death_seen = true;
        }
    }
    assert!(hit_seen && death_seen);
}

fn speech_event(action: packets::NpcSequence, text: &str) -> packets::NpcSpeech {
    packets::NpcSpeech {
        index: action.index,
        npc_id: action.npc_id,
        generation: action.generation,
        x: action.x,
        y: action.y,
        plane: action.plane,
        text: text.into(),
    }
}

#[test]
fn forced_chat_world_channel_delivers_original_bytes_once_and_preserves_action() {
    let (mut w, mut sync, action, now) = fixture();
    let (tx, mut rx) = mpsc::unbounded_channel();
    w.attach_rt4("listener", tx);
    while rx.try_recv().is_ok() {}
    let mut long = seq(5, 1);
    long.frame_lengths = vec![5000, 5000];
    sync.event_with_definition(&w, tile(action), action, Some(long), now, &mut Vec::new())
        .unwrap();
    assert!(w.npc_force_chat(action.index, "replaced within this tick"));
    assert!(w.npc_force_chat(action.index, "Hello there!"));
    assert!(
        rx.try_recv().is_err(),
        "registered masks wait for world preparation"
    );
    w.step_tick();
    let events: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|frame| frame[0] == packets::OPCODE_NPC_SPEECH)
        .collect();
    assert_eq!(
        events.len(),
        1,
        "last registered context wins within a tick"
    );
    let speech = packets::NpcSpeech::decode(&events[0][1..]).unwrap();
    assert_eq!(speech, speech_event(action, "Hello there!"));
    let mut out = Vec::new();
    sync.speech(&w, tile(action), &speech, &mut out).unwrap();
    let original = include_str!("../../../../rs2009-protocol/tests/fixtures/npc530-reference.hex")
        .lines()
        .find_map(|s| s.strip_prefix("speech-retained "))
        .unwrap();
    let original: Vec<_> = original
        .as_bytes()
        .chunks_exact(2)
        .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
        .collect();
    assert_eq!(decoded(&out), [original]);
    assert_eq!(sync.playing[&action.index].id, action.sequence);
    out.clear();
    sync.snapshot(&w, tile(action), &mut out).unwrap();
    assert_eq!(
        decoded(&out),
        [vec![1, 0]],
        "snapshot does not replay speech"
    );
    w.step_tick();
    assert!(!std::iter::from_fn(|| rx.try_recv().ok()).any(|f| f[0] == packets::OPCODE_NPC_SPEECH));
}

#[test]
fn forced_chat_rejects_stale_dead_morphed_departed_and_invalid_events() {
    let (mut w, mut sync, action, _) = fixture();
    let speech = speech_event(action, "Hello there!");
    for bad in [
        packets::NpcSpeech {
            generation: 9,
            ..speech.clone()
        },
        packets::NpcSpeech {
            npc_id: 2,
            ..speech.clone()
        },
        packets::NpcSpeech {
            index: 32767,
            ..speech.clone()
        },
        packets::NpcSpeech {
            plane: action.plane ^ 1,
            ..speech.clone()
        },
        packets::NpcSpeech {
            x: action.x + 16,
            ..speech.clone()
        },
        packets::NpcSpeech {
            text: "bad\nafter".into(),
            ..speech.clone()
        },
        packets::NpcSpeech {
            text: "a".repeat(81),
            ..speech.clone()
        },
    ] {
        let mut out = Vec::new();
        sync.speech(&w, tile(action), &bad, &mut out).unwrap();
        assert!(out.is_empty());
    }
    let mut out = Vec::new();
    w.npcs[0].position.x += 16;
    sync.speech(&w, tile(action), &speech, &mut out).unwrap();
    assert!(out.is_empty());
    w.npcs[0].position.x -= 16;
    poison_kill(&mut w);
    sync.speech(&w, tile(action), &speech, &mut out).unwrap();
    assert!(out.is_empty());
    w.npcs[0].hp = 100;
    w.npcs[0].respawn_at = None;
    sync.speech(&w, tile(action), &speech, &mut out).unwrap();
    assert!(out.is_empty());
    let speech = packets::NpcSpeech {
        generation: w.npc_generation(action.index),
        ..speech
    };
    w.npcs[0].npc_id = 2;
    sync.speech(&w, tile(action), &speech, &mut out).unwrap();
    assert!(out.is_empty());
    w.npcs.clear();
    sync.speech(&w, tile(action), &speech, &mut out).unwrap();
    assert!(out.is_empty());
}

#[test]
fn forced_chat_can_arrive_with_a_new_actor_and_reaches_only_nearby_rt4_sessions() {
    let (mut w, _, action, _) = fixture();
    let mut sync = Sync::default();
    let (tx, mut rx) = mpsc::unbounded_channel();
    w.attach_rt4("listener", tx.clone());
    while rx.try_recv().is_ok() {}
    for invalid in ["bad\nafter", "bad\0after", &"x".repeat(81)] {
        assert!(!w.npc_force_chat(action.index, invalid));
    }
    assert!(!w.npc_force_chat(32767, "missing"));
    for (x, plane, native, expected) in [
        (action.x + 15, action.plane, false, true),
        (action.x + 16, action.plane, false, false),
        (action.x, action.plane ^ 1, false, false),
        (action.x, action.plane, true, false),
        (action.x, action.plane, false, true),
    ] {
        if native {
            w.attach_session("listener", tx.clone());
        } else {
            w.attach_rt4("listener", tx.clone());
        }
        while rx.try_recv().is_ok() {}
        let player = w.players.get_mut("listener").unwrap();
        player.position.x = x;
        player.position.plane = plane;
        assert!(w.npc_force_chat(action.index, "Hi€"));
        w.prepare_npc_speech();
        let event = rx.try_recv().ok();
        assert_eq!(event.is_some(), expected);
        if x == action.x && expected {
            let event = event.unwrap();
            let speech = packets::NpcSpeech::decode(&event[1..]).unwrap();
            let mut out = Vec::new();
            sync.speech(&w, tile(action), &speech, &mut out).unwrap();
            let frame = decoded(&out).remove(0);
            let npcs = scene::npcs(tile(action), &[], &frame).unwrap();
            assert_eq!(npcs.len(), 1);
            assert_eq!(npcs[0].index, action.index);
            assert!(frame.ends_with(&[0x20, b'H', b'i', 0x80, 0]));
        }
    }
    assert!(w.npc_force_chat(action.index, "old life"));
    poison_kill(&mut w);
    w.prepare_npc_speech();
    assert!(!std::iter::from_fn(|| rx.try_recv().ok()).any(|f| f[0] == packets::OPCODE_NPC_SPEECH));
}

#[test]
fn forced_chat_does_not_retire_another_actors_pending_death() {
    let (mut w, mut sync, action, now) = fixture();
    let mut second = w.npcs[0].clone();
    second.index += 1;
    let index = second.index;
    w.npcs.push(second);
    sync.snapshot_at(&w, tile(action), now, &mut Vec::new())
        .unwrap();
    w.npcs[1].hp = 1;
    w.npcs[1].poison_severity = 20;
    w.npcs[1].poison_ticks = 1;
    w.step_tick();
    assert!(!w.npcs[1].alive());
    let speech = speech_event(action, "Hello there!");
    sync.speech(&w, tile(action), &speech, &mut Vec::new())
        .unwrap();
    assert_eq!(sync.wire.get(index).unwrap().generation, 0);
    let death = packets::NpcSequence {
        index,
        death: true,
        ..action
    };
    let mut out = Vec::new();
    sync.event_with_definition(&w, tile(action), death, Some(seq(10, 1)), now, &mut out)
        .unwrap();
    assert!(!out.is_empty());
    assert!(sync.playing[&index].death);
}
