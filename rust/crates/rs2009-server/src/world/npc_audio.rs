//! Authoritative NPC combat events; snapshots and HP percentages never emit audio.
use super::*;
use rs2009_protocol::npc_combat;
use std::collections::{BTreeMap, VecDeque};

pub(super) enum Event {
    Hit(packets::NpcHit),
    Death {
        index: u16,
        npc_id: u16,
        generation: u64,
        sequence: Option<packets::NpcSequence>,
    },
    Sound(packets::PositionalEffect),
    Sequence(packets::NpcSequence),
}

pub(super) fn sound(events: &mut Vec<Event>, npc_id: u16, position: Position, slot: usize) {
    if let Some(id) = npc_combat::get(npc_id)
        .and_then(|r| r.sounds)
        .map(|s| s[slot])
        .filter(|id| *id != 0)
    {
        events.push(Event::Sound(packets::PositionalEffect {
            sound: id,
            x: position.x,
            y: position.y,
            plane: position.plane,
            radius: 8,
            repeats: 1,
            delay: 0,
        }));
    }
}

fn sequence(events: &mut Vec<Event>, npc: &LiveNpc, generation: u64, id: Option<u16>, death: bool) {
    if let Some(id) = id {
        events.push(Event::Sequence(packets::NpcSequence {
            index: npc.index,
            npc_id: npc.npc_id,
            generation,
            sequence: if id == 0 { u16::MAX } else { id },
            delay: 0,
            x: npc.position.x,
            y: npc.position.y,
            plane: npc.position.plane,
            death,
        }));
    }
}

pub(super) fn attack(events: &mut Vec<Event>, npc: &LiveNpc, generation: u64) {
    if let Some(row) = npc_combat::get(npc.npc_id) {
        // NPC.init selects the first configured melee/magic/range attack.
        sequence(
            events,
            npc,
            generation,
            row.melee.or(row.magic).or(row.ranged),
            false,
        );
    }
    sound(events, npc.npc_id, npc.position, 0);
}

/// Preserve the signed reference outcomes even though native HP damage is unsigned.
/// CombatSpell maps a native zero damage spell to splash (-1), while pure
/// curse/Bind effects represent -2. Both satisfy CombatPulse's estimatedHit != 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ImpactOutcome {
    Damage(u32),
    SpellSplash,
    SpellEffect,
}

pub(super) fn outcome(damage: u32, spell: Option<rs2009_protocol::magic::Spell>) -> ImpactOutcome {
    use rs2009_protocol::magic::Effect;
    match spell {
        Some(spell) if matches!(spell.effect, Effect::Attack(0, _)) => ImpactOutcome::SpellEffect,
        Some(_) if damage == 0 => ImpactOutcome::SpellSplash,
        _ => ImpactOutcome::Damage(damage),
    }
}

pub(super) fn impact(
    events: &mut Vec<Event>,
    npc: &LiveNpc,
    generation: u64,
    outcome: ImpactOutcome,
    defend: bool,
) {
    if defend {
        sequence(
            events,
            npc,
            generation,
            npc_combat::get(npc.npc_id).and_then(|r| r.defence),
            false,
        );
    }
    if outcome != ImpactOutcome::Damage(0) {
        sound(events, npc.npc_id, npc.position, 1);
    }
}

pub(super) fn death(events: &mut Vec<Event>, npc: &LiveNpc, generation: u64) {
    sound(events, npc.npc_id, npc.position, 2);
    let mut actions = Vec::new();
    sequence(
        &mut actions,
        npc,
        generation,
        npc_combat::get(npc.npc_id).and_then(|r| r.death),
        true,
    );
    events.push(Event::Death {
        index: npc.index,
        npc_id: npc.npc_id,
        generation,
        sequence: actions.into_iter().find_map(|e| match e {
            Event::Sequence(s) => Some(s),
            _ => None,
        }),
    });
}

/// Called only at an applied impact, never from HP snapshots.
pub(super) fn hit(
    events: &mut Vec<Event>,
    npc: &LiveNpc,
    generation: u64,
    damage: u32,
    poison: bool,
) {
    if poison && damage == 0 {
        return;
    }
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    events.push(Event::Hit(packets::NpcHit {
        index: npc.index,
        npc_id: npc.npc_id,
        generation,
        serial: SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        x: npc.position.x,
        y: npc.position.y,
        plane: npc.position.plane,
        primary: (damage as u8, if poison { 2 } else { u8::from(damage != 0) }),
        secondary: None,
        // The render boundary samples current HP, after every producer ran.
        health: 0,
    }));
}

/// One actor life owns its FIFO. Death closes production but does not discard
/// already applied impacts. Its sequence/removal follow the last prepared pair.
#[derive(Default)]
pub(super) struct Impacts {
    pending: BTreeMap<(u16, u16, u64), Pending>,
    prepared_at: Option<u64>,
}

#[derive(Default)]
struct Pending {
    hits: VecDeque<packets::NpcHit>,
    death: bool,
    sequence: Option<packets::NpcSequence>,
}

impl Impacts {
    pub(super) fn retains(&self, npc: &LiveNpc, generation: u64) -> bool {
        !npc.alive()
            && generation.checked_sub(1).is_some_and(|life| {
                self.pending
                    .get(&(npc.index, npc.npc_id, life))
                    .is_some_and(|p| p.death && !p.hits.is_empty())
            })
    }
}

impl WorldState {
    pub(crate) fn npc_generation(&self, index: u16) -> u64 {
        self.npc_generations.get(&index).copied().unwrap_or(0)
    }

    /// Retain only an already observed dead life while its world FIFO drains.
    pub(crate) fn npc_impacts_pending(&self, index: u16, npc_id: u16, life: u64) -> bool {
        self.npcs.iter().any(|n| {
            n.index == index
                && n.npc_id == npc_id
                && life.checked_add(1) == Some(self.npc_generation(index))
                && self.npc_impacts.retains(n, self.npc_generation(index))
        })
    }

    /// Successful quest deaths must finish preparing the old life before their
    /// cleanup/replacement hooks run. Departure paths deliberately bypass this.
    pub(super) fn npc_death_impacts_pending(&self, index: u16) -> bool {
        self.npcs.iter().any(|n| {
            n.index == index && n.hp <= 0 && self.npc_impacts.retains(n, self.npc_generation(index))
        })
    }

    pub(super) fn emit_npc_events(&mut self, events: &mut Vec<Event>) {
        for event in std::mem::take(events) {
            match event {
                Event::Hit(hit) => {
                    let pending = self
                        .npc_impacts
                        .pending
                        .entry((hit.index, hit.npc_id, hit.generation))
                        .or_default();
                    if !pending.death {
                        pending.hits.push_back(hit);
                    }
                }
                Event::Death {
                    index,
                    npc_id,
                    generation,
                    sequence,
                } => {
                    let pending = self
                        .npc_impacts
                        .pending
                        .entry((index, npc_id, generation))
                        .or_default();
                    pending.death = true;
                    pending.sequence = sequence;
                }
                Event::Sound(effect) => self.broadcast_positional_effect(effect),
                Event::Sequence(action) => self.emit_npc_sequence(action),
            }
        }
    }

    fn emit_npc_sequence(&self, action: packets::NpcSequence) {
        self.emit_npc_frame(action.x, action.y, action.plane, &action.frame());
    }

    /// Original Entity.sendChat -> NPCFlags530.ForceChat. Only an explicit
    /// request emits speech; ordinary snapshots never replay it.
    pub fn npc_force_chat(&mut self, index: u16, text: &str) -> bool {
        let Some(npc) = self.npcs.iter().find(|n| n.index == index && n.alive()) else {
            return false;
        };
        let speech = packets::NpcSpeech {
            index,
            npc_id: npc.npc_id,
            generation: self.npc_generation(index),
            x: npc.position.x,
            y: npc.position.y,
            plane: npc.position.plane,
            text: text.into(),
        };
        if !speech.valid() {
            return false;
        }
        // UpdateMasks.register replaces the previous context for the same flag.
        self.npc_speech.insert(index, speech);
        true
    }

    pub(crate) fn prepare_npc_speech(&mut self) {
        for (_, mut speech) in std::mem::take(&mut self.npc_speech) {
            let Some(npc) = self
                .npcs
                .iter()
                .find(|n| n.index == speech.index && n.npc_id == speech.npc_id && n.alive())
            else {
                continue;
            };
            if self.npc_generation(speech.index) != speech.generation {
                continue;
            }
            speech.x = npc.position.x;
            speech.y = npc.position.y;
            speech.plane = npc.position.plane;
            let frame = speech.frame();
            for name in &self.rt4_sessions {
                if self.players.get(name).is_some_and(|p| {
                    p.position.plane == speech.plane
                        && p.position.x.abs_diff(speech.x) <= 15
                        && p.position.y.abs_diff(speech.y) <= 15
                }) {
                    self.send_to(name, &frame);
                }
            }
        }
    }

    fn emit_npc_frame(&self, x: u16, y: u16, plane: u8, frame: &[u8]) {
        for (name, tx) in &self.sessions {
            if self.players.get(name).is_some_and(|p| {
                p.position.plane == plane
                    && p.position.x.abs_diff(x) <= 48
                    && p.position.y.abs_diff(y) <= 48
            }) {
                let _ = tx.send(frame.to_vec());
            }
        }
    }

    /// UpdateMasks.prepare: once per world tick, at most two FIFO impacts per
    /// actor, including ticks without new combat. No HP snapshot creates a hit.
    pub(crate) fn prepare_npc_impacts(&mut self) {
        if self.npc_impacts.prepared_at == Some(self.tick_count) {
            return;
        }
        self.npc_impacts.prepared_at = Some(self.tick_count);
        let mut pending = std::mem::take(&mut self.npc_impacts.pending);
        pending.retain(|&(index, npc_id, life), p| {
            let Some(npc) = self
                .npcs
                .iter()
                .find(|n| n.index == index && n.npc_id == npc_id)
            else {
                return false;
            };
            let generation = self.npc_generation(index);
            // A death advances projectile identity immediately, while rendering
            // keeps the dying life. Respawns, morphs and departures cancel it.
            if if p.death {
                npc.alive() || npc.hp > 0 || life.checked_add(1) != Some(generation)
            } else {
                !npc.alive() || generation != life
            } {
                return false;
            }
            if let Some(mut hit) = p.hits.pop_front() {
                hit.secondary = p.hits.pop_front().map(|h| h.primary);
                hit.health = if npc.hp >= npc.max_hp() {
                    255
                } else {
                    (i32::from(npc.hp.max(0)) * 255 / i32::from(npc.max_hp().max(1))) as u8
                };
                hit.x = npc.position.x;
                hit.y = npc.position.y;
                hit.plane = npc.position.plane;
                self.emit_npc_frame(hit.x, hit.y, hit.plane, &hit.frame());
            }
            if p.hits.is_empty() && p.death {
                if let Some(action) = p.sequence.take() {
                    self.emit_npc_sequence(action);
                }
                self.broadcast(&packets::encode_npc_remove(index));
                for seen in self.npc_seen.values_mut() {
                    seen.remove(&index);
                }
            }
            !p.hits.is_empty()
        });
        self.npc_impacts.pending = pending;
    }
}

#[cfg(test)]
mod tests;
