//! Native NPC action -> exact-530 NPC masks. The original client owns action
//! playback; this shadow cursor only bounds corpses and checks death acceptance.
use super::*;
use rs2009_protocol::{
    model::SeqDef,
    rt4::npcs::{Actor, Mask, Npcs},
};
use std::{collections::BTreeMap, time::Instant};

const DEATH_MAX: Duration = Duration::from_secs(18); // original maximum: 30 game ticks

struct Playing {
    actor: Actor,
    id: u16,
    sequence: SeqDef,
    frame: usize,
    cycle: u32,
    loops: u32,
    delay: u8,
    death: bool,
    death_until: Instant,
    updated: Instant,
    partial: Duration,
}
impl Playing {
    fn advance(&mut self, now: Instant) -> bool {
        if self.death && now >= self.death_until {
            return false;
        }
        self.partial += now.saturating_duration_since(self.updated);
        self.updated = now;
        let mut cycles = self.partial.as_millis() / 20;
        self.partial = Duration::from_nanos((self.partial.as_nanos() % 20_000_000) as u64);
        let delayed = cycles.min(u128::from(self.delay));
        self.delay -= delayed as u8;
        cycles -= delayed;
        // Jump to frame boundaries rather than iterating every elapsed cycle.
        // Ordinary long sequences retain their priority after a delayed poll.
        while cycles > 0 {
            let length = self
                .sequence
                .frame_lengths
                .get(self.frame)
                .copied()
                .unwrap_or(0);
            let until_next = u128::from(length.saturating_sub(self.cycle)) + 1;
            if cycles < until_next {
                self.cycle += cycles as u32;
                break;
            }
            cycles -= until_next;
            self.cycle = 1;
            self.frame += 1;
            if self.frame >= self.sequence.frame_ids.len() {
                self.loops += 1;
                let next = self
                    .sequence
                    .replay_offset
                    .and_then(|n| self.frame.checked_sub(n as usize));
                if self.loops >= u32::from(self.sequence.max_loops)
                    || !next.is_some_and(|n| n < self.sequence.frame_ids.len())
                {
                    return false;
                }
                self.frame = next.unwrap();
            }
        }
        true
    }
}

#[derive(Default)]
pub(super) struct Sync {
    wire: Npcs,
    playing: BTreeMap<u16, Playing>,
    deaths: BTreeMap<u16, u64>,
    hits: BTreeMap<u16, (u64, u64)>,
    pending_events: bool,
}
impl Sync {
    fn advance(&mut self, now: Instant) {
        self.playing.retain(|_, p| p.advance(now));
    }

    fn prune_unseen(&mut self) {
        self.playing.retain(|index, p| {
            self.wire.get(*index).is_some_and(|n| {
                n.generation == p.actor.generation && n.view.npc_id == p.actor.view.npc_id
            })
        });
    }

    fn actors(
        &mut self,
        w: &WorldState,
        tile: Tile,
        now: Instant,
        pending_events: bool,
    ) -> Result<Vec<Actor>, NetError> {
        self.advance(now);
        self.deaths.retain(|index, generation| {
            generation.checked_add(1) == Some(w.npc_generation(*index))
        });
        let position = rs2009_db::saves::Position {
            x: tile.x,
            y: tile.y,
            plane: tile.plane,
        };
        let mut actors: Vec<_> = packets::decode_npc_list(&w.npc_list_frame_for(position)[1..])
            .map_err(rt4::invalid)?
            .into_iter()
            .map(|view| Actor {
                generation: w.npc_generation(view.index),
                view,
            })
            .collect();
        // A world tick can kill several observed actors before this session
        // consumes their notifications. Preserve those lives while its queue
        // is pending so the first death cannot remove the later ones.
        {
            for actor in self.wire.iter() {
                if (pending_events
                    || w.npc_impacts_pending(actor.view.index, actor.view.npc_id, actor.generation))
                    && self.deaths.get(&actor.view.index) != Some(&actor.generation)
                    && actor.generation.checked_add(1) == Some(w.npc_generation(actor.view.index))
                    && w.npcs.iter().any(|n| {
                        n.index == actor.view.index && n.npc_id == actor.view.npc_id && !n.alive()
                    })
                {
                    actors.push(actor);
                }
            }
        }
        self.playing.retain(|index, action| {
            if action.death {
                // A dead record's generation has advanced once. Reused indices,
                // morphs, respawns, departures and new lives retire this corpse.
                if !w.npcs.iter().any(|n| {
                    n.index == *index
                        && n.npc_id == action.actor.view.npc_id
                        && !n.alive()
                        && action.actor.generation.checked_add(1) == Some(w.npc_generation(*index))
                }) || action.actor.view.plane != tile.plane
                    || action.actor.view.x.abs_diff(tile.x) > 15
                    || action.actor.view.y.abs_diff(tile.y) > 15
                {
                    return false;
                }
                actors.push(action.actor);
                true
            } else {
                let Some(actor) = actors.iter().find(|n| {
                    n.view.index == *index
                        && n.generation == action.actor.generation
                        && n.view.npc_id == action.actor.view.npc_id
                }) else {
                    return false;
                };
                if actor.view.plane != tile.plane
                    || actor.view.x.abs_diff(tile.x) > 15
                    || actor.view.y.abs_diff(tile.y) > 15
                {
                    return false;
                }
                if (actor.view.x, actor.view.y, actor.view.plane)
                    != (
                        action.actor.view.x,
                        action.actor.view.y,
                        action.actor.view.plane,
                    )
                    && action.sequence.new_movement_mode == 1
                {
                    return false;
                }
                action.actor = *actor;
                true
            }
        });
        Ok(actors)
    }

    pub(super) fn snapshot(
        &mut self,
        w: &WorldState,
        tile: Tile,
        out: &mut Vec<u8>,
    ) -> Result<(), NetError> {
        self.snapshot_at(w, tile, Instant::now(), out)
    }

    pub(super) fn pending_events(&mut self, pending: bool) {
        self.pending_events = pending;
    }

    fn snapshot_at(
        &mut self,
        w: &WorldState,
        tile: Tile,
        now: Instant,
        out: &mut Vec<u8>,
    ) -> Result<(), NetError> {
        let actors = self.actors(w, tile, now, self.pending_events)?;
        for frame in self.wire.encode(tile, &actors, None)? {
            send(out, 32, &frame)?;
        }
        self.prune_unseen();
        Ok(())
    }

    pub(super) fn hit(
        &mut self,
        w: &WorldState,
        tile: Tile,
        hit: packets::NpcHit,
        out: &mut Vec<u8>,
    ) -> Result<(), NetError> {
        let Some(actor) = self.wire.get(hit.index) else {
            return Ok(());
        };
        let Some(npc) = w
            .npcs
            .iter()
            .find(|n| n.index == hit.index && n.npc_id == hit.npc_id)
        else {
            return Ok(());
        };
        let generation = w.npc_generation(hit.index);
        if actor.generation != hit.generation
            || actor.view.npc_id != hit.npc_id
            || actor.view.plane != tile.plane
            || hit.plane != tile.plane
            || npc.position.plane != tile.plane
            || hit.x.abs_diff(tile.x) > 15
            || hit.y.abs_diff(tile.y) > 15
            || npc.position.x.abs_diff(tile.x) > 15
            || npc.position.y.abs_diff(tile.y) > 15
            || self.deaths.get(&hit.index) == Some(&hit.generation)
            || self
                .hits
                .get(&hit.index)
                .is_some_and(|&(life, serial)| life == hit.generation && serial >= hit.serial)
            || if npc.alive() {
                generation != hit.generation
            } else {
                hit.generation.checked_add(1) != Some(generation)
            }
        {
            return Ok(());
        }
        let actors = self.actors(w, tile, Instant::now(), true)?;
        for frame in self.wire.encode(
            tile,
            &actors,
            Some((
                actor,
                Mask {
                    primary: Some((hit.primary.0, hit.primary.1, hit.health)),
                    secondary: hit.secondary,
                    ..Default::default()
                },
            )),
        )? {
            send(out, 32, &frame)?;
        }
        self.hits.insert(hit.index, (hit.generation, hit.serial));
        self.prune_unseen();
        Ok(())
    }

    pub(super) fn speech(
        &mut self,
        w: &WorldState,
        tile: Tile,
        speech: &packets::NpcSpeech,
        out: &mut Vec<u8>,
    ) -> Result<(), NetError> {
        if !speech.valid()
            || speech.plane != tile.plane
            || speech.x.abs_diff(tile.x) > 15
            || speech.y.abs_diff(tile.y) > 15
            || w.npc_generation(speech.index) != speech.generation
            || !w.npcs.iter().any(|n| {
                n.index == speech.index
                    && n.npc_id == speech.npc_id
                    && n.alive()
                    && n.position.plane == tile.plane
                    && n.position.x.abs_diff(tile.x) <= 15
                    && n.position.y.abs_diff(tile.y) <= 15
            })
        {
            return Ok(());
        }
        // Other actors' death notifications may still be queued behind speech.
        let actors = self.actors(w, tile, Instant::now(), true)?;
        let Some(&actor) = actors.iter().find(|n| {
            n.view.index == speech.index
                && n.view.npc_id == speech.npc_id
                && n.generation == speech.generation
        }) else {
            return Ok(());
        };
        for frame in self.wire.encode(
            tile,
            &actors,
            Some((
                actor,
                Mask {
                    speech: Some(&speech.text),
                    ..Default::default()
                },
            )),
        )? {
            send(out, 32, &frame)?;
        }
        self.prune_unseen();
        Ok(())
    }

    pub(super) fn event(
        &mut self,
        w: &WorldState,
        tile: Tile,
        cache: Option<&DiskCache>,
        action: packets::NpcSequence,
        out: &mut Vec<u8>,
    ) -> Result<(), NetError> {
        // Missing or malformed definitions must not enter the reference client's
        // action player. The cancellation sentinel always works without a cache.
        let definition = if action.sequence == u16::MAX {
            None
        } else {
            let Some(definition) = cache
                .and_then(|c| c.seq_def(action.sequence).ok().flatten())
                .filter(|s| !s.frame_ids.is_empty())
            else {
                return Ok(());
            };
            Some(definition)
        };
        self.event_with_definition(w, tile, action, definition, Instant::now(), out)
    }

    fn event_with_definition(
        &mut self,
        w: &WorldState,
        tile: Tile,
        action: packets::NpcSequence,
        definition: Option<SeqDef>,
        now: Instant,
        out: &mut Vec<u8>,
    ) -> Result<(), NetError> {
        let Some(actor) = self.wire.get(action.index) else {
            return Ok(());
        };
        if actor.view.npc_id != action.npc_id
            || actor.generation != action.generation
            || tile.plane != action.plane
            || action.x.abs_diff(tile.x) > 15
            || action.y.abs_diff(tile.y) > 15
        {
            return Ok(());
        }
        let Some(npc) = w
            .npcs
            .iter()
            .find(|n| n.index == action.index && n.npc_id == action.npc_id)
        else {
            return Ok(());
        };
        let generation = w.npc_generation(action.index);
        if action.death {
            if npc.alive()
                || action.generation.checked_add(1) != Some(generation)
                || self.deaths.get(&action.index) == Some(&action.generation)
            {
                return Ok(());
            }
        } else if !npc.alive() || generation != action.generation {
            return Ok(());
        }
        self.advance(now);
        if self.playing.get(&action.index).is_some_and(|p| p.death) {
            return Ok(());
        }
        // A movement is applied before its mask in Java. Reconcile cancellation
        // of the old action before selecting the new mask's priority.
        if self.playing.get(&action.index).is_some_and(|p| {
            p.sequence.new_movement_mode == 1
                && (p.actor.view.x, p.actor.view.y, p.actor.view.plane)
                    != (npc.position.x, npc.position.y, npc.position.plane)
        }) {
            self.playing.remove(&action.index);
        }
        let mut current = actor;
        current.view.x = npc.position.x;
        current.view.y = npc.position.y;
        current.view.plane = npc.position.plane;
        if action.death {
            current.view.x = action.x;
            current.view.y = action.y;
            current.view.plane = action.plane;
            self.deaths.insert(action.index, action.generation);
        }
        self.request(current, action, definition, now);
        let mut actors = self.actors(w, tile, now, true)?;
        // A rejected death can still reach Java's own priority check. Keep its
        // currently visible actor for this event, then retire it next snapshot.
        if action.death && !actors.iter().any(|n| n.view.index == action.index) {
            actors.push(actor);
        }
        for frame in self.wire.encode(
            tile,
            &actors,
            Some((
                actor,
                Mask {
                    animation: Some((action.sequence, action.delay)),
                    ..Default::default()
                },
            )),
        )? {
            send(out, 32, &frame)?;
        }
        self.prune_unseen();
        Ok(())
    }

    fn request(
        &mut self,
        actor: Actor,
        action: packets::NpcSequence,
        definition: Option<SeqDef>,
        now: Instant,
    ) -> bool {
        if action.sequence == u16::MAX {
            self.playing.remove(&action.index);
            return true;
        }
        let Some(sequence) = definition else {
            return false;
        };
        if let Some(old) = self.playing.get_mut(&action.index) {
            if old.id == action.sequence {
                match sequence.replay_mode {
                    1 => {
                        old.frame = 0;
                        old.cycle = 0;
                        old.loops = 0;
                        old.delay = action.delay;
                    }
                    2 => old.loops = 0,
                    _ => {}
                }
                old.death = action.death;
                if action.death {
                    old.death_until = now + DEATH_MAX;
                }
                return true;
            }
            if sequence.priority < old.sequence.priority {
                return false;
            }
        }
        self.playing.insert(
            action.index,
            Playing {
                actor,
                id: action.sequence,
                sequence,
                frame: 0,
                cycle: 0,
                loops: 0,
                delay: action.delay,
                death: action.death,
                death_until: now + DEATH_MAX,
                updated: now,
                partial: Duration::ZERO,
            },
        );
        true
    }
}

#[cfg(test)]
mod tests;
