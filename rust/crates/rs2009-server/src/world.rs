//! World state: players, live NPCs, tick systems, combat and session
//! broadcasting.
//!
//! Every 600 ms tick advances movement queues (1 tile walking / 2 running),
//! NPC wander, melee combat rounds (4-tick attack speed), respawns and HP
//! regeneration, and pushes wire frames to every connected session.

use crate::ge::GrandExchange;
use crate::items::ItemDefs;
use crate::movement::{OpenWorldMap, TileMap};
use crate::player::{Interaction, Player, SkillAction};
use crate::ranged::{self, Special};
use crate::skilling::{lumbridge_skill_objects, skill_object_def, SkillObjectDef};
use crate::skills::SkillGain;
use crate::ServerError;
use rand::Rng;
use rs2009_config::WorldProps;
use rs2009_db::accounts::{LoginResult, Rights};
#[cfg(test)]
use rs2009_db::ge::GeSide;
use rs2009_db::saves::{ItemStack, Position};
use rs2009_db::Db;
use rs2009_protocol::packets::{self, skill_id, GroundItemView, NpcView};
use std::collections::HashMap;
use tokio::sync::mpsc;

use rs2009_protocol::adventures::Kind;
mod activities;
pub(crate) mod adventures;
mod arenas;
mod bank;
pub(crate) mod capes;
mod competition;
pub(crate) mod construction;
pub(crate) mod diary;
mod exchange;
pub(crate) mod farming;
pub(crate) mod hunter;
mod jukebox;
mod magic;
mod npc_audio;
mod player_appearance;
mod region;
mod resources;
pub(crate) mod skilling_games;
mod slayer;
mod social;
pub(crate) mod summoning;
mod trails;
pub(crate) mod travel;
mod tutorial;

/// Handle type shared across tokio tasks.
pub type WorldStateHandle = std::sync::Arc<tokio::sync::RwLock<WorldState>>;

/// Outbound frame channel for one connected session (frames carry the opcode
/// byte; ISAAC obfuscation happens in the writer task).
pub type SessionSender = mpsc::UnboundedSender<Vec<u8>>;

/// Lumbridge spawn tile (matches the upstream singleplayer default save).
pub const SPAWN: Position = Position {
    x: 3222,
    y: 3218,
    plane: 0,
};

// ---- quest / skilling item ids (real 530 item ids) ---------------------------
// ITEM_BONES / ITEM_COINS live near roll_npc_drops below.

pub const ITEM_BUCKET: u16 = 1925; // empty bucket
pub const ITEM_MILK: u16 = 1927; // bucket of milk
pub const ITEM_EGG: u16 = 1944;
pub const ITEM_FLOUR: u16 = 1933; // pot of flour
pub const ITEM_GRAIN: u16 = 1947;
pub const ITEM_WOOL: u16 = 1737; // ball of wool (spun wool is 1757)
pub const ITEM_SPUN_WOOL: u16 = 1757;
pub const ITEM_SHEARS: u16 = 1735;
pub const ITEM_SKULL: u16 = 961;
pub const ITEM_LOGS: u16 = 1511;
pub const ITEM_TINDERBOX: u16 = 590;
/// Batch-2 quest items (real 530 ids).
pub const ITEM_ONION: u16 = 1957;
pub const ITEM_RATS_TAIL: u16 = 300;
pub const ITEM_EYE_OF_NEWT: u16 = 221;
pub const ITEM_BURNT_MEAT: u16 = 2146;
pub const ITEM_RAW_BEEF: u16 = 2132;
pub const ITEM_RUBBER_TUBE: u16 = 276;
pub const ITEM_PRESSURE_GAUGE: u16 = 271;
pub const ITEM_OIL_CAN: u16 = 277;
pub const ITEM_GOBLIN_MAIL: u16 = 288;
pub const ITEM_KARAMJAN_RUM: u16 = 431;
pub const ITEM_RAW_SHRIMP: u16 = 317;
pub const ITEM_COOKED_SHRIMP: u16 = 315;
pub const ITEM_BURNT_SHRIMP: u16 = 7954;
pub const ITEM_BRONZE_BAR: u16 = 2349;
pub const ITEM_IRON_BAR: u16 = 2351;
pub const ITEM_COPPER_ORE: u16 = 436;
pub const ITEM_TIN_ORE: u16 = 438;
pub const ITEM_IRON_ORE: u16 = 440;
pub const ITEM_CLAY: u16 = 434;
pub const ITEM_BRONZE_DAGGER: u16 = 1205;
pub const ITEM_HAMMER: u16 = 2347;
/// Batch-3 quest items (real 530 ids; names verified in the item configs).
pub const ITEM_STAKE: u16 = 1549;
pub const ITEM_BEER: u16 = 1917;
pub const ITEM_CABBAGE: u16 = 1965;
pub const ITEM_BROKEN_SHIELD: u16 = 763;
pub const ITEM_SILVERLIGHT: u16 = 2402;
pub const ITEM_PORTRAIT: u16 = 666;
pub const ITEM_BLURITE_ORE: u16 = 668;
pub const ITEM_BLURITE_SWORD: u16 = 667;
pub const ITEM_WIG: u16 = 2419;
pub const ITEM_PINK_SKIRT: u16 = 1013;
pub const ITEM_ROPE: u16 = 954;
pub const ITEM_BONE_KEY: u16 = 605;
pub const ITEM_ANTI_DRAGON_SHIELD: u16 = 1540;
pub const ITEM_UNFIRED_BOWL: u16 = 1791;
pub const ITEM_MIND_BOMB: u16 = 1907;
pub const ITEM_LOBSTER_POT: u16 = 301;
pub const ITEM_SILK: u16 = 950;
pub const ITEM_PLANK: u16 = 960;
pub const ITEM_STEEL_NAILS: u16 = 1539;
pub const ITEM_MAP_PART: u16 = 1535;

/// Interactive object ids (real 530 loc ids — models verified in the cache).
pub const OBJECT_WHEAT: u16 = 313;
pub const OBJECT_HOPPER: u16 = 2716;
pub const OBJECT_FURNACE: u16 = 11009;
pub const OBJECT_ANVIL: u16 = 2782;
pub const OBJECT_RANGE: u16 = 9682;
pub const OBJECT_FIRE: u16 = 3775;
pub const OBJECT_SPINNING_WHEEL: u16 = 2644;
pub const OBJECT_IRON_ROCK: u16 = 2093;
pub const OBJECT_CLAY_ROCK: u16 = 2106;
/// Door loc ids placed in the Lumbridge chunk (verified from the real
/// l-files: castle doors 12348-12350, house doors 36844-36848, church
/// gates 36912-36916).
pub const DOOR_IDS: &[u16] = &[
    12348, 12349, 12350, 36844, 36845, 36846, 36847, 36848, 36912, 36913, 36914, 36915, 36916,
];

/// A toggled door: enough state to restore the wall collision.
#[derive(Debug, Clone, Copy)]
pub struct DoorState {
    pub obj_id: u16,
    pub open: bool,
    /// The original loc shape (0 = straight wall) and rotation.
    pub loc_type: u8,
    pub rotation: u8,
}

/// Farm animals around Lumbridge: chickens at the pen, cows in the field,
/// sheep by Fred's pen. Ids verified against the real 530 npc defs.
pub fn farm_npc_spawns() -> Vec<(u16, Position)> {
    let mut out = Vec::new();
    // chicken pen north-east of the courtyard
    for (x, y) in [(3226, 3226), (3227, 3225), (3228, 3226), (3227, 3227)] {
        out.push((41, Position { x, y, plane: 0 })); // Chicken
    }
    // cows east near the river crossing
    for (x, y) in [(3240, 3228), (3241, 3230), (3239, 3231)] {
        out.push((81, Position { x, y, plane: 0 })); // Cow
    }
    // sheep at Fred's pen (south-east)
    for (x, y) in [(3225, 3200), (3227, 3201), (3229, 3202), (3226, 3204)] {
        out.push((43, Position { x, y, plane: 0 })); // Sheep
    }
    out
}

/// Classic-era NPC stats for the seeded Lumbridge spawns (approximations of
/// the upstream values; item drops land with the ground-item system).
#[derive(Debug, Clone, Copy)]
pub struct NpcDef {
    pub name: &'static str,
    pub max_hp: i16,
    pub max_hit: u32,
    pub xp: f64,
    pub retaliates: bool,
}

pub fn npc_def(npc_id: u16) -> NpcDef {
    if let Some(cape) = rs2009_protocol::capes::master(npc_id) {
        return NpcDef {
            name: cape.seller,
            max_hp: 0,
            max_hit: 0,
            xp: 0.0,
            retaliates: false,
        };
    }
    if let Some(def) = trails::actor_def(npc_id) {
        return def;
    }
    // npc ids verified against the real 530 cache definitions
    // (rs2009-protocol reads them from index 18)
    if let Some(name) = rs2009_protocol::hunter::npc_label(npc_id) {
        return NpcDef {
            name,
            max_hp: 0,
            max_hit: 0,
            xp: 0.0,
            retaliates: false,
        };
    }
    if let Some(master) = slayer::master(npc_id) {
        return NpcDef {
            name: master.name,
            max_hp: 0,
            max_hit: 0,
            xp: 0.0,
            retaliates: false,
        };
    }
    if let Some(name) = tutorial::tutor_name(npc_id) {
        return NpcDef {
            name,
            max_hp: 1,
            max_hit: 0,
            xp: 0.0,
            retaliates: false,
        };
    }
    if let Some(def) = adventures::lost_city::combat_def(npc_id) {
        return def;
    }
    if let Some(def) = adventures::heroes::combat_def(npc_id) {
        return def;
    }
    if let Some(def) = adventures::nature_spirit::combat_def(npc_id) {
        return def;
    }
    let actor = rs2009_protocol::adventures::actor(npc_id);
    if let Some(s) = actor.filter(|s| s.kind == Kind::Talk) {
        return NpcDef {
            name: s.label,
            max_hp: 0,
            max_hit: 0,
            xp: 0.0,
            retaliates: false,
        };
    }
    match npc_id {
        667 => NpcDef {
            name: "Chronozon",
            max_hp: 60,
            max_hit: 10,
            xp: 60.0,
            retaliates: true,
        },
        0 => NpcDef {
            name: "Hans",
            max_hp: 0,
            max_hit: 0,
            xp: 0.0,
            retaliates: false,
        },
        1 | 2 | 3 => NpcDef {
            name: "Man",
            max_hp: 7,
            max_hit: 1,
            xp: 24.0,
            retaliates: true,
        },
        4 | 5 | 6 => NpcDef {
            name: "Woman",
            max_hp: 7,
            max_hit: 1,
            xp: 24.0,
            retaliates: true,
        },
        7 => NpcDef {
            name: "Farmer",
            max_hp: 12,
            max_hit: 1,
            xp: 37.0,
            retaliates: true,
        },
        9 => NpcDef {
            name: "Guard",
            max_hp: 22,
            max_hit: 3,
            xp: 47.0,
            retaliates: true,
        },
        100 | 101 | 102 => NpcDef {
            name: "Goblin",
            max_hp: 5,
            max_hit: 1,
            xp: 20.0,
            retaliates: true,
        },
        42 | 43 => NpcDef {
            name: "Sheep",
            max_hp: 8,
            max_hit: 0,
            xp: 16.0,
            retaliates: false,
        },
        47 => NpcDef {
            name: "Rat",
            max_hp: 2,
            max_hit: 0,
            xp: 8.0,
            retaliates: true,
        },
        708 | 709 => NpcDef {
            name: "Imp",
            max_hp: 8,
            max_hit: 1,
            xp: 25.0,
            retaliates: true,
        },
        182..=185 => NpcDef {
            name: "Pirate",
            max_hp: 20,
            max_hit: 3,
            xp: 60.0,
            retaliates: true,
        },
        285 => NpcDef {
            name: "Veronica",
            max_hp: 10,
            max_hit: 1,
            xp: 32.0,
            retaliates: true,
        },
        286 => NpcDef {
            name: "Prof. Oddenstein",
            max_hp: 10,
            max_hit: 1,
            xp: 32.0,
            retaliates: true,
        },
        287 => NpcDef {
            name: "Ernest",
            max_hp: 10,
            max_hit: 1,
            xp: 32.0,
            retaliates: true,
        },
        300 | 553 | 706 | 741 => NpcDef {
            name: "NPC",
            max_hp: 10,
            max_hit: 1,
            xp: 32.0,
            retaliates: true,
        },
        307 | 922 => NpcDef {
            name: "NPC",
            max_hp: 8,
            max_hit: 1,
            xp: 24.0,
            retaliates: true,
        },
        375 => NpcDef {
            name: "NPC",
            max_hp: 14,
            max_hit: 2,
            xp: 40.0,
            retaliates: true,
        },
        3391 | 3392 => NpcDef {
            name: "NPC",
            max_hp: 12,
            max_hit: 2,
            xp: 37.0,
            retaliates: true,
        },
        278 => NpcDef {
            name: "Cook",
            max_hp: 10,
            max_hit: 1,
            xp: 32.0,
            retaliates: true,
        },
        // batch 3 quest combat (#58) — hp/hits tuned to this port's engine;
        // the guard NPCs from the 530 cache
        757 => NpcDef {
            // Count Draynor (level 34) — killed with the stake
            name: "Count Draynor",
            max_hp: 35,
            max_hit: 4,
            xp: 120.0,
            retaliates: true,
        },
        879 => NpcDef {
            // Delrith — only Silverlight harms him (gated in attack_npc)
            name: "Delrith",
            max_hp: 60,
            max_hit: 7,
            xp: 250.0,
            retaliates: true,
        },
        742 => NpcDef {
            // Elvarg (level 83) — the anti-dragon shield is mandatory
            name: "Elvarg",
            max_hp: 80,
            max_hit: 8,
            xp: 400.0,
            retaliates: true,
        },
        753 => NpcDef {
            // Melzar the Mad — drops a Dragon Slayer map part
            name: "Melzar the Mad",
            max_hp: 45,
            max_hit: 5,
            xp: 130.0,
            retaliates: true,
        },
        178 | 179 | 2751 | 2777 | 2778 | 6189 => NpcDef {
            // Black Knights around the fortress
            name: "Black Knight",
            max_hp: 35,
            max_hit: 4,
            xp: 110.0,
            retaliates: true,
        },
        // A quest can target an ordinary enemy. Keep its normal stats at
        // every spawn, using quest defaults only without a usable HP record.
        _ => match (crate::npcdata::stats(npc_id), actor) {
            (stats, Some(s)) if stats.is_none_or(|d| d.max_hp == 0) => NpcDef {
                name: s.label,
                max_hp: 18,
                max_hit: 3,
                xp: 18.0,
                retaliates: true,
            },
            (Some(stats), _) => NpcDef {
                name: stats.name,
                max_hp: stats.max_hp,
                max_hit: stats.max_hit,
                xp: stats.xp,
                retaliates: stats.max_hit > 0,
            },
            (None, _) => NpcDef {
                name: "NPC",
                max_hp: 5,
                max_hit: 1,
                xp: 20.0,
                retaliates: true,
            },
        },
    }
}

/// An NPC spawn (id, tile, wander radius).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcSpawn {
    pub npc_id: u16,
    pub position: Position,
    pub wander_radius: u8,
}

/// The live, mutable counterpart of a spawn.
#[derive(Debug, Clone)]
pub struct LiveNpc {
    pub index: u16,
    pub npc_id: u16,
    pub spawn: Position,
    pub position: Position,
    pub wander_radius: u8,
    pub hp: i16,
    /// Tick at which the NPC respawns (None while alive).
    pub respawn_at: Option<u64>,
    pub wander_cooldown: u8,
    /// Player this NPC is fighting (retaliation target).
    pub target: Option<String>,
    /// Poison severity applied to this NPC (#75): 0 = not poisoned.
    pub poison_severity: u16,
    /// Ticks until the next poison hit on this NPC (#75).
    pub poison_ticks: u16,
    /// The player who inflicted this poison can receive Slayer kill credit.
    pub poison_owner: Option<i64>,
}

impl LiveNpc {
    pub fn alive(&self) -> bool {
        self.respawn_at.is_none()
    }

    fn view(&self) -> NpcView {
        let hp_pct = if self.hp > 0 {
            ((self.hp as f32 / self.max_hp() as f32) * 100.0)
                .round()
                .clamp(1.0, 100.0) as u8
        } else {
            0
        };
        NpcView {
            index: self.index,
            npc_id: self.npc_id,
            x: self.position.x,
            y: self.position.y,
            plane: self.position.plane,
            hp_pct,
            talkable: u8::from(is_talkable(self.npc_id)),
        }
    }

    fn max_hp(&self) -> i16 {
        npc_def(self.npc_id).max_hp
    }
}

/// NPCs a left-click talks to (quest dialogue or shops) instead of
/// attacking. Sheep/cows count too: the server converts their attack click
/// into shearing / milking when the player carries the tool.
pub fn is_talkable(npc_id: u16) -> bool {
    if let Some(def) = trails::actor_def(npc_id) {
        return !def.retaliates;
    }
    rs2009_protocol::adventures::actor(npc_id).is_some_and(|s| s.kind == Kind::Talk)
        || rs2009_protocol::exchange::is_clerk(npc_id)
        || tutorial::tutor_name(npc_id).is_some()
        || rs2009_protocol::capes::master(npc_id).is_some()
        || hunter::handler(npc_id)
        || slayer::master(npc_id).is_some()
        || farming::worker(npc_id)
        || travel::is_operator(npc_id)
        || crate::quests::quest_of_npc(npc_id).is_some()
        || crate::shops::shop_of_npc(npc_id).is_some()
        || matches!(npc_id, 42 | 43 | 81 | 494 | 495 | 952 | 955 | 1767) // sheep + cows
}

/// Seed NPC spawns around Lumbridge (home area) — an approximation of the
/// upstream spawn list until full spawn definitions land. NPC ids follow the
/// classic 317-era ids that the singleplayer edition reuses.
/// The full NPC spawn list: the real upstream 2,698-entry list, with the
/// quest and shop actors kept authoritative (their curated tiles win over
/// nearby upstream duplicates).
pub fn world_npc_spawns() -> Vec<NpcSpawn> {
    use std::collections::HashSet;
    let curated: Vec<(u16, Position)> = crate::quests::quest_npc_spawns()
        .into_iter()
        .chain(crate::shops::shop_npc_spawns())
        .chain([travel::ARDOUGNE])
        .chain(farm_npc_spawns())
        // Sumona is in the shop table, but missing from npc_spawns.json.
        .chain([(
            7780,
            Position {
                x: 3359,
                y: 2994,
                plane: 0,
            },
        )])
        .chain(crate::conditions::condition_npc_spawns())
        .chain(adventures::troll_stronghold::sites(false))
        .filter(|(id, _)| *id != 644)
        .chain(adventures::heroes::sites(false))
        .chain(adventures::lost_city::sites(false))
        .chain(adventures::gertrude::sites(false))
        .chain(adventures::priest_in_peril::sites(false))
        .chain(adventures::jungle_potion::sites(false))
        .chain(adventures::family_crest::sites(false))
        .chain(adventures::golem::sites(false))
        .chain(adventures::digsite::sites(false))
        .chain(adventures::tribal_totem::sites(false))
        .chain(adventures::rag_and_bone_man::sites(false))
        .chain(adventures::barbarian_training::sites(false))
        .chain(adventures::curse_of_zaros::sites(false))
        .chain(adventures::nature_spirit::sites(false))
        .chain(adventures::tears_of_guthix::sites(false))
        .chain(adventures::kandarin_unlocks::sites(false))
        .collect();
    // curated actors (quest/shop/farm) are authoritative: drop every
    // upstream spawn that shares one of their ids, so tests and players
    // never resolve to a far-away duplicate.
    let curated_ids: std::collections::HashSet<u16> = curated.iter().map(|(id, _)| *id).collect();
    let mut out: Vec<NpcSpawn> = Vec::new();
    let mut seen: HashSet<(u16, u16, u16, u8)> = HashSet::new();
    // upstream real spawns first
    for sp in crate::npcdata::spawns() {
        // curated actors (quest/shop/farm) are authoritative by id: drop
        // every upstream spawn that shares one of their ids
        if curated_ids.contains(&sp.npc_id) {
            continue;
        }
        // quest/shop actors are authoritative: drop upstream spawns of the
        // same id that land within 8 tiles of a curated tile
        let displaced = curated.iter().any(|(id, pos)| {
            *id == sp.npc_id && pos.plane == sp.position.plane && chebyshev(pos, &sp.position) <= 8
        });
        if displaced {
            continue;
        }
        let key = (sp.npc_id, sp.position.x, sp.position.y, sp.position.plane);
        if !seen.insert(key) {
            continue;
        }
        out.push(NpcSpawn {
            npc_id: sp.npc_id,
            position: sp.position,
            wander_radius: sp.wander_radius,
        });
    }
    // Supplement the older bundled spawn extract with the pinned quest's
    // example normal spawns. Keep every existing member of each species.
    for s in rs2009_protocol::adventures::rag_and_bone_man::MONSTERS {
        let position = Position {
            x: s.x,
            y: s.y,
            plane: 0,
        };
        if seen.insert((s.id, s.x, s.y, 0)) {
            out.push(NpcSpawn {
                npc_id: s.id,
                position,
                wander_radius: 3,
            });
        }
    }
    // authoritative curated actors (quest + shop keepers)
    for (npc_id, position) in curated
        .into_iter()
        .chain(slayer::CAVERN)
        .chain(hunter::spawns())
        .chain(capes::SPAWNS)
        .chain(adventures::sites(false))
        .chain(activities::spawns())
    {
        let key = (npc_id, position.x, position.y, position.plane);
        if !seen.insert(key) {
            continue;
        }
        out.push(NpcSpawn {
            npc_id,
            position,
            wander_radius: if matches!(npc_id, 757 | 879 | 742 | 753) {
                2
            } else {
                3
            },
        });
    }
    for spawn in &mut out {
        if rs2009_protocol::activities::npc(spawn.npc_id).is_some() {
            spawn.wander_radius = 0;
        }
        if adventures::on_site(spawn.npc_id, spawn.position) {
            spawn.wander_radius = 0;
        }
    }
    out
}

/// An item lying on a tile (NPC drop or player drop).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroundItem {
    pub item_id: u16,
    pub amount: u32,
    pub position: Position,
    /// Tick at which the item despawns if nobody picks it up.
    pub despawn_at: u64,
}

impl GroundItem {
    pub fn view(&self) -> packets::GroundItemView {
        packets::GroundItemView {
            x: self.position.x,
            y: self.position.y,
            plane: self.position.plane,
            item_id: self.item_id,
            amount: self.amount,
        }
    }
}

/// Ground items disappear after 5 minutes of ticking.
pub const GROUND_ITEM_DESPAWN_TICKS: u64 = 500;

/// Classic item ids used by the seeded drop tables.
pub const ITEM_BONES: u16 = 526;
pub const ITEM_COINS: u16 = 995;

/// Rolls the drop table for a dying NPC (classic Lumbridge area loot).
/// Every seeded NPC always drops bones; humans carry some coins.
pub fn roll_npc_drops(npc_id: u16) -> Vec<(u16, u32)> {
    if npc_id == 5363 {
        return adventures::barbarian_training::tables::dragon_drops(&mut rand::thread_rng());
    }
    if npc_id == 752 {
        return Vec::new();
    }
    if npc_id == 2285 || trails::actor_def(npc_id).is_some() {
        return Vec::new();
    }
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let mut drops = vec![(ITEM_BONES, 1)];
    match npc_id {
        // Hans (0) never fights, so no table is needed there.
        1..=4 => {
            // men and women carry a little change
            if rng.gen_bool(0.6) {
                drops.push((ITEM_COINS, rng.gen_range(3..=24)));
            }
        }
        5..=6 => { /* sheep: bones only (raw lamb lands with cooking) */ }
        7 | 8 => {
            if rng.gen_bool(0.6) {
                drops.push((ITEM_COINS, rng.gen_range(8..=32)));
            }
        }
        9 => {
            if rng.gen_bool(0.6) {
                drops.push((ITEM_COINS, rng.gen_range(12..=48)));
            }
        }
        4353..=4357 if rng.gen_ratio(1, 512) => drops.push((8921, 1)),
        // Witch's Potion: rats always leave a tail behind
        47 => drops.push((ITEM_RATS_TAIL, 1)),
        // Imp Catcher: imps carry Mizgog's beads
        708 | 709 => {
            if rng.gen_bool(0.4) {
                let bead = [1470u16, 1472, 1474, 1476][rng.gen_range(0..4)]; // red, yellow, black, white
                drops.push((bead, 1));
            }
        }
        // Goblin Diplomacy: goblins wear their mail
        100 | 101 | 102 => {
            if rng.gen_bool(0.35) {
                drops.push((ITEM_GOBLIN_MAIL, 1));
            }
        }
        // Pirate's Treasure: the crew guards its rum
        182..=185 => {
            if rng.gen_bool(0.5) {
                drops.push((ITEM_KARAMJAN_RUM, 1));
            }
            if rng.gen_bool(0.6) {
                drops.push((ITEM_COINS, rng.gen_range(15..=60)));
            }
        }
        // cows drop raw beef for the cooking burn (Witch's Potion)
        81 => drops.push((ITEM_RAW_BEEF, 1)),
        41 => drops.push((2138, 1)),
        86 | 87 => drops.push((2134, 1)),
        105 | 106 => drops.push((2136, 1)),
        _ => {
            // goblins and the fallback table: small change
            if rng.gen_bool(0.6) {
                drops.push((ITEM_COINS, rng.gen_range(5..=24)));
            }
        }
    }
    summoning::drops(npc_id, rng.gen_range(0..100), &mut drops);
    if let Some(scroll) = activities::scroll_drop(npc_id, rng.gen_range(0..5000)) {
        drops.push((scroll, 1));
    }
    if let Some(scroll) = trails::drop_for(npc_id, rng.gen_range(0..128)) {
        drops.push((scroll, 1));
    }
    drops
}

/// Classic item names for server messages (mirrored client-side for labels).
pub fn item_name(id: u16) -> &'static str {
    if let Some(name) = rs2009_protocol::adventures::rag_and_bone_man::item_name(id) {
        return name;
    }
    if let Some(label) = rs2009_protocol::activities::item(id) {
        return label;
    }
    if let Some(label) = rs2009_protocol::competition::item(id) {
        return label;
    }
    if let Some(label) = rs2009_protocol::skilling_games::item(id) {
        return label;
    }
    if let Some(name) = rs2009_protocol::arenas::item(id) {
        return name;
    }
    if let Some(name) = rs2009_protocol::capes::item(id).and_then(|c| c.label(id)) {
        return name;
    }
    if let Some(label) = rs2009_protocol::trails::item_label(id) {
        return label;
    }
    if let Some(label) = rs2009_protocol::construction::item(id) {
        return label;
    }
    if let Some(label) = rs2009_protocol::summoning::item_label(id) {
        return label;
    }
    match id {
        995 => "Coins",
        526 => "Bones",
        1351 => "Bronze axe",
        1265 => "Bronze pickaxe",
        590 => "Tinderbox",
        303 => "Small fishing net",
        1205 => "Bronze dagger",
        1277 => "Bronze sword",
        1171 => "Wooden shield",
        841 => "Shortbow",
        882 => "Bronze arrows",
        554 => "Fire rune",
        555 => "Water rune",
        556 => "Air rune",
        557 => "Earth rune",
        558 => "Mind rune",
        559 => "Body rune",
        1511 => "Logs",
        1521 => "Oak logs",
        317 => "Raw shrimps",
        ITEM_GRAIN => "Grain",
        436 => "Copper ore",
        438 => "Tin ore",
        // batch-2 quest items
        1438 => "Air talisman",
        290 => "Research package",
        291 => "Research notes",
        1470 => "Red bead",
        1472 => "Yellow bead",
        1474 => "Black bead",
        1476 => "White bead",
        1478 => "Amulet of accuracy",
        286 => "Orange goblin mail",
        287 => "Blue goblin mail",
        288 => "Goblin mail",
        9054 => "Red goblin mail",
        1763 => "Red dye",
        1765 => "Yellow dye",
        1767 => "Blue dye",
        1769 => "Orange dye",
        1957 => "Onion",
        300 => "Rat's tail",
        221 => "Eye of newt",
        2146 => "Burnt meat",
        2132 => "Raw beef",
        276 => "Rubber tube",
        271 => "Pressure gauge",
        277 => "Oil can",
        431 => "Karamjan rum",
        952 => "Spade",
        4277 => "Treasure map",
        2357 => "Gold bar",
        // batch-3 quest items (#58)
        1549 => "Stake",
        1550 => "Garlic",
        1917 => "Beer",
        1965 => "Cabbage",
        763 | 765 => "Broken shield",
        2402 => "Silverlight",
        666 => "Portrait",
        668 => "Blurite ore",
        667 => "Blurite sword",
        2419 => "Wig",
        1013 => "Pink skirt",
        954 => "Rope",
        605 => "Bone key",
        1540 => "Anti-dragon shield",
        1791 => "Unfired bowl",
        1907 => "Wizard's mind bomb",
        301 => "Lobster pot",
        950 => "Silk",
        960 => "Plank",
        1539 => "Steel nails",
        1535 | 1536 | 1537 => "Map part",
        1538 => "Crandor map",
        4447 => "Antique lamp",
        _ => "Item",
    }
}

/// A live interactive object (tree / rock / fishing spot).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveObject {
    pub obj_id: u16,
    pub position: Position,
    /// None = ready, Some(tick) = depleted until that tick.
    pub respawn_at: Option<u64>,
    /// Object id restored when a transformed object refills (#70 stalls/chests).
    pub restore_id: Option<u16>,
}

impl LiveObject {
    pub fn view(&self) -> packets::ObjectView {
        packets::ObjectView {
            x: self.position.x,
            y: self.position.y,
            plane: self.position.plane,
            obj_id: self.obj_id,
            depleted: u8::from(!self.ready()),
        }
    }

    pub fn ready(&self) -> bool {
        self.respawn_at.is_none()
    }
}

/// One live player-to-player trade. Offers are held in escrow until the
/// trade completes or is cancelled.
#[derive(Debug, Clone)]
pub struct TradeSession {
    pub a: String,
    pub b: String,
    pub a_offers: Vec<ItemStack>,
    pub b_offers: Vec<ItemStack>,
    /// First-screen accepts (both true moves to the confirm screen).
    pub a_accepted: bool,
    pub b_accepted: bool,
    /// Second-screen confirms (both true executes the swap).
    pub a_confirmed: bool,
    pub b_confirmed: bool,
    /// 0 = offer screen, 1 = confirm screen.
    pub stage: u8,
}

impl TradeSession {
    fn offers(&self, user: &str) -> Option<&Vec<ItemStack>> {
        if self.a == user {
            Some(&self.a_offers)
        } else if self.b == user {
            Some(&self.b_offers)
        } else {
            None
        }
    }

    fn offers_mut(&mut self, user: &str) -> Option<&mut Vec<ItemStack>> {
        if self.a == user {
            Some(&mut self.a_offers)
        } else if self.b == user {
            Some(&mut self.b_offers)
        } else {
            None
        }
    }

    fn partner_of(&self, user: &str) -> Option<&str> {
        if self.a == user {
            Some(&self.b)
        } else if self.b == user {
            Some(&self.a)
        } else {
            None
        }
    }

    fn reset(&mut self) {
        self.a_accepted = false;
        self.b_accepted = false;
        self.a_confirmed = false;
        self.b_confirmed = false;
        self.stage = 0;
    }
}

/// Mutable world state.
pub struct WorldState {
    pub props: WorldProps,
    pub db: Db,
    pub tick_count: u64,
    sky: activities::Sky,
    /// Logged-in players by username (case preserved).
    pub players: HashMap<String, Player>,
    pub npcs: Vec<LiveNpc>,
    pub ge: GrandExchange,
    /// Outbound channels per logged-in player (username keyed).
    pub sessions: HashMap<String, SessionSender>,
    nearby_sent: HashMap<String, Vec<u8>>,
    resources_sent: HashMap<String, resources::Snapshot>,
    bank_notes: bank::Notes,
    crews: [skilling_games::Crew; 2],
    hexes: HashMap<u16, magic::Hex>,
    spell_hits: Vec<magic::PendingHit>,
    /// Invalidates launched hits when an NPC dies, respawns, or is removed.
    npc_generations: HashMap<u16, u64>,
    npc_impacts: npc_audio::Impacts,
    npc_speech: std::collections::BTreeMap<u16, packets::NpcSpeech>,
    social: social::Channels,
    competitions: Vec<competition::Match>,
    rt4_sessions: std::collections::HashSet<String>,
    /// Items lying on the ground (NPC drops, player drops).
    pub ground_items: Vec<GroundItem>,
    tears_tar_respawn: Vec<Option<u64>>,
    /// Item definitions (upstream JSON data file or the classic fallback).
    pub item_defs: ItemDefs,
    /// Interactive skilling objects (trees, rocks, fishing spots).
    pub objects: Vec<LiveObject>,
    /// Shop depletion: (shop index, item) -> units sold below default stock.
    pub shop_sold: HashMap<(usize, u16), u32>,
    /// Player stock sold to each shop: (shop index, item) -> units.
    pub shop_player_stock: HashMap<(usize, u16), u32>,
    /// Live trades (at most one per player).
    pub trades: Vec<TradeSession>,
    /// Pending requests: target -> (requester, expiry tick).
    pub trade_requests: HashMap<String, (String, u64)>,
    /// Doors toggled open: (x, y, plane) -> open obj id (for re-close and
    /// collision restore).
    pub doors: HashMap<(u16, u16, u8), DoorState>,
    /// Fires placed by firemaking: (position, burnout tick).
    pub fires_started: Vec<(Position, u64)>,
    /// Terrain collision when a real 530 cache is available; otherwise the
    /// pass-all map keeps the game playable.
    pub terrain: Option<crate::movement::TerrainMap>,
    tutorial_enabled: bool,
    /// NPC indices the client of each player already knows about, so we
    /// only stream updates for newly-visible NPCs.
    pub npc_seen: HashMap<String, std::collections::HashSet<u16>>,
}

impl WorldState {
    pub fn new(props: WorldProps, db: Db) -> Self {
        let ge = GrandExchange::new(0);
        let enable_bots = props.enable_bots;
        let mut npcs = Vec::new();
        if enable_bots {
            for (i, spawn) in world_npc_spawns().into_iter().enumerate() {
                npcs.push(LiveNpc {
                    index: i as u16 + 1,
                    npc_id: spawn.npc_id,
                    spawn: spawn.position,
                    position: spawn.position,
                    wander_radius: if adventures::recruitment_drive::sites(false)
                        .any(|s| s == (spawn.npc_id, spawn.position))
                    {
                        0
                    } else {
                        spawn.wander_radius
                    },
                    hp: npc_def(spawn.npc_id).max_hp,
                    respawn_at: None,
                    wander_cooldown: rand::thread_rng().gen_range(3..10),
                    target: None,
                    poison_severity: 0,
                    poison_ticks: 0,
                    poison_owner: None,
                });
            }
        }
        let sky = activities::Sky::new(activities::now());
        let mut world = Self {
            props,
            db,
            tick_count: 0,
            players: HashMap::new(),
            npcs,
            ge,
            sessions: HashMap::new(),
            nearby_sent: HashMap::new(),
            resources_sent: HashMap::new(),
            bank_notes: bank::Notes::fallback(),
            crews: Default::default(),
            hexes: HashMap::new(),
            spell_hits: Vec::new(),
            npc_generations: HashMap::new(),
            npc_impacts: Default::default(),
            npc_speech: Default::default(),
            social: Default::default(),
            competitions: Vec::new(),
            rt4_sessions: Default::default(),
            tears_tar_respawn: vec![None; rs2009_protocol::adventures::tears_of_guthix::TAR.len()],
            item_defs: ItemDefs::fallback(),
            shop_sold: HashMap::new(),
            shop_player_stock: HashMap::new(),
            trades: Vec::new(),
            trade_requests: HashMap::new(),
            doors: HashMap::new(),
            fires_started: Vec::new(),
            ground_items: {
                // quest ground items exist from the start (eggs at the
                // chicken pen, the ghost's skull at the graveyard, onions at
                // the farm, Ernest's machine parts in the swamp); the
                // periodic tick respawns them quietly when missing
                let mut items = Vec::new();
                for (item, x, y) in [
                    (ITEM_EGG, 3226u16, 3225u16),
                    (ITEM_EGG, 3227, 3226),
                    (ITEM_SKULL, 3245, 3195),
                    (ITEM_ONION, 3227, 3222),
                    (ITEM_ONION, 3226, 3221),
                    // Ernest's machine parts, lost in the swamp grounds
                    (ITEM_RUBBER_TUBE, 3238, 3163),
                    (ITEM_PRESSURE_GAUGE, 3242, 3168),
                    (ITEM_OIL_CAN, 3219, 3171),
                    // batch-3 (#58): the Black Arm gang's shield half at
                    // their Varrock hideout, and cabbages at the farm for
                    // the cauldron sabotage
                    (ITEM_BROKEN_SHIELD, 3192, 3389),
                    (ITEM_CABBAGE, 3225, 3220),
                    (ITEM_CABBAGE, 3224, 3221),
                ] {
                    items.push(GroundItem {
                        item_id: item,
                        amount: 1,
                        position: Position { x, y, plane: 0 },
                        despawn_at: u64::MAX, // quest items never despawn
                    });
                }
                items.extend(adventures::death_plateau::ground_items());
                items.extend(adventures::tears_of_guthix::ground_items());
                items.extend(adventures::golem::ground_items());
                items.extend(adventures::digsite::ground_items());
                items.extend(adventures::tribal_totem::ground_items());
                items.extend(adventures::witch_house::ground());
                // condition slice (#75): antipoison + weapon poison on the
                // Lumbridge Castle kitchen table so the feature is reachable
                for &(item_id, amount, x, y) in crate::conditions::CONDITION_GROUND_ITEMS {
                    items.push(GroundItem {
                        item_id,
                        amount,
                        position: Position { x, y, plane: 0 },
                        despawn_at: u64::MAX,
                    });
                }
                items
            },
            objects: {
                let mut objects: Vec<LiveObject> = lumbridge_skill_objects()
                    .into_iter()
                    .chain(crate::thieving::seeded_objects())
                    .chain(crate::agility::seeded_objects())
                    .chain(bank::boxes())
                    .chain(travel::scenery())
                    .chain(farming::scenery())
                    .chain(slayer::scenery())
                    .chain(arenas::scenery())
                    .chain(activities::scenery(&sky))
                    .chain(competition::scenery())
                    .chain(skilling_games::scenery())
                    .chain(summoning::scenery())
                    .chain(construction::scenery())
                    .chain(hunter::scenery())
                    .chain(magic::scenery())
                    .chain(region::scenery())
                    .chain(adventures::sites(true))
                    .chain(adventures::links::links())
                    .map(|(obj_id, position)| LiveObject {
                        obj_id,
                        position,
                        respawn_at: None,
                        restore_id: None,
                    })
                    .collect();
                // quest/skill objects: wheat patch, mill hopper, furnace,
                // anvil, cooking range (real 530 loc ids so the client
                // renders the true models)
                for (obj_id, x, y) in [
                    (OBJECT_WHEAT, 3215, 3236),
                    (OBJECT_WHEAT, 3216, 3236),
                    (OBJECT_WHEAT, 3215, 3237),
                    (OBJECT_WHEAT, 3216, 3237),
                    (OBJECT_HOPPER, 3218, 3239),
                    (OBJECT_FURNACE, 3225, 3199),
                    (OBJECT_ANVIL, 3227, 3199),
                    (OBJECT_RANGE, 3208, 3219),
                    (OBJECT_SPINNING_WHEEL, 3227, 3205),
                    (OBJECT_IRON_ROCK, 3228, 3200),
                    (OBJECT_CLAY_ROCK, 3232, 3205),
                    // batch-3 (#58): the blurite rock by Thurgo's hut on
                    // Mudskipper Point (the Imcando dwarf's private seam)
                    (crate::skilling::OBJECT_BLURITE_ROCK, 3000, 3130),
                ] {
                    if objects
                        .iter()
                        .any(|o| o.obj_id == obj_id && o.position == (Position { x, y, plane: 0 }))
                    {
                        continue;
                    }
                    objects.push(LiveObject {
                        obj_id,
                        position: Position { x, y, plane: 0 },
                        respawn_at: None,
                        restore_id: None,
                    });
                }
                // runecrafting (#59): the six F2P altar ruins, their
                // interior altars + exit portals, and the essence mine
                // (all cache-verified ids and placements — see runecrafting.rs)
                for (obj_id, x, y) in crate::runecrafting::altar_objects()
                    .into_iter()
                    .chain(crate::runecrafting::essence_mine_objects())
                {
                    objects.push(LiveObject {
                        obj_id,
                        position: Position { x, y, plane: 0 },
                        respawn_at: None,
                        restore_id: None,
                    });
                }
                objects
            },
            terrain: None,
            sky,
            tutorial_enabled: false,
            npc_seen: HashMap::new(),
        };
        // Tests (and a cache-less install) can opt into terrain collisions via
        // RS2009_CACHE_DIR; the server wires the real cache dir in
        // `run_with_listeners`.
        if let Ok(dir) = std::env::var("RS2009_CACHE_DIR") {
            if let Some(mut map) = crate::movement::TerrainMap::open(std::path::Path::new(&dir)) {
                map.preload_around(&mut world.npcs, SPAWN);
                world.terrain = Some(map);
            }
        }
        world
    }

    fn tile_flags(&self, pos: Position) -> crate::movement::TileFlags {
        match &self.terrain {
            Some(map) => map.flags(pos.x, pos.y, pos.plane),
            None => OpenWorldMap.flags(pos.x, pos.y, pos.plane),
        }
    }

    // ---- sessions -----------------------------------------------------------

    /// Registers a session channel; returns whether the player was online.
    pub fn attach_session(&mut self, username: &str, sender: SessionSender) -> bool {
        if self.players.contains_key(username) {
            self.rt4_sessions.remove(username);
            self.nearby_sent.remove(username);
            self.resources_sent.remove(username);
            self.sessions.insert(username.to_string(), sender);
            self.social_login(username);
            self.bank_login(username);
            let book = self.players[username].spellbook;
            if book != rs2009_protocol::magic::STANDARD {
                self.send_to(username, &[rs2009_protocol::magic::OPCODE_BOOK, book]);
            }
            let settings = self.players[username].combat_settings;
            if settings != packets::CombatSettings::default() {
                self.send_to(username, &settings.frame());
            }
            true
        } else {
            false
        }
    }

    pub(crate) fn attach_rt4(&mut self, username: &str, sender: SessionSender) {
        if self.attach_session(username, sender) {
            self.rt4_sessions.insert(username.to_string());
        }
    }

    pub fn detach_session(&mut self, username: &str) {
        self.spell_hits.retain(|hit| hit.caster != username);
        self.rt4_sessions.remove(username);
        self.sessions.remove(username);
        self.social_logout(username);
        self.nearby_sent.remove(username);
        self.resources_sent.remove(username);
    }

    /// Queues a frame to every online player.
    pub fn broadcast(&self, frame: &[u8]) {
        for tx in self.sessions.values() {
            let _ = tx.send(frame.to_vec());
        }
    }

    /// Queues a frame to one player (no-op when offline).
    pub fn send_to(&self, username: &str, frame: &[u8]) {
        if let Some(tx) = self.sessions.get(username) {
            let _ = tx.send(frame.to_vec());
        }
    }

    pub fn message(&self, username: &str, text: &str) {
        self.send_to(username, &packets::encode_message(text));
    }

    /// Snapshot of the live NPCs within view radius of `center` on the wire
    /// format. Streaming keeps the client's NPC table small even though the
    /// world holds the full spawn population.
    pub fn npc_list_frame_for(&self, center: Position) -> Vec<u8> {
        const VIEW: i32 = 32;
        let views: Vec<NpcView> = self
            .npcs
            .iter()
            .filter(|n| n.alive() && chebyshev(&n.position, &center) <= VIEW)
            .map(|n| n.view())
            .chain(self.follower_views(center))
            .collect();
        packets::encode_npc_list(&views)
    }

    /// Sends NPC updates for every NPC that has entered a player's view
    /// since the last call, and removes ones that left it.
    pub fn stream_npcs(&mut self) {
        const VIEW: i32 = 32;
        let players: Vec<(String, Position)> = self
            .players
            .iter()
            .map(|(n, p)| (n.clone(), p.position))
            .collect();
        // Collect outbound frames first to avoid borrow conflicts with the
        // per-player seen-sets.
        let mut frames: Vec<(String, Vec<u8>)> = Vec::new();
        for (name, center) in players {
            let visible: Vec<u16> = self
                .npcs
                .iter()
                .filter(|n| n.alive() && chebyshev(&n.position, &center) <= VIEW)
                .map(|n| n.index)
                .collect();
            let seen = self.npc_seen.entry(name.clone()).or_default();
            let mut to_send: Vec<u16> = Vec::new();
            for idx in &visible {
                if seen.insert(*idx) {
                    to_send.push(*idx);
                }
            }
            for idx in to_send {
                if let Some(npc) = self.npcs.iter().find(|n| n.index == idx) {
                    frames.push((name.clone(), packets::encode_npc_update(&npc.view())));
                }
            }
            let visible_set: std::collections::HashSet<u16> = visible.into_iter().collect();
            let stale: Vec<u16> = seen
                .iter()
                .copied()
                .filter(|idx| {
                    !visible_set.contains(idx)
                        && !self.npcs.iter().any(|n| {
                            n.index == *idx
                                && self
                                    .npc_impacts
                                    .retains(n, self.npc_generations.get(idx).copied().unwrap_or(0))
                                && chebyshev(&n.position, &center) <= VIEW
                        })
                })
                .collect();
            for idx in stale {
                seen.remove(&idx);
                frames.push((name.clone(), packets::encode_npc_remove(idx)));
            }
        }
        let online: std::collections::HashSet<String> = self.players.keys().cloned().collect();
        self.npc_seen.retain(|name, _| online.contains(name));
        for (name, frame) in frames {
            self.send_to(&name, &frame);
        }
    }

    /// Snapshot of every ground item on the wire format.
    pub fn ground_item_list_frame(&self) -> Vec<u8> {
        let views: Vec<GroundItemView> = self.ground_items.iter().map(|i| i.view()).collect();
        packets::encode_ground_item_list(&views)
    }

    /// Snapshot of every interactive object on the wire format.
    pub fn object_list_frame(&self) -> Vec<u8> {
        let views: Vec<_> = self
            .objects
            .iter()
            .map(|o| {
                let mut view = o.view();
                if let Some(door) = self.doors.get(&(view.x, view.y, view.plane)) {
                    if door.obj_id == view.obj_id {
                        view.depleted = u8::from(door.open);
                    }
                }
                view
            })
            .collect();
        packets::encode_object_list(&views)
    }

    /// Spawns an item on a tile and broadcasts the spawn to every session.
    pub fn spawn_ground_item(&mut self, item_id: u16, amount: u32, position: Position) {
        self.ground_items.push(GroundItem {
            item_id,
            amount,
            position,
            despawn_at: self.tick_count + GROUND_ITEM_DESPAWN_TICKS,
        });
        let view = GroundItemView {
            x: position.x,
            y: position.y,
            plane: position.plane,
            item_id,
            amount,
        };
        self.broadcast(&packets::encode_ground_item_spawn(&view));
    }

    // ---- ticking -----------------------------------------------------------

    /// One 600 ms tick.
    pub fn step_tick(&mut self) {
        self.tick_count = self.tick_count.wrapping_add(1);
        self.tick_players();
        self.tears_tick();
        for user in self
            .sessions
            .keys()
            .filter(|user| !self.rt4_sessions.contains(*user))
        {
            let (active, ticks, tears, streams) = self
                .tears_view(user)
                .map(|(ticks, tears, streams)| (true, ticks, tears, streams))
                .unwrap_or((false, 0, 0, [0; 9]));
            self.send_to(
                user,
                &packets::TearsView {
                    active,
                    ticks,
                    tears,
                    streams,
                }
                .frame(),
            );
        }

        self.tears_tar_tick();
        self.nature_spirit_tick();
        self.barbarian_spirits_tick();
        self.tick_npcs();
        self.tick_houses();
        self.tick_followers();
        if self.tick_count % 5 == 0 {
            self.stream_npcs();
        }
        self.tick_combat();
        self.tick_ground_items();
        self.tick_objects();
        self.tick_hunter();
        self.tick_skilling();
        self.tick_farming();
        self.tick_trails();
        self.family_tick();
        self.golem_tick();
        self.digsite_tick();
        self.rag_tick();
        self.jungle_tick();
        self.tribal_tick();
        self.barbarian_tick();
        self.witch_tick();
        self.lost_tick();
        self.recruitment_tick();
        self.tick_music();
        self.tick_activities(activities::now());
        self.tick_competitions();
        self.tick_fires();
        self.tick_shops();
        self.tick_capes();
        self.tick_trades();
        self.tick_prayers();
        self.tick_quest_ground_items();
        self.prepare_npc_impacts();
        self.prepare_npc_speech();
        self.stream_players();
        self.stream_resources();
    }

    /// Burns out fires placed by firemaking (removes the object).
    fn tick_fires(&mut self) {
        let tick = self.tick_count;
        let burned_out: Vec<Position> = self
            .fires_started
            .iter()
            .filter(|(_, at)| tick >= *at)
            .map(|(pos, _)| *pos)
            .collect();
        if burned_out.is_empty() {
            return;
        }
        self.fires_started.retain(|(_, at)| tick < *at);
        for pos in burned_out {
            self.objects
                .retain(|o| !(o.obj_id == OBJECT_FIRE && o.position == pos));
            self.broadcast(&packets::encode_object_update(&packets::ObjectView {
                x: pos.x,
                y: pos.y,
                plane: pos.plane,
                obj_id: OBJECT_FIRE,
                depleted: 1,
            }));
        }
    }

    /// Drains prayer points while prayers are active (1 point per 6 ticks
    /// per prayer); deactivates all prayers at 0 points.
    fn tick_prayers(&mut self) {
        if self.tick_count % 6 != 0 {
            return;
        }
        let mut notices: Vec<(String, u8)> = Vec::new();
        for (name, player) in self.players.iter_mut() {
            if player.active_prayers == 0 {
                continue;
            }
            let before = player.prayer_points;
            let drain = player.active_prayers.count_ones() as u8;
            player.prayer_points = player.prayer_points.saturating_sub(drain);
            if before > 0 && player.prayer_points == 0 {
                player.active_prayers = 0;
                notices.push((name.clone(), 0));
            } else if player.prayer_points > 0 && player.prayer_points <= 5 {
                notices.push((name.clone(), player.prayer_points));
            }
        }
        for (name, points) in notices {
            if points == 0 {
                self.message(&name, "You have run out of prayer points.");
            } else {
                self.message(&name, &format!("Prayer points: low ({points})."));
            }
        }
    }

    /// Keeps the quest ground items (eggs, the ghost's skull) on the map:
    /// respawns them (without the initial broadcast) when missing.
    fn tick_quest_ground_items(&mut self) {
        self.plateau_ground_items();
        if self.tick_count % 500 != 499 {
            return;
        }
        let spawns = [
            (ITEM_EGG, 3226u16, 3225u16),
            (ITEM_EGG, 3227, 3226),
            (ITEM_SKULL, 3245, 3195),
        ];
        for (item, x, y) in spawns {
            let exists = self
                .ground_items
                .iter()
                .any(|g| g.item_id == item && g.position.x == x && g.position.y == y);
            if !exists {
                self.spawn_ground_item(item, 1, Position { x, y, plane: 0 });
            }
        }
    }

    /// Regrows depleted objects.
    fn tick_objects(&mut self) {
        let tick = self.tick_count;
        let regrown: Vec<LiveObject> = self
            .objects
            .iter()
            .filter(|o| o.respawn_at.is_some_and(|at| tick >= at))
            .map(|o| LiveObject {
                respawn_at: None,
                ..*o
            })
            .collect();
        if regrown.is_empty() {
            return;
        }
        for obj in self.objects.iter_mut() {
            if obj.respawn_at.is_some_and(|at| tick >= at) {
                obj.respawn_at = None;
                if let Some(restore) = obj.restore_id.take() {
                    obj.obj_id = restore;
                }
            }
        }
        for obj in regrown {
            let view = LiveObject {
                obj_id: obj.restore_id.unwrap_or(obj.obj_id),
                restore_id: None,
                ..obj
            };
            self.broadcast(&packets::encode_object_update(&view.view()));
        }
    }

    /// Advances every player's skilling action: chase to the object, roll
    /// success every few ticks, grant the product + XP, deplete.
    fn tick_skilling(&mut self) {
        let tick = self.tick_count;
        let usernames: Vec<String> = self.players.keys().cloned().collect();
        let mut gem_yields = Vec::new();
        let mut chat: Vec<(String, String)> = Vec::new();
        let mut xp_gains: Vec<(String, usize, f64)> = Vec::new();
        let mut inventory_full: Vec<String> = Vec::new();
        let mut depletions: Vec<LiveObject> = Vec::new();
        let mut player_moves: Vec<(String, Position)> = Vec::new();
        let mut stop_action: Vec<String> = Vec::new();
        let mut panel_updates: Vec<String> = Vec::new();
        let mut tutorial_gather = Vec::new();
        let mut animations = Vec::new();

        for name in usernames {
            let Some(player) = self.players.get_mut(&name) else {
                continue;
            };
            let Some(action) = player.skill_action else {
                continue;
            };
            // the object must still exist, be ready, and be a skilling object
            let Some(obj) = self
                .objects
                .iter()
                .find(|o| o.position == action.target && o.obj_id == action.obj_id)
            else {
                stop_action.push(name.clone());
                continue;
            };
            if !obj.ready() {
                chat.push((name.clone(), "This tree has no more logs left.".into()));
                stop_action.push(name.clone());
                continue;
            }
            let Some(def) = skill_object_def(obj.obj_id) else {
                stop_action.push(name.clone());
                continue;
            };
            // walk to the object first
            let map: &dyn TileMap = match &self.terrain {
                Some(m) => m,
                None => &OpenWorldMap,
            };
            if !crate::movement::crossing_clear(map, player.position, obj.position) {
                if player.freeze_ticks > 0 || self.tick_count < player.stunned_until {
                    continue;
                }
                if let Some(next) = crate::movement::approach(map, player.position, obj.position)
                    .and_then(|path| path.first().copied())
                {
                    player_moves.push((name.clone(), next));
                } else {
                    stop_action.push(name.clone());
                    chat.push((name.clone(), "You can't reach that.".into()));
                }
                continue;
            }
            trails::skill_tick(player);
            // roll on the cooldown
            if player.skilling_cooldown > 0 {
                player.skilling_cooldown -= 1;
                continue;
            }
            player.skilling_cooldown = def.roll_ticks;
            let sequence = match def.tool {
                crate::skilling::TOOL_AXE => 879,     // SkillingTool.BRONZE_AXE
                crate::skilling::TOOL_PICKAXE => 625, // SkillingTool.BRONZE_PICKAXE
                _ => 621,                             // FishingOption.SMALL_NET
            };
            animations.push((name.clone(), sequence));
            let level = player.skills.levels()[def.skill];
            let chance = crate::skilling::success_chance(level, def.req_level);
            if !rand::thread_rng().gen_bool(chance) {
                continue; // try again next roll
            }
            // success: product into the pack
            if !player.add_item(def.product, 1) {
                inventory_full.push(name.clone());
                stop_action.push(name.clone());
                continue;
            }
            chat.push((name.clone(), format!("You get some {}.", def.product_name)));
            if player.tutorial_step.is_some() {
                tutorial_gather.push((name.clone(), def.product));
            }
            xp_gains.push((name.clone(), def.skill, def.xp));
            if def.skill == skill_id::MINING {
                gem_yields.push((name.clone(), def.product));
            }
            panel_updates.push(name.clone());
            if def.respawn_ticks > 0 {
                depletions.push(LiveObject {
                    respawn_at: Some(tick + def.respawn_ticks),
                    ..*obj
                });
                stop_action.push(name.clone());
            }
            // fishing spots never deplete: keep going until the pack fills
        }

        for (name, pos) in player_moves {
            if let Some(player) = self.players.get_mut(&name) {
                if !adventures::tears_of_guthix::step_allowed(player, pos)
                    || !adventures::golem::step_allowed(player, pos)
                    || !adventures::digsite::step_allowed(player, pos)
                    || !adventures::tribal_totem::step_allowed(player, pos)
                {
                    continue;
                }
                player.position = pos;
                self.send_to(&name, &packets::encode_player_pos(pos.x, pos.y, pos.plane));
            }
        }
        for name in stop_action {
            if let Some(player) = self.players.get_mut(&name) {
                player.skill_action = None;
                player.skilling_cooldown = 0;
            }
        }
        for (name, text) in chat {
            self.message(&name, &text);
        }
        for (name, ore) in gem_yields {
            self.family_mining_bonus(&name, ore);
        }
        for name in panel_updates {
            self.send_item_panels(&name);
        }
        for name in inventory_full {
            self.message(&name, "Your pack is too full to hold any more.");
        }
        // deplete: stamp the respawn tick + broadcast the stump
        for mut obj in depletions {
            if let Some(live) = self
                .objects
                .iter_mut()
                .find(|o| o.position == obj.position && o.obj_id == obj.obj_id)
            {
                live.respawn_at = obj.respawn_at;
                obj = *live;
            }
            self.broadcast(&packets::encode_object_update(&obj.view()));
        }
        for (name, sequence) in animations {
            self.play_sequence(&name, sequence);
        }
        for (name, id) in tutorial_gather {
            self.tutorial_event(&name, tutorial::Action::Gather(id));
        }
        for (name, skill, base_xp) in xp_gains {
            let Some(gain) = self.add_player_xp(&name, skill, base_xp) else {
                continue;
            };
            let xp_after = self
                .players
                .get(&name)
                .map(|p| p.skills.xp[skill])
                .unwrap_or(0);
            self.send_to(
                &name,
                &packets::encode_skill_update(
                    skill,
                    self.players[&name].visible_skill_level(skill),
                    xp_after as i32,
                ),
            );
            if gain.level_up {
                let label = crate::SKILL_NAMES.get(skill).copied().unwrap_or("skill");
                self.message(
                    &name,
                    &format!("Congratulations, you just advanced a {label} level."),
                );
            }
        }
    }

    /// Queue an interaction behind a validated path. The action is checked again
    /// on arrival, in case the NPC moved or the object disappeared.
    fn approach_interaction(
        &mut self,
        username: &str,
        target: Position,
        action: Interaction,
        door: Option<u16>,
    ) -> bool {
        if self.tears_locked(username) {
            return true;
        }
        self.tears_moved(username);
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);

        let (Some(map), Some(player)) = (&mut self.terrain, self.players.get_mut(username)) else {
            return false;
        };
        player.cancel_route();
        player.skill_action = None;
        player.combat_target = None;
        let from = player.position;
        if player.tutorial_step == Some(0)
            || (player.tutorial_step.is_some() && !tutorial::on_island(target))
        {
            return true;
        }
        if from.plane != target.plane || chebyshev(&from, &target) > 104 {
            return true;
        }
        map.prepare_route(from, target);
        let path = match door.and_then(|id| map.loc_at(target.x, target.y, target.plane, id)) {
            Some(loc) => crate::movement::approach_door(map, from, target, loc.rotation),
            None => crate::movement::approach(map, from, target),
        };
        let Some(path) = path else {
            self.message(username, "You can't reach that.");
            return true;
        };
        if path.is_empty() {
            return false;
        }
        player.walk_target = path.last().copied();
        player.walk_path = path.into();
        player.on_arrival = Some(action);
        true
    }

    // ---- combat conditions (#75) ------------------------------------------

    /// Applies poison with the given severity. Returns true when the poison
    /// timer was newly started or raised (upstream `applyPoison`).
    pub fn apply_poison(&mut self, username: &str, severity: u16) -> bool {
        let newly = {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            if severity == 0 || player.poison_immunity_ticks > 0 {
                return false;
            }
            if player.poison_severity > severity {
                return false;
            }
            let newly = player.poison_severity == 0;
            player.poison_severity = severity;
            if newly {
                player.poison_ticks = crate::conditions::POISON_INTERVAL;
            }
            newly
        };
        if newly {
            self.message(username, "You have been poisoned.");
        }
        true
    }

    /// Applies disease: 25 hits every 30 ticks (upstream `Disease.kt`).
    pub fn apply_disease(&mut self, username: &str) -> bool {
        {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            if player.disease_hits > 0 {
                return false;
            }
            player.disease_hits = crate::conditions::DISEASE_HITS;
            player.disease_ticks = crate::conditions::DISEASE_INTERVAL;
        }
        self.message(username, "You have become diseased.");
        true
    }

    /// Locks the player's movement for `ticks` (bind/snare/entangle, #75).
    pub fn apply_bind(&mut self, username: &str, ticks: u16) -> bool {
        let newly = {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            let newly = player.freeze_ticks == 0;
            player.freeze_ticks = player.freeze_ticks.max(ticks);
            player.cancel_route();
            newly
        };
        if newly {
            self.message(username, "A magical force stops you from moving!");
        }
        true
    }

    /// Blocks all teleports for `ticks` (teleblock, #75).
    pub fn apply_teleblock(&mut self, username: &str, ticks: u16) -> bool {
        let newly = {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            let newly = player.teleblock_ticks == 0;
            player.teleblock_ticks = player.teleblock_ticks.max(ticks);
            newly
        };
        if newly {
            self.message(username, "You have been teleblocked.");
        }
        true
    }

    /// Handles a player death: keeps the 3 most valuable stacks, drops the
    /// rest at the death tile under a 2-minute gravestone, clears conditions
    /// and respawns the player (#75).
    pub fn kill_player(&mut self, username: &str) {
        self.tears_cancel(username);
        self.nature_spirit_cleanup(username);
        self.family_cleanup(username);
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        self.spell_hits.retain(|hit| hit.caster != username);
        self.leave_competition(username);
        self.dismiss_follower(username);
        self.disarm_special(username);
        let Some(player) = self.players.get(username) else {
            return;
        };
        let death_pos = player.position;
        let respawn = tutorial::respawn(player).unwrap_or_else(|| {
            if player.recruitment_drive.falador_respawn && player.quests.get(&22) == Some(&100) {
                Position {
                    x: 2971,
                    y: 3340,
                    plane: 0,
                }
            } else {
                SPAWN
            }
        });
        let inv_len = player.inventory.len();
        let combined: Vec<(u16, u32)> = player
            .inventory
            .iter()
            .chain(player.equipment.iter())
            .map(|s| (s.id, s.amount))
            .collect();
        let values: Vec<u32> = combined
            .iter()
            .map(|(id, _)| self.item_defs.get(*id).map(|d| d.shop_price).unwrap_or(0))
            .collect();
        let kept = crate::conditions::kept_indices(&values);
        let mut keep_flags = vec![false; combined.len()];
        for idx in kept {
            if let Some(flag) = keep_flags.get_mut(idx) {
                *flag = true;
            }
        }
        let mut inv_new = Vec::new();
        let mut equip_new = Vec::new();
        let mut drops: Vec<(u16, u32)> = Vec::new();
        for (i, (id, amount)) in combined.iter().enumerate() {
            if keep_flags[i] {
                if i < inv_len {
                    inv_new.push(ItemStack {
                        id: *id,
                        amount: *amount,
                    });
                } else {
                    equip_new.push(ItemStack {
                        id: *id,
                        amount: *amount,
                    });
                }
            } else {
                drops.push((*id, *amount));
            }
        }
        let despawn_at = self.tick_count + crate::conditions::GRAVESTONE_TICKS;
        let Some(player) = self.players.get_mut(username) else {
            return;
        };
        player.inventory = inv_new;
        player.equipment = equip_new;
        player.current_hp = player.max_hp();
        player.position = respawn;
        player.cancel_route();
        player.combat_target = None;
        player.skill_action = None;
        player.skilling_cooldown = 0;
        player.stunned_until = 0;
        player.poison_severity = 0;
        player.poison_ticks = 0;
        player.disease_hits = 0;
        player.disease_ticks = 0;
        player.poison_immunity_ticks = 0;
        player.freeze_ticks = 0;
        player.teleblock_ticks = 0;
        player.active_prayers = 0;
        for (item_id, amount) in drops.iter() {
            if rs2009_protocol::adventures::rag_and_bone_man::bone_item(*item_id).is_some() {
                self.rag_ground(username, *item_id, *amount, death_pos);
                continue;
            }
            self.ground_items.push(GroundItem {
                item_id: *item_id,
                amount: *amount,
                position: death_pos,
                despawn_at,
            });
            self.broadcast(&packets::encode_ground_item_spawn(&GroundItemView {
                x: death_pos.x,
                y: death_pos.y,
                plane: death_pos.plane,
                item_id: *item_id,
                amount: *amount,
            }));
        }
        self.message(username, "Oh dear, you are dead!");
        if !drops.is_empty() {
            self.message(
                username,
                "Because of your current gravestone, you have 2 minutes to get your items back.",
            );
        }
        self.send_to(
            username,
            &packets::encode_player_pos(respawn.x, respawn.y, respawn.plane),
        );
        self.send_item_panels(username);
        self.update_darkness(username);
    }

    /// Moves the player to a course/shortcut destination without the
    /// teleport flavour message (#66).
    fn move_player_to(&mut self, username: &str, pos: Position) {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return;
        }

        if let Some(player) = self.players.get_mut(username) {
            player.walk_target = None;
            player.combat_target = None;
            player.skill_action = None;
            player.skilling_cooldown = 0;
            player.walk_path.clear();
            player.position = pos;
        }
        self.send_to(
            username,
            &packets::encode_player_pos(pos.x, pos.y, pos.plane),
        );
        self.update_darkness(username);
    }

    /// Crosses one Gnome Stronghold course obstacle (#66,
    /// `GnomeStrongholdCourse.kt`).
    fn cross_course_obstacle(&mut self, username: &str, obj_id: u16) -> bool {
        let Some(obstacle) = crate::agility::course_obstacle(obj_id) else {
            return false;
        };
        let Some(from) = self.players.get(username).map(|p| p.position) else {
            return false;
        };
        let Some(dest) = crate::agility::course_destination(obj_id, from) else {
            return false;
        };
        if !obstacle.start_msg.is_empty() {
            self.message(username, obstacle.start_msg);
        }
        self.play_sequence(username, obstacle.anim);
        self.move_player_to(username, dest);
        if !obstacle.end_msg.is_empty() {
            self.message(username, obstacle.end_msg);
        }
        self.add_player_xp(username, skill_id::AGILITY, obstacle.xp);
        // flag the obstacle and award the 39 XP lap bonus on the last one
        let mut lap_done = false;
        if let Some(player) = self.players.get_mut(username) {
            player.course_flags |= 1 << obstacle.index;
            if obstacle.index == 6
                && player.course_flags & crate::agility::GNOME_LAP_MASK
                    == crate::agility::GNOME_LAP_MASK
            {
                player.course_flags = 0;
                player.agility_laps = player.agility_laps.saturating_add(1);
                lap_done = true;
            }
        }
        if lap_done {
            self.add_player_xp(username, skill_id::AGILITY, crate::agility::GNOME_LAP_XP);
        }
        true
    }

    /// Uses an Agility shortcut (#66, upstream `AgilityShortcut`).
    fn use_agility_shortcut(
        &mut self,
        username: &str,
        shortcut: &'static crate::agility::Shortcut,
        object: Position,
    ) -> bool {
        let Some(player) = self.players.get(username) else {
            return false;
        };
        let level = player.skills.levels()[skill_id::AGILITY];
        let from = player.position;
        if level < shortcut.level {
            self.message(username, &crate::agility::level_message(shortcut.level));
            return true;
        }
        let dest = crate::agility::shortcut_destination(shortcut, from, object);
        self.play_sequence(username, shortcut.anim);
        self.move_player_to(username, dest);
        if shortcut.xp > 0.0 {
            self.add_player_xp(username, skill_id::AGILITY, shortcut.xp);
        }
        true
    }

    /// Pickpockets an NPC (#70, upstream `ThievingListeners`).
    pub fn pickpocket(&mut self, username: &str, index: u16) -> bool {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        if self.troll_pickpocket(username, index) {
            return true;
        }
        let Some(npc) = self.npcs.iter().find(|n| n.index == index && n.alive()) else {
            return false;
        };
        let (npc_id, npc_pos) = (npc.npc_id, npc.position);
        let Some(def) = crate::thieving::pickpocket_for(npc_id) else {
            return false;
        };
        let tick = self.tick_count;
        let (pos, level) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            (player.position, player.skills.levels()[skill_id::THIEVING])
        };
        if pos.plane != npc_pos.plane || chebyshev(&pos, &npc_pos) > 2 {
            self.message(username, "You need to get closer to do that.");
            return true;
        }
        if tick
            < self
                .players
                .get(username)
                .map(|p| p.stunned_until)
                .unwrap_or(0)
        {
            return true;
        }
        let (in_combat, has_space) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            (player.combat_target.is_some(), player.inventory.len() < 28)
        };
        if in_combat {
            self.message(username, "You can't pickpocket while in combat.");
            return true;
        }
        if level < def.level {
            self.message(
                username,
                &format!("You need a Thieving level of {} to do that.", def.level),
            );
            return true;
        }
        if !has_space {
            self.message(
                username,
                "You don't have enough inventory space to do that.",
            );
            return true;
        }
        self.play_sequence(username, 881); // PICKPOCKET_ANIM
        let success = {
            let chance = crate::thieving::success_chance(def.low, def.high, level);
            rand::thread_rng().gen_bool(chance)
        };
        if !success {
            // failed pickpocket: stun + damage, like upstream manualHit
            let hit = {
                let mut rng = rand::thread_rng();
                rng.gen_range(def.stun_min..=def.stun_max.max(def.stun_min)) as i32
            };
            let mut died = false;
            if let Some(player) = self.players.get_mut(username) {
                player.current_hp -= hit;
                player.stunned_until = tick + def.stun_ticks;
                player.cancel_route();
                player.skill_action = None;
                player.combat_target = None;
                if player.current_hp <= 0 {
                    died = true;
                }
            }
            if died {
                self.kill_player(username);
            }
            return true;
        }
        let (item_id, amount) = {
            let mut rng = rand::thread_rng();
            crate::thieving::roll_loot(def.loot, &mut rng)
        };
        let added = {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            player.add_item(item_id, amount)
        };
        if !added {
            self.message(
                username,
                "You don't have enough inventory space to do that.",
            );
            return true;
        }
        self.add_player_xp(username, skill_id::THIEVING, def.xp);
        self.send_item_panels(username);
        true
    }

    /// Steals one item from a market stall (#70, upstream `StallThiefPulse`).
    fn steal_from_stall(&mut self, username: &str, x: u16, y: u16, obj_id: u16) -> bool {
        let Some(stall) = crate::thieving::stall_for(obj_id) else {
            return false;
        };
        let tick = self.tick_count;
        let Some(plane) = self.players.get(username).map(|p| p.position.plane) else {
            return false;
        };
        let (level, in_combat, full) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            (
                player.skills.levels()[skill_id::THIEVING],
                player.combat_target.is_some(),
                player.inventory.len() >= 28,
            )
        };
        if in_combat {
            self.message(
                username,
                "You cant steal from the market stall during combat!",
            );
            return true;
        }
        if level < stall.level {
            self.message(
                username,
                &format!(
                    "You need to be level {} to steal from the {}.",
                    stall.level, stall.display
                ),
            );
            return true;
        }
        if full {
            self.message(username, "You don't have enough inventory space.");
            return true;
        }
        // the stall starts empty and refills after its delay
        let empty_id = crate::thieving::empty_stall_id(stall, obj_id);
        if let Some(obj) = self
            .objects
            .iter_mut()
            .find(|o| o.position.x == x && o.position.y == y && o.position.plane == plane)
        {
            obj.obj_id = empty_id;
            obj.restore_id = Some(obj_id);
            obj.respawn_at = Some(tick + stall.delay.max(1));
            let view = obj.view();
            self.broadcast(&packets::encode_object_update(&view));
        }
        self.play_sequence(username, 832); // StallThiefPulse ANIMATION
        if stall.name != "CANDLES" {
            self.message(
                username,
                &format!(
                    "You attempt to steal some {} from the {}",
                    stall.msg_item, stall.display
                ),
            );
        }
        let reward = {
            let mut rng = rand::thread_rng();
            let idx = rng.gen_range(0..stall.rewards.len());
            stall.rewards[idx]
        };
        let added = self
            .players
            .get_mut(username)
            .map(|p| p.add_item(reward, 1))
            .unwrap_or(false);
        if !added {
            self.message(username, "You don't have enough inventory space.");
            return true;
        }
        self.add_player_xp(username, skill_id::THIEVING, stall.xp);
        self.send_item_panels(username);
        if stall.name != "CANDLES" {
            let name = item_name(reward).to_lowercase();
            let article = if name.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an"
            } else {
                "a"
            };
            self.message(
                username,
                &format!("You steal {} {} from the {}.", article, name, stall.display),
            );
        }
        true
    }

    /// Searches a thievable chest for traps and takes its loot (#70,
    /// upstream `ThievableChestPlugin`).
    fn search_chest(&mut self, username: &str, x: u16, y: u16, obj_id: u16) -> bool {
        let Some(chest) = crate::thieving::chest_for(obj_id) else {
            return false;
        };
        let tick = self.tick_count;
        let Some(plane) = self.players.get(username).map(|p| p.position.plane) else {
            return false;
        };
        let (level, full) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            (
                player.skills.levels()[skill_id::THIEVING],
                player.inventory.len() >= 28,
            )
        };
        if level < chest.level {
            self.play_sequence(username, 536);
            self.message(username, "You search the chest for traps.");
            self.message(username, "You find nothing.");
            return true;
        }
        if full {
            self.message(username, "Not enough inventory space.");
            return true;
        }
        self.play_sequence(username, 536);
        self.message(username, "You find a trap on the chest...");
        self.message(username, "You disable the trap.");
        self.message(username, "You open the chest.");
        let mut any = false;
        if let Some(player) = self.players.get_mut(username) {
            for (item_id, amount) in chest.rewards {
                if player.add_item(*item_id, *amount) {
                    any = true;
                }
            }
        }
        if !any {
            self.message(username, "Not enough inventory space.");
            return true;
        }
        self.message(username, "You find treasure inside!");
        self.add_player_xp(username, skill_id::THIEVING, chest.xp);
        self.send_item_panels(username);
        if let Some(obj) = self
            .objects
            .iter_mut()
            .find(|o| o.position.x == x && o.position.y == y && o.position.plane == plane)
        {
            obj.obj_id = crate::thieving::OPEN_CHEST_ID;
            obj.restore_id = Some(obj_id);
            obj.respawn_at = Some(tick + chest.respawn.max(1));
            let view = obj.view();
            self.broadcast(&packets::encode_object_update(&view));
        }
        true
    }

    /// Starts a skilling action on the object at a tile (click).
    pub fn object_action(&mut self, username: &str, x: u16, y: u16) -> bool {
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        if let Some(p) = self.players.get_mut(username) {
            p.jungle_search = None;
        }
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        if let Some(p) = self
            .players
            .get(username)
            .filter(|p| p.tears_session.is_some())
        {
            let pos = Position {
                x,
                y,
                plane: p.position.plane,
            };
            if let Some(id) = self
                .objects
                .iter()
                .find(|o| o.position == pos)
                .map(|o| o.obj_id)
            {
                self.tears_object(username, id, pos);
            }
            return true;
        }

        if let Some(p) = self.players.get_mut(username) {
            p.pending_travel = None;
            p.pending_farm = None;
        }
        let Some(plane) = self.players.get(username).map(|p| p.position.plane) else {
            return false;
        };
        if self.house_action(username, x, y) {
            return true;
        }
        // ---- interactive quest/skill objects (#44 #45) ----------------------
        let obj_here = self
            .objects
            .iter()
            .find(|o| {
                o.position.x == x && o.position.y == y && o.position.plane == plane && o.ready()
            })
            .map(|o| (o.obj_id, o.position.plane));
        if self.objects.iter().any(|o| {
            o.position == (Position { x, y, plane })
                && o.restore_id.is_some_and(|id| {
                    rs2009_protocol::adventures::jungle_potion::HERBS
                        .iter()
                        .any(|h| h.object.id == id)
                })
        }) {
            self.message(
                username,
                "There are no herbs left here. Wait for them to regrow.",
            );
            return true;
        }
        // looted stalls and chests show their empty/open form (#70)
        let depleted_restore = self
            .objects
            .iter()
            .find(|o| {
                o.position.x == x && o.position.y == y && o.position.plane == plane && !o.ready()
            })
            .and_then(|o| o.restore_id);
        if let Some(full_id) = depleted_restore {
            if crate::thieving::stall_for(full_id).is_some() {
                self.message(username, "The stall is empty.");
                return true;
            }
            if crate::thieving::chest_for(full_id).is_some() {
                self.message(
                    username,
                    "It looks like this chest has already been looted.",
                );
                return true;
            }
        }
        if let Some((obj_id, _)) = obj_here {
            if self.tears_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self
                .players
                .get(username)
                .is_some_and(|p| p.tears_session.is_some())
            {
                return true;
            }
            if self.kandarin_unlock_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.barbarian_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.rag_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.tribal_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.curse_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.digsite_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.golem_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            self.golem_cleanup(username);
            self.digsite_cleanup(username);
            self.rag_cleanup(username);
            self.tribal_cleanup(username);
            self.barbarian_cleanup(username);
            if self.nature_spirit_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.jungle_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.family_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.priest_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.recruitment_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.troll_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.heroes_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.lost_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.gertrude_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.witch_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if self.plateau_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            if crate::thieving::stall_for(obj_id).is_some() {
                return self.steal_from_stall(username, x, y, obj_id);
            }
            if crate::thieving::chest_for(obj_id).is_some() {
                return self.search_chest(username, x, y, obj_id);
            }
            if crate::agility::course_obstacle(obj_id).is_some() {
                return self.cross_course_obstacle(username, obj_id);
            }
            if let Some(shortcut) = crate::agility::shortcut_for(obj_id) {
                return self.use_agility_shortcut(username, shortcut, Position { x, y, plane });
            }
        }
        if let Some((obj_id, plane)) = obj_here {
            if self.approach_interaction(
                username,
                Position { x, y, plane },
                Interaction::Object(x, y),
                (tutorial::is_door(obj_id) || DOOR_IDS.contains(&obj_id)).then_some(obj_id),
            ) {
                return true;
            }
            if self.tutorial_object(username, obj_id, Position { x, y, plane }) {
                return true;
            }
            let pos = Position { x, y, plane };
            if obj_id == 9398 {
                self.bank_control(username, rs2009_protocol::bank::Control::DepositBox);
                self.send_to(username, &[packets::OPCODE_OPEN_BANK]);
                return true;
            }
            if self.adventure_route(username, obj_id, pos) {
                return true;
            }
            if self.adventure_event(username, Kind::Inspect, obj_id, pos, 0) {
                return true;
            }
            if obj_id != OBJECT_FURNACE && rs2009_protocol::adventures::scenery(obj_id).is_some() {
                self.message(username, "Nothing here relates to your current objectives.");
                return true;
            }
            if self.town_service(username, obj_id, pos) {
                return true;
            }
            if self.magic_scenery(username, obj_id) {
                return true;
            }
            if self.hunter_scenery(username, obj_id, pos) {
                return true;
            }
            if self.house_portal(username, obj_id, pos) {
                return true;
            }
            if self.competition_board(username, obj_id) {
                return true;
            }
            if self.shooting_star(username, obj_id, pos) {
                return true;
            }
            if self.arena_object(username, obj_id) {
                return true;
            }
            if self.skilling_game_object(username, obj_id) {
                return true;
            }
            if self.summoning_obelisk(username, obj_id, pos) {
                return true;
            }
            if self.climb_slayer(username, obj_id, pos) {
                return true;
            }
            if self.farm_object(username, obj_id, pos) {
                return true;
            }
            if travel::scenery().any(|entry| entry == (obj_id, pos)) {
                return self.start_travel(username, 0, pos);
            }
            match obj_id {
                OBJECT_WHEAT => {
                    let Some(player) = self.players.get_mut(username) else {
                        return false;
                    };
                    if player.add_item(ITEM_GRAIN, 1) {
                        self.message(username, "You pick some grain.");
                        self.send_item_panels(username);
                    } else {
                        self.message(username, "Your pack is full.");
                    }
                    return true;
                }
                OBJECT_HOPPER => {
                    let Some(player) = self.players.get_mut(username) else {
                        return false;
                    };
                    if player.count_item(ITEM_GRAIN) > 0 && player.count_item(1931) > 0 {
                        remove_items(player, ITEM_GRAIN, 1);
                        remove_items(player, 1931, 1); // empty pot
                        let _ = player.add_item(ITEM_FLOUR, 1);
                        self.message(username, "You grind the grain into a pot of flour.");
                        self.send_item_panels(username);
                    } else {
                        self.message(
                            username,
                            "You need grain and an empty pot to use the hopper.",
                        );
                    }
                    return true;
                }
                OBJECT_SPINNING_WHEEL => {
                    let outcome = {
                        let Some(player) = self.players.get_mut(username) else {
                            return false;
                        };
                        let wool = player.count_item(ITEM_WOOL);
                        if wool == 0 {
                            None
                        } else {
                            remove_items(player, ITEM_WOOL, 1);
                            let balls = player.add_item(ITEM_SPUN_WOOL, 1);
                            if balls {
                                Some("You spin the wool into a ball.".to_string())
                            } else {
                                Some("Your pack is full.".to_string())
                            }
                        }
                    };
                    if let Some(msg) = outcome {
                        self.message(username, &msg);
                        self.send_item_panels(username);
                        self.add_player_xp(username, skill_id::CRAFTING, 2.5);
                    } else {
                        self.message(username, "You have no wool to spin.");
                    }
                    return true;
                }
                OBJECT_FURNACE => {
                    if self.family_furnace(username) {
                        return true;
                    }
                    let outcome = {
                        let Some(player) = self.players.get_mut(username) else {
                            return false;
                        };
                        smelt_backpack(player)
                    };
                    if let Some(msg) = outcome {
                        self.message(username, &msg);
                        self.send_item_panels(username);
                        self.add_player_xp(username, skill_id::SMITHING, 6.5);
                    } else {
                        self.message(username, "You have no eligible ores to smelt.");
                    }
                    let _ = plane;
                    return true;
                }
                OBJECT_ANVIL => {
                    if self.tears_smith(username) {
                        return true;
                    }
                    if self.plateau_smith_menu(username, Position { x, y, plane }) {
                        return true;
                    }
                    let outcome = {
                        let Some(player) = self.players.get_mut(username) else {
                            return false;
                        };
                        let bars = player.count_item(ITEM_BRONZE_BAR);
                        let msg = smith_backpack(player);
                        (msg, player.count_item(ITEM_BRONZE_BAR) < bars)
                    };
                    if let (Some(msg), made) = outcome {
                        self.message(username, &msg);
                        self.send_item_panels(username);
                        if made {
                            self.add_player_xp(username, skill_id::SMITHING, 12.5);
                        }
                    }
                    return true;
                }
                OBJECT_RANGE | OBJECT_FIRE => {
                    if self.heroes_cook(username) {
                        return true;
                    }
                    if obj_id == OBJECT_FIRE
                        && self
                            .players
                            .get(username)
                            .is_some_and(|p| matches!(p.tutorial_step, Some(14 | 15)))
                    {
                        if let Some(slot) = self.players[username]
                            .inventory
                            .iter()
                            .position(|i| i.id == 317)
                        {
                            return self.cook_from_pack(username, slot as u8);
                        }
                    }
                    let outcome = {
                        let Some(player) = self.players.get_mut(username) else {
                            return false;
                        };
                        cook_backpack(player, obj_id == OBJECT_RANGE)
                    };
                    let (msg, xp, cooked) = outcome;
                    self.message(username, &msg);
                    self.send_item_panels(username);
                    self.add_player_xp(username, skill_id::COOKING, xp);
                    if cooked {
                        self.diary_event(username, diary::Event::Cook);
                    }
                    return true;
                }
                id if crate::runecrafting::ruin_def(id).is_some() => {
                    let def = crate::runecrafting::ruin_def(id).unwrap();
                    // talisman gate: the ruins only yield to the attuned
                    // talisman in the pack (Rune Mysteries' reward)
                    let has_talisman = {
                        let Some(player) = self.players.get(username) else {
                            return false;
                        };
                        player.count_item(def.talisman) > 0
                    };
                    if !has_talisman {
                        self.message(
                            username,
                            "You can't find a way in. Perhaps the talisman is the key...",
                        );
                        return true;
                    }
                    self.teleport_player(
                        username,
                        def.interior_pos.0,
                        def.interior_pos.1,
                        "You feel a powerful force take hold of you...",
                    );
                    return true;
                }
                id if crate::runecrafting::altar_def(id).is_some() => {
                    let def = crate::runecrafting::altar_def(id).unwrap();
                    self.craft_runes(username, def);
                    return true;
                }
                id if crate::runecrafting::portal_def(id).is_some() => {
                    let def = crate::runecrafting::portal_def(id).unwrap();
                    self.teleport_player(
                        username,
                        def.exit_pos.0,
                        def.exit_pos.1,
                        "You step through the portal and find yourself outside the ruins.",
                    );
                    return true;
                }
                crate::runecrafting::OBJECT_RUNE_ESSENCE_ROCK => {
                    // essence mining: a pickaxe, an instant chunk, no XP —
                    // the real 2009 behaviour
                    let has_pickaxe = {
                        let Some(player) = self.players.get(username) else {
                            return false;
                        };
                        player
                            .inventory
                            .iter()
                            .chain(player.equipment.iter())
                            .any(|s| s.id == crate::skilling::TOOL_PICKAXE)
                    };
                    if !has_pickaxe {
                        self.message(username, "You need a pickaxe to mine the essence.");
                        return true;
                    }
                    let gained = {
                        let Some(player) = self.players.get_mut(username) else {
                            return false;
                        };
                        player.add_item(crate::runecrafting::ITEM_RUNE_ESSENCE, 1)
                    };
                    if gained {
                        self.message(username, "You mine some rune essence.");
                        self.send_item_panels(username);
                    } else {
                        self.message(username, "Your pack is full.");
                    }
                    return true;
                }
                crate::runecrafting::OBJECT_RUNE_ESSENCE_PORTAL => {
                    self.teleport_player(
                        username,
                        crate::runecrafting::SEDRIDOR_BASEMENT.0,
                        crate::runecrafting::SEDRIDOR_BASEMENT.1,
                        "You step through the portal and land back in the Wizards' Tower.",
                    );
                    return true;
                }
                id if DOOR_IDS.contains(&id) || tutorial::is_door(id) => {
                    return self.toggle_door(username, x, y, plane);
                }
                _ => {}
            }
        }
        let Some(player) = self.players.get(username) else {
            return false;
        };
        let Some(obj) = self.objects.iter().find(|o| {
            o.position.x == x && o.position.y == y && o.position.plane == plane && o.ready()
        }) else {
            return false;
        };
        let Some(def) = skill_object_def(obj.obj_id) else {
            return false;
        };
        // tool gate: pack or worn
        let has_tool = player
            .inventory
            .iter()
            .chain(player.equipment.iter())
            .any(|s| s.id == def.tool);
        if !has_tool {
            self.message(username, &format!("You need {} to do that.", def.tool_name));
            return true; // handled: no action starts
        }
        // level gate
        let level = player.skills.levels()[def.skill];
        if level < def.req_level {
            let label = crate::SKILL_NAMES
                .get(def.skill)
                .copied()
                .unwrap_or("skill");
            self.message(
                username,
                &format!("You need {label} level {} to do that.", def.req_level),
            );
            return true;
        }
        let Some(player) = self.players.get_mut(username) else {
            return false;
        };
        let obj_id = obj.obj_id;
        player.skill_action = Some(SkillAction {
            obj_id: obj.obj_id,
            target: obj.position,
        });
        player.skilling_cooldown = 0;
        player.cancel_route();
        player.combat_target = None;
        self.message(username, def.verb);
        self.tutorial_event(
            username,
            tutorial::Action::Scenery(if obj_id == crate::skilling::OBJECT_FISHING_SPOT {
                952
            } else {
                obj_id
            }),
        );
        true
    }

    /// Removes ground items past their despawn tick.
    fn tick_ground_items(&mut self) {
        let tick = self.tick_count;
        let expired: Vec<GroundItem> = self
            .ground_items
            .iter()
            .filter(|i| tick >= i.despawn_at)
            .copied()
            .collect();
        if expired.is_empty() {
            return;
        }
        self.ground_items.retain(|i| tick < i.despawn_at);
        for item in expired {
            self.broadcast(&packets::encode_ground_item_remove(
                item.position.x,
                item.position.y,
                item.item_id,
            ));
        }
    }

    fn tick_players(&mut self) {
        let tick = self.tick_count;
        let mut arrivals = Vec::new();
        let mut moved: Vec<(String, Position)> = Vec::new();
        let mut energy_frames: Vec<(String, u8)> = Vec::new();
        let mut condition_msgs: Vec<(String, String)> = Vec::new();
        let mut condition_deaths: Vec<String> = Vec::new();
        for (name, player) in self.players.iter_mut() {
            // energy + hp regen
            let before = player.run_energy;
            player.energy_tick(tick);
            if player.run_energy != before {
                energy_frames.push((name.clone(), player.run_energy));
            }
            if tick % 30 == 0 && player.current_hp < player.max_hp() {
                let heal = if capes::grants(&player.equipment, skill_id::HITPOINTS) {
                    2
                } else {
                    1
                };
                player.current_hp = (player.current_hp + heal).min(player.max_hp());
            }
            if player.combat_cooldown > 0 {
                player.combat_cooldown -= 1;
            }

            if tick % 50 == 0 && player.combat_settings.energy < 100 {
                player.combat_settings.energy = (player.combat_settings.energy + 10).min(100);
                if let Some(tx) = self.sessions.get(name) {
                    let _ = tx.send(player.combat_settings.frame().to_vec());
                }
            }

            // poison immunity timer (#75)
            if player.poison_immunity_ticks > 0 {
                player.poison_immunity_ticks -= 1;
                if player.poison_immunity_ticks == 0 {
                    condition_msgs.push((
                        name.clone(),
                        "Your poison immunity has expired.".to_string(),
                    ));
                }
            }
            // poison timer: 30 ticks, damage from the current severity then
            // severity drops by one (#75, upstream Poison.kt)
            if player.poison_severity > 0 {
                if player.poison_ticks <= 1 {
                    let dmg = crate::conditions::poison_damage(player.poison_severity);
                    player.current_hp -= dmg;
                    player.poison_severity -= 1;
                    if player.poison_severity == 0 {
                        player.poison_ticks = 0;
                        condition_msgs.push((name.clone(), "The poison has worn off.".to_string()));
                    } else {
                        player.poison_ticks = crate::conditions::POISON_INTERVAL;
                    }
                    if player.current_hp <= 0 {
                        condition_deaths.push(name.clone());
                        continue;
                    }
                } else {
                    player.poison_ticks -= 1;
                }
            }
            // disease timer: 25 hits, 1..=4 damage + random skill drain
            if player.disease_hits > 0 {
                if player.disease_ticks <= 1 {
                    let mut rng = rand::thread_rng();
                    let dmg = rng.gen_range(1..=4i32);
                    player.current_hp -= dmg;
                    let mut skill = rng.gen_range(0..24usize);
                    if skill == 3 {
                        skill = 2; // disease never drains Hitpoints
                    }
                    player.skills.drain_level(skill, dmg as u8);
                    player.disease_hits -= 1;
                    if player.disease_hits == 0 {
                        player.disease_ticks = 0;
                        condition_msgs
                            .push((name.clone(), "The disease has wore off.".to_string()));
                    } else {
                        player.disease_ticks = crate::conditions::DISEASE_INTERVAL;
                    }
                    if player.current_hp <= 0 {
                        condition_deaths.push(name.clone());
                        continue;
                    }
                } else {
                    player.disease_ticks -= 1;
                }
            }
            if player.teleblock_ticks > 0 {
                player.teleblock_ticks -= 1;
            }

            // a failed pickpocket stuns the player for a few ticks (#70)
            if tick < player.stunned_until {
                player.cancel_route();
                continue;
            }
            // bind/snare/entangle locks movement (#75)
            if player.freeze_ticks > 0 {
                player.freeze_ticks -= 1;
                player.cancel_route();
                continue;
            }
            // movement: follow the precomputed A* path, 1-2 tiles per tick
            let mut steps = if player.running { 2 } else { 1 };
            while steps > 0 {
                if player.running && player.run_energy == 0 {
                    player.running = false;
                }
                let Some(next) = player.walk_path.front().copied() else {
                    player.walk_target = None;
                    break;
                };
                if next == player.position {
                    player.walk_path.pop_front();
                    continue;
                }
                // re-validate (the world may have changed since planning)
                // disjoint field borrows: terrain (immutable) vs players (mutable)
                let ok = if let Some(map) = construction::inside(player) {
                    crate::movement::step_allowed(&map, player.position, next)
                } else if rs2009_protocol::construction::private_region(next.x, next.y) {
                    false
                } else {
                    match &self.terrain {
                        Some(map) => crate::movement::step_allowed(map, player.position, next),
                        None => crate::movement::step_allowed(&OpenWorldMap, player.position, next),
                    }
                };
                if !ok
                    || (!adventures::tears_of_guthix::step_allowed(player, next)
                        || !adventures::golem::step_allowed(player, next)
                        || !adventures::digsite::step_allowed(player, next)
                        || !adventures::tribal_totem::step_allowed(player, next))
                {
                    player.cancel_route();
                    break;
                }
                if player.running {
                    player.drain_run_energy(1);
                }
                player.walk_path.pop_front();
                player.position = next;
                moved.push((name.clone(), player.position));
                if player.walk_path.is_empty() {
                    player.walk_target = None;
                    if let Some(action) = player.on_arrival.take() {
                        arrivals.push((name.clone(), action));
                    }
                }
                steps -= 1;
            }
        }
        let mut overlay_frames: Vec<(String, u8)> = Vec::new();
        for (name, player) in self.players.iter_mut() {
            if let Some(overlay) = crate::lights::sync(
                &mut player.dark_overlay,
                player.position,
                &player.inventory,
                &player.equipment,
            ) {
                overlay_frames.push((name.clone(), overlay));
            }
        }
        for (name, pos) in moved {
            self.diary_event(&name, diary::Event::Walk(pos));
            self.plateau_walk(&name, pos);
            self.send_to(&name, &packets::encode_player_pos(pos.x, pos.y, pos.plane));
        }
        for (name, action) in arrivals {
            match action {
                Interaction::Talk(index) => self.talk_to(&name, index),
                Interaction::CapeShop(index) => self.cape_shop(&name, index),
                Interaction::Object(x, y) => self.object_action(&name, x, y),
            };
        }
        for (name, overlay) in overlay_frames {
            self.send_to(&name, &packets::encode_overlay(overlay));
        }
        for (name, energy) in energy_frames {
            self.send_to(&name, &packets::encode_run_energy(energy));
        }
        for (name, text) in condition_msgs {
            self.message(&name, &text);
        }
        condition_deaths.sort();
        condition_deaths.dedup();
        for name in condition_deaths {
            self.kill_player(&name);
        }
    }

    fn tick_npcs(&mut self) {
        let tick = self.tick_count;
        let player_positions: Vec<Position> = self.players.values().map(|p| p.position).collect();
        let mut updates: Vec<(NpcView,)> = Vec::new();
        self.hexes.retain(|_, hex| hex.active(tick));
        let mut poison_deaths = Vec::new();
        let mut npc_events = Vec::new();
        for npc in self.npcs.iter_mut() {
            if let Some(at) = npc.respawn_at {
                if tick >= at
                    && !self.npc_impacts.retains(
                        npc,
                        self.npc_generations.get(&npc.index).copied().unwrap_or(0),
                    )
                {
                    self.hexes.remove(&npc.index);
                    *self.npc_generations.entry(npc.index).or_default() += 1;
                    npc.respawn_at = None;
                    npc.hp = npc.max_hp();
                    npc.poison_ticks = 0;
                    npc.poison_severity = 0;
                    npc.poison_owner = None;
                    npc.position = npc.spawn;
                    npc.target = None;
                    updates.push((npc.view(),));
                }
                continue;
            }
            // Only tick NPCs near a player; the full population still
            // respawns above, but wander + broadcasts stay cheap.
            if player_positions.is_empty()
                || !player_positions
                    .iter()
                    .any(|p| chebyshev(p, &npc.position) <= 48)
            {
                continue;
            }
            // poison timer on the NPC (#75): same 30-tick severity rule
            if npc.poison_severity > 0 {
                if npc.poison_ticks <= 1 {
                    let owner = self
                        .players
                        .values()
                        .find(|p| Some(p.uid) == npc.poison_owner);
                    let allowed = npc.npc_id != 667
                        || owner.is_some_and(|p| {
                            p.crest_trial.npc == Some(npc.index)
                                && p.crest_trial.mask == 15
                                && p.current_hp > 0
                                && adventures::family_crest::in_cave(p.position)
                        });
                    let dmg = if allowed {
                        crate::conditions::poison_damage(npc.poison_severity)
                    } else {
                        0
                    };
                    let dmg = dmg.min(i32::from(npc.hp.max(0)));
                    npc.hp -= dmg as i16;
                    npc_audio::hit(
                        &mut npc_events,
                        npc,
                        self.npc_generations.get(&npc.index).copied().unwrap_or(0),
                        dmg as u32,
                        true,
                    );
                    npc.poison_severity -= 1;
                    if npc.poison_severity == 0 {
                        npc.poison_ticks = 0;
                    } else {
                        npc.poison_ticks = crate::conditions::POISON_INTERVAL;
                    }
                    if npc.hp <= 0 {
                        npc_audio::death(
                            &mut npc_events,
                            npc,
                            self.npc_generations.get(&npc.index).copied().unwrap_or(0),
                        );
                        npc.hp = 0;
                        npc.respawn_at = Some(tick + 16);
                        *self.npc_generations.entry(npc.index).or_default() += 1;
                        npc.target = None;
                        poison_deaths.push((
                            npc.npc_id,
                            npc.position,
                            npc.poison_owner.take(),
                            npc.index,
                            self.npc_generations
                                .get(&npc.index)
                                .copied()
                                .unwrap_or(0)
                                .wrapping_sub(1),
                        ));
                        continue;
                    }
                    updates.push((npc.view(),));
                    continue;
                } else {
                    npc.poison_ticks -= 1;
                }
            }
            if npc.target.is_some()
                || self
                    .hexes
                    .get(&npc.index)
                    .is_some_and(|h| h.frozen_until > tick)
            {
                continue;
            }
            if npc.wander_cooldown > 0 {
                npc.wander_cooldown -= 1;
                continue;
            }
            npc.wander_cooldown = rand::thread_rng().gen_range(4..12);
            let dx = rand::thread_rng().gen_range(-1i32..=1);
            let dy = rand::thread_rng().gen_range(-1i32..=1);
            if dx == 0 && dy == 0 {
                continue;
            }
            let next = Position {
                x: (npc.position.x as i32 + dx) as u16,
                y: (npc.position.y as i32 + dy) as u16,
                plane: npc.position.plane,
            };
            let too_far = (next.x as i32 - npc.spawn.x as i32).abs() > npc.wander_radius as i32
                || (next.y as i32 - npc.spawn.y as i32).abs() > npc.wander_radius as i32;
            if too_far || next.x < 3000 || next.y < 3000 {
                continue;
            }
            // disjoint field borrows: terrain vs npcs
            if self
                .terrain
                .as_ref()
                .is_none_or(|map| crate::movement::step_allowed(map, npc.position, next))
            {
                npc.position = next;
                updates.push((npc.view(),));
            }
        }
        self.emit_npc_events(&mut npc_events);
        for (npc_id, pos, owner, index, generation) in poison_deaths {
            if let Some(name) = owner.and_then(|id| {
                self.players
                    .values()
                    .find(|p| p.uid == id)
                    .map(|p| p.username.clone())
            }) {
                self.slayer_kill(&name, npc_id);
                if !self.nature_spirit_defeat(&name, npc_id, pos, index, generation) {
                    self.adventure_event(&name, Kind::Defeat, npc_id, pos, index);
                }
                self.family_defeat(&name, npc_id, pos, index);
                self.rag_defeat(&name, npc_id, pos);
            }
            if matches!(npc_id, 667 | 1052 | 1053) {
                continue;
            }
            for (item_id, amount) in roll_npc_drops(npc_id) {
                self.spawn_ground_item(item_id, amount, pos);
            }
        }
        for (view,) in updates {
            self.broadcast(&packets::encode_npc_update(&view));
        }
    }

    fn tick_combat(&mut self) {
        let tick = self.tick_count;
        let mut spent_items = Vec::new();
        let mut ammo_drops = Vec::new();
        // player -> npc combat
        let mut npc_updates: Vec<NpcView> = Vec::new();
        let mut tutorial_kills = Vec::new();
        let mut animations = Vec::new();
        let mut chat: Vec<(String, String)> = Vec::new();
        let mut xp_gains: Vec<(String, usize, f64)> = Vec::new();
        let mut dead_players: Vec<String> = Vec::new();
        let mut player_moves: Vec<(String, Position)> = Vec::new();
        // quest kill hooks (#58): (player, quest, stage) journal updates and
        // (player, destination) teleports fired after the tick's borrows end
        let mut quest_updates: Vec<(String, u8, u8)> = Vec::new();
        let mut quest_teleports: Vec<(String, Position)> = Vec::new();

        self.tick_spell_audio();
        let mut spell_audio = Vec::new();
        let mut npc_events = Vec::new();

        // Due projectiles retain the original target even after movement or
        // a change to the caster's current combat selection.
        let (due, pending): (Vec<_>, Vec<_>) = std::mem::take(&mut self.spell_hits)
            .into_iter()
            .partition(|hit| hit.at <= tick);
        self.spell_hits = pending;
        let actions = due
            .into_iter()
            .map(|hit| (hit.caster.clone(), Some(hit)))
            .chain(self.players.keys().cloned().map(|name| (name, None)))
            .collect::<Vec<_>>();
        let mut first_attacker: HashMap<u16, String> = HashMap::new();
        for (name, pending_hit) in actions {
            let troll_target = pending_hit
                .as_ref()
                .map(|h| h.target)
                .or_else(|| self.players.get(&name).and_then(|p| p.combat_target));
            if troll_target.is_some_and(|index| {
                (!self.nature_spirit_can_attack(&name, index)
                    || !self.barbarian_can_attack(&name, index))
                    || !self.family_can_attack(&name, index)
                    || !self.troll_combat_allowed(&name, index)
            }) {
                if pending_hit.is_none() {
                    self.players.get_mut(&name).unwrap().combat_target = None;
                }
                continue;
            }
            let Some(player) = self.players.get_mut(&name) else {
                continue;
            };
            if player.current_hp <= 0 || player.tears_session.is_some() {
                player.combat_target = None;
                continue;
            }
            if let Some(hit) = &pending_hit {
                if hit.caster_uid != player.uid
                    || self.npc_generations.get(&hit.target).copied().unwrap_or(0) != hit.generation
                {
                    continue;
                }
            }
            let Some(target_idx) = pending_hit
                .as_ref()
                .map(|hit| hit.target)
                .or(player.combat_target)
            else {
                continue;
            };
            let Some(npc) = self.npcs.iter().find(|n| n.index == target_idx) else {
                if pending_hit.is_none() {
                    player.combat_target = None;
                }
                continue;
            };
            if !npc.alive() || npc.hp <= 0 {
                if player.combat_target == Some(target_idx) {
                    player.combat_target = None;
                }
                continue;
            }
            let npc_pos = npc.position;
            let npc_id = npc.npc_id;
            if npc_id == 7711
                && !adventures::priest_in_peril::guardian_attack_allowed(player, npc_pos)
            {
                player.combat_target = None;
                continue;
            }
            let mut split_hits = None;
            let (style, skill, cast, dmg, weapon_poison) = if let Some(hit) = pending_hit {
                (
                    CombatStyle::Magic(0),
                    skill_id::MAGIC,
                    Some(hit.spell),
                    hit.damage.min(npc.hp.max(0) as u32),
                    None,
                )
            } else {
                // Grip requires a ranged attack from the hidden room. Recheck
                // after weapon, autocast or position changes between swings.
                if npc_id == 792 && !adventures::heroes::grip_attack_allowed(player) {
                    player.combat_target = None;
                    chat.push((
                        name.clone(),
                        "Attack Grip with a ranged weapon from the hidden room.".into(),
                    ));
                    continue;
                }
                // An assignment or protective gear can change between clicks.
                if player.position.plane != npc_pos.plane {
                    player.combat_target = None;
                    continue;
                }
                if let Some(reason) = slayer::refusal(player, npc_id, &self.item_defs) {
                    chat.push((name.clone(), reason));
                    player.combat_target = None;
                    continue;
                }
                // single-way combat: only one player may fight an NPC unless the
                // player stands in a multi-way zone (#75, upstream checkMulti)
                if !crate::conditions::in_multi_combat(player.position) {
                    if let Some(other) = first_attacker.get(&target_idx) {
                        if other != &name {
                            chat.push((
                                name.clone(),
                                "Someone else is already fighting this.".to_string(),
                            ));
                            player.combat_target = None;
                            continue;
                        }
                    } else {
                        first_attacker.insert(target_idx, name.clone());
                    }
                }
                let dist = chebyshev(&player.position, &npc_pos);
                // combat style by equipment/spell selection (#48)
                let style = combat_style(player, &self.item_defs);
                // poisoned weapon severity (#75, upstream MeleeSwingHandler)
                let mut weapon_poison = if style == CombatStyle::Melee {
                    player
                        .equipment
                        .iter()
                        .find(|s| {
                            self.item_defs
                                .get(s.id)
                                .is_some_and(|d| d.equipment_slot == crate::items::slot::WEAPON)
                        })
                        .and_then(|s| {
                            crate::conditions::weapon_poison_severity(self.item_defs.name(s.id))
                        })
                } else {
                    None
                };
                if player.position.plane != npc_pos.plane {
                    player.combat_target = None;
                    continue;
                }
                let reach = match style {
                    CombatStyle::Melee => 1,
                    CombatStyle::Ranged => ranged::reach(player),
                    CombatStyle::Magic(_) => 8,
                };
                let map: &dyn TileMap = match &self.terrain {
                    Some(m) => m,
                    None => &OpenWorldMap,
                };
                if dist > reach
                    || (reach == 1
                        && !crate::movement::crossing_clear(map, player.position, npc_pos))
                {
                    if player.freeze_ticks > 0 || self.tick_count < player.stunned_until {
                        continue;
                    }
                    if let Some(next) = crate::movement::approach(map, player.position, npc_pos)
                        .and_then(|path| path.first().copied())
                    {
                        player_moves.push((name.clone(), next));
                    } else {
                        player.combat_target = None;
                        chat.push((name.clone(), "You can't reach that.".into()));
                    }
                    continue;
                }
                let special = Special::armed(player, style);
                let instant = special == Some(Special::QuickSmash);
                if player.combat_cooldown > 0 && !instant {
                    continue;
                }
                let mut shot = None;
                let mut cast = None;
                let (max, skill, sequence, speed) = match style {
                    CombatStyle::Melee => {
                        let strength = player.skills.levels()[skill_id::STRENGTH];
                        let boosted = if player.active_prayers & 0b010 != 0 {
                            (strength as f64 * 1.15).round() as u8
                        } else {
                            strength
                        };
                        let max = crate::combat::max_hit(
                            boosted,
                            self.item_defs.strength_bonus(&player.equipment),
                        );
                        let max = slayer::melee_max_hit(player, npc_id, max);
                        let maul = player.equipment.iter().any(|s| s.id == 4153);
                        (
                            max,
                            skill_id::ATTACK,
                            if maul { 1665 } else { 422 },
                            if maul { 7 } else { 4 },
                        )
                    }
                    CombatStyle::Ranged => {
                        let volley = match ranged::prepare(player, &self.item_defs) {
                            Ok(volley) => volley,
                            Err(message) => {
                                chat.push((name.clone(), message.into()));
                                player.combat_target = None;
                                if player.combat_settings.armed {
                                    player.combat_settings.armed = false;
                                    if let Some(tx) = self.sessions.get(&name) {
                                        let _ = tx.send(player.combat_settings.frame().to_vec());
                                    }
                                }
                                continue;
                            }
                        };
                        weapon_poison = crate::conditions::weapon_poison_severity(
                            self.item_defs.name(volley.ammo),
                        );
                        shot = Some(volley);
                        (volley.max, skill_id::RANGED, volley.sequence, volley.speed)
                    }
                    CombatStyle::Magic(sp) => {
                        if tick < player.next_cast {
                            continue;
                        }
                        match magic::combat(player, sp, npc_id, tick) {
                            Ok((spell, max)) => {
                                spent_items.push(name.clone());
                                if npc_id != 2285 {
                                    xp_gains.push((name.clone(), skill_id::MAGIC, spell.xp));
                                }
                                cast = Some(spell);
                                (max, skill_id::MAGIC, spell.sequence, 5)
                            }
                            Err(reason) => {
                                chat.push((name.clone(), reason.into()));
                                player.combat_target = None;
                                continue;
                            }
                        }
                    }
                };
                // Quick Smash is an extra strike and leaves the normal swing timer running.
                if !instant {
                    player.combat_cooldown = speed;
                }
                let mut rng = rand::thread_rng();
                let drain = self.hexes.get(&target_idx).map_or(0, |h| h.defence);
                let hits = if shot.is_some() || special.is_some() {
                    ranged::roll_hits(
                        player,
                        &self.item_defs,
                        f64::from(if npc_id == 667 {
                            173
                        } else {
                            crate::npcdata::stats(npc_id).map_or(1, |n| n.defence)
                        }) * (1.0 - f64::from(drain) / 100.0),
                        max,
                        shot,
                        special,
                        &mut rng,
                    )
                } else {
                    // Ordinary strikes use a single damage roll. Reduced Defence
                    // gives a matching chance to retry an otherwise missed hit.
                    let mut hit = rng.gen_range(0..=max);
                    if hit == 0 && drain > 0 && rng.gen_ratio(u32::from(drain), 100) {
                        hit = rng.gen_range(0..=max);
                    }
                    [hit, 0]
                };
                if let Some(volley) = shot {
                    if let Some(drop) = volley.consume(player, &self.item_defs, &mut rng) {
                        if !map.flags(npc_pos.x, npc_pos.y, npc_pos.plane).blocked {
                            ammo_drops.push((drop, npc_pos));
                        }
                    }
                    spent_items.push(name.clone());
                }
                if let Some(spec) = special {
                    player.combat_settings.armed = false;
                    player.combat_settings.energy -= spec.cost();
                    if let Some(tx) = self.sessions.get(&name) {
                        let _ = tx.send(player.combat_settings.frame().to_vec());
                    }
                    chat.push((name.clone(), format!("You use {}!", spec.label())));
                }
                if matches!(special, Some(Special::Puncture | Special::Snapshot))
                    || shot.is_some_and(|s| s.arrows == 2)
                {
                    split_hits = Some(hits);
                }
                let dmg = if cast.is_some() || shot.is_some() || special.is_some() {
                    (hits[0] + hits[1]).min(npc.hp.max(0) as u32)
                } else {
                    hits[0]
                };
                let audio = cast.and_then(|spell| {
                    // Pure curses and Bind apply effects without HP damage.
                    let landed = dmg > 0
                        || matches!(spell.effect, rs2009_protocol::magic::Effect::Attack(0, _));
                    magic::combat_audio(spell, player.position, npc_pos, landed)
                });
                if let Some(audio) = audio {
                    spell_audio.push(magic::positional_effect(audio.cast_sound, player.position));
                }
                animations.push((
                    name.clone(),
                    special.map_or(sequence, Special::sequence),
                    cast.is_some(),
                ));
                if let Some(spell) = cast {
                    // CombatPulse.addExperience runs at launch, before the delayed
                    // impact. Use the launch-time HP cap from MagicSwingHandler.
                    if dmg > 0 && npc_id != 2285 {
                        xp_gains.push((name.clone(), skill_id::MAGIC, f64::from(dmg) * 2.0));
                        xp_gains.push((
                            name.clone(),
                            skill_id::HITPOINTS,
                            f64::from(dmg) * 4.0 / 3.0,
                        ));
                    }
                    self.spell_hits.push(magic::PendingHit {
                        caster: name.clone(),
                        caster_uid: player.uid,
                        target: target_idx,
                        generation: self.npc_generations.get(&target_idx).copied().unwrap_or(0),
                        spell,
                        damage: dmg,
                        at: tick + magic::hit_delay(spell, player.position, npc_pos),
                    });
                    // MagicSwingHandler.adjustBattleState fires spell effects
                    // at launch, before the delayed HP impact.
                    let npc = self
                        .npcs
                        .iter_mut()
                        .find(|n| n.index == target_idx)
                        .expect("npc exists");
                    magic::impact(player, npc, spell, dmg, tick, &mut self.hexes);
                    continue;
                }
                (style, skill, cast, dmg, weapon_poison)
            };
            let dmg = if npc_id == 667 {
                let old = player.crest_trial.mask;
                let hp = self.npcs.iter().find(|n| n.index == target_idx).unwrap().hp;
                let actual = adventures::family_crest::checked_damage(
                    &mut player.crest_trial.mask,
                    hp,
                    cast,
                    matches!(style, CombatStyle::Magic(_)),
                    dmg,
                );
                if old != player.crest_trial.mask {
                    chat.push((name.clone(), "Chronozon weakens...".into()));
                }
                actual
            } else {
                dmg
            };
            let def = npc_def(npc_id);
            // Land an explicit impact; snapshots never synthesize combat events.
            let generation = self.npc_generations.get(&target_idx).copied().unwrap_or(0);
            let (npc_died, hp_after) = {
                let mut npc = self
                    .npcs
                    .iter_mut()
                    .find(|n| n.index == target_idx)
                    .expect("npc exists");
                npc_audio::impact(
                    &mut npc_events,
                    npc,
                    generation,
                    npc_audio::outcome(dmg, cast),
                    cast.is_none(),
                );
                let before = npc.hp.max(0) as u32;
                let landed = dmg.min(before);
                npc.hp -= dmg as i16;
                if npc_id == 2285 && player.appearance.gender == 0 && npc.hp <= 0 {
                    npc.hp = 21;
                }
                if matches!(
                    npc_audio::outcome(dmg, cast),
                    npc_audio::ImpactOutcome::Damage(_)
                ) {
                    if let Some(hits) = split_hits {
                        let first = hits[0].min(landed);
                        npc_audio::hit(&mut npc_events, npc, generation, first, false);
                        if before > first {
                            npc_audio::hit(&mut npc_events, npc, generation, landed - first, false);
                        }
                    } else {
                        npc_audio::hit(&mut npc_events, npc, generation, landed, false);
                    }
                }
                if player.follower.is_some() && (npc_id != 667 || player.crest_trial.mask == 15) {
                    if let Some(hit) = summoning::assist(player, npc, tick, rand::random()) {
                        npc_audio::hit(&mut npc_events, npc, generation, hit.damage, false);
                        npc_audio::sound(&mut npc_events, hit.npc_id, hit.position, 0);
                        npc_audio::impact(
                            &mut npc_events,
                            npc,
                            generation,
                            npc_audio::ImpactOutcome::Damage(hit.damage),
                            true,
                        );
                        if let Some(line) = hit.message {
                            chat.push((name.clone(), line));
                        }
                    }
                }
                if def.retaliates {
                    npc.target = Some(name.clone());
                }
                // poisoned weapons poison NPCs on a hit: 40% chance (#75)
                if dmg > 0 && npc.hp > 0 {
                    if let Some(sev) = weapon_poison {
                        if rand::thread_rng().gen_range(0..10) < 4 && npc.poison_severity <= sev {
                            npc.poison_severity = sev;
                            npc.poison_owner = Some(player.uid);
                            npc.poison_ticks = crate::conditions::POISON_INTERVAL;
                        }
                    }
                }
                if npc_id == 1125
                    && (1..30).contains(&npc.hp)
                    && player.quests.get(&23) == Some(&4)
                    && !player.troll_stronghold.ruthless
                {
                    player.troll_stronghold.dad_surrender = true;
                    player.combat_target = None;
                    npc.target = None;
                    npc.poison_severity = 0;
                    chat.push((name.clone(),"Stop! You win. Not hurt Dad. Talk to Dad to accept his surrender or fight on.".into()));
                }
                (npc.hp <= 0, npc.hp)
            };
            if dmg > 0 {
                let verb = match style {
                    CombatStyle::Melee => "hit",
                    CombatStyle::Ranged => "shoot",
                    CombatStyle::Magic(_) => "blast",
                };
                chat.push((
                    name.clone(),
                    format!("You {verb} the {} for {dmg} damage.", def.name),
                ));
                if npc_id != 2285 {
                    if cast.is_none()
                        && style == CombatStyle::Ranged
                        && player.combat_settings.stance == packets::Stance::LongRange
                    {
                        xp_gains.push((name.clone(), skill_id::DEFENCE, dmg as f64 * 2.0));
                        xp_gains.push((name.clone(), skill, dmg as f64 * 2.0));
                    } else if cast.is_none() {
                        xp_gains.push((name.clone(), skill, dmg as f64 * 4.0));
                    }
                    if cast.is_none() {
                        xp_gains.push((
                            name.clone(),
                            rs2009_protocol::packets::skill_id::HITPOINTS,
                            (dmg as f64 * 4.0) / 3.0,
                        ));
                    }
                }
            } else if let Some(spell) = cast.filter(|_| player.spell == 255) {
                chat.push((
                    name.clone(),
                    format!("You cast {} on the {}.", spell.name, def.name),
                ));
            } else {
                chat.push((name.clone(), format!("You miss the {}.", def.name)));
            }
            if npc_died {
                if player.tutorial_step.is_some() {
                    let weapon = match style {
                        CombatStyle::Melee => tutorial::Combat::Melee,
                        CombatStyle::Ranged => tutorial::Combat::Ranged,
                        CombatStyle::Magic(_) => tutorial::Combat::Magic,
                    };
                    tutorial_kills.push((name.clone(), npc_id, weapon));
                }
                let label = crate::SKILL_NAMES[skill];
                chat.push((
                    name.clone(),
                    format!(
                        "The {} dies. You gain {} {label} XP.",
                        def.name,
                        def.xp as u32 * 4
                    ),
                ));
                if npc_id != 2285 {
                    xp_gains.push((name.clone(), skill, def.xp * 4.0));
                    xp_gains.push((
                        name.clone(),
                        rs2009_protocol::packets::skill_id::HITPOINTS,
                        def.xp * 4.0 / 3.0,
                    ));
                }
                let mut npc = self
                    .npcs
                    .iter_mut()
                    .find(|n| n.index == target_idx)
                    .expect("npc exists");
                npc_audio::death(&mut npc_events, npc, generation);
                npc.hp = 0;
                npc.respawn_at = Some(tick + 16);
                *self.npc_generations.entry(target_idx).or_default() += 1;
                npc.target = None;
                self.emit_npc_events(&mut npc_events);
                self.slayer_kill(&name, npc_id);
                self.rag_defeat(&name, npc_id, npc_pos);
                let nature_kill =
                    self.nature_spirit_defeat(&name, npc_id, npc_pos, target_idx, generation);
                if !nature_kill {
                    self.adventure_event(&name, Kind::Defeat, npc_id, npc_pos, target_idx);
                }
                // loot: bones (+ sometimes coins) land on the corpse tile
                if !nature_kill && !self.family_defeat(&name, npc_id, npc_pos, target_idx) {
                    for (item_id, amount) in roll_npc_drops(npc_id) {
                        self.spawn_ground_item(item_id, amount, npc_pos);
                    }
                }
                // quest guards (#58): killing Draynor/Delrith/Melzar/Elvarg
                // advances the journal (and Elvarg's death sails you home)
                for (guard, quest, from, to, items, teleport) in crate::quests::QUEST_KILL_ADVANCE {
                    if *guard != npc_id {
                        continue;
                    }
                    let Some(player) = self.players.get_mut(&name) else {
                        continue;
                    };
                    let stage = player.quests.get(quest).copied().unwrap_or(0);
                    if stage != *from {
                        continue;
                    }
                    player.quests.insert(*quest, *to);
                    for (item, amount) in *items {
                        player.add_item(*item, *amount);
                    }
                    if let Some(dest) = teleport {
                        player.cancel_route();
                        player.combat_target = None;
                        player.position = *dest;
                    }
                    quest_updates.push((name.clone(), *quest, *to));
                    if let Some(dest) = teleport {
                        quest_teleports.push((name.clone(), *dest));
                    }
                }
                // boss kill counters (#111): tracked bosses report the
                // running count in the real upstream line
                if let Some(boss) = crate::bosses::boss_for(npc_id) {
                    if let Some(player) = self.players.get_mut(&name) {
                        let count = player.record_boss_kill(boss);
                        chat.push((name.clone(), crate::bosses::kill_message(boss, count)));
                    }
                }
            } else {
                let view = self
                    .npcs
                    .iter()
                    .find(|n| n.index == target_idx)
                    .map(|n| n.view())
                    .expect("npc alive");
                let _ = hp_after;
                npc_updates.push(view);
            }
            // any player whose NPC died stops fighting
            if npc_died {
                if let Some(player) = self.players.get_mut(&name) {
                    if player.combat_target == Some(target_idx) {
                        player.combat_target = None;
                    }
                }
            }
        }

        self.emit_npc_events(&mut npc_events);
        for name in spent_items {
            self.send_item_panels(&name);
        }
        for (drop, position) in ammo_drops {
            self.spawn_ground_item(drop.id, drop.amount, position);
        }

        // npc -> player retaliation
        for npc in self.npcs.iter() {
            let Some(target) = npc.target.clone() else {
                continue;
            };
            if !npc.alive() || npc.hp <= 0 {
                continue;
            }
            if !self.nature_spirit_can_attack(&target, npc.index) {
                continue;
            }
            let Some(player) = self.players.get_mut(&target) else {
                continue;
            };
            if player.position.plane != npc.position.plane {
                continue;
            }
            if player.combat_target != Some(npc.index) && player.position != npc.position {
                // stop fighting if the player fled far
                if chebyshev(&player.position, &npc.position) > 6 {
                    continue;
                }
            }
            if chebyshev(&player.position, &npc.position) > 1 {
                continue;
            }
            if player.npc_hit_cooldown > 0 {
                player.npc_hit_cooldown -= 1;
                continue;
            }
            player.npc_hit_cooldown = 4;
            let def = npc_def(npc.npc_id);
            if def.max_hit == 0 {
                continue;
            }
            npc_audio::attack(
                &mut npc_events,
                npc,
                self.npc_generations.get(&npc.index).copied().unwrap_or(0),
            );
            let mut rng = rand::thread_rng();
            let dmg = match self.hexes.get(&npc.index) {
                Some(h) if rng.gen_ratio(u32::from(h.attack), 100) => 0,
                Some(h) => rng.gen_range(0..=def.max_hit * (100 - u32::from(h.strength)) / 100),
                None => rng.gen_range(0..=def.max_hit),
            };
            player.current_hp -= dmg as i32;
            chat.push((
                target.clone(),
                if dmg > 0 {
                    format!("The {} hits you for {dmg} damage.", def.name)
                } else {
                    format!("The {} misses you.", def.name)
                },
            ));
            // poisonous monsters (Poison spider, #75): 40% chance on a hit
            if dmg > 0 && npc.npc_id == crate::conditions::POISON_SPIDER_ID {
                let poisonable = player.poison_immunity_ticks == 0
                    && (player.poison_severity == 0 || player.poison_severity < 20);
                if poisonable && rand::thread_rng().gen_range(0..10) < 4 {
                    let newly = player.poison_severity == 0;
                    player.poison_severity = 20;
                    if newly {
                        player.poison_ticks = crate::conditions::POISON_INTERVAL;
                        chat.push((target.clone(), "You have been poisoned.".to_string()));
                    }
                }
            }
            if player.current_hp <= 0 {
                player.walk_target = None;
                player.combat_target = None;
                dead_players.push(target.clone());
            }
        }

        self.emit_npc_events(&mut npc_events);
        for (name, pos) in player_moves {
            if let Some(player) = self.players.get_mut(&name) {
                if !adventures::golem::step_allowed(player, pos)
                    || !adventures::digsite::step_allowed(player, pos)
                    || !adventures::tribal_totem::step_allowed(player, pos)
                {
                    player.combat_target = None;
                    continue;
                }
                player.position = pos;
                self.send_to(&name, &packets::encode_player_pos(pos.x, pos.y, pos.plane));
            }
        }

        for (name, text) in chat {
            self.message(&name, &text);
        }
        for (name, sequence, spell) in animations {
            if spell {
                self.send_to(&name, &packets::encode_spell_animation(sequence));
            } else {
                self.play_sequence(&name, sequence);
            }
        }
        for effect in spell_audio {
            self.broadcast_positional_effect(effect);
        }
        for (name, id, style) in tutorial_kills {
            self.tutorial_event(&name, tutorial::Action::Kill(id, style));
        }
        for (name, skill, base_xp) in xp_gains {
            if self.add_player_xp(&name, skill, base_xp).is_some() {
                let xp_after = self
                    .players
                    .get(&name)
                    .map(|p| p.skills.xp[skill])
                    .unwrap_or(0);
                self.send_to(
                    &name,
                    &packets::encode_skill_update(
                        skill,
                        self.players[&name].visible_skill_level(skill),
                        xp_after as i32,
                    ),
                );
            }
        }
        for view in npc_updates {
            self.broadcast(&packets::encode_npc_update(&view));
        }
        dead_players.sort();
        dead_players.dedup();
        for name in dead_players {
            self.kill_player(&name);
        }
        // quest kill hooks: journal refresh + the voyage home
        for (name, _, _) in &quest_updates {
            self.message(name, "Your quest journal has been updated.");
            self.send_quest_list(name);
            self.send_item_panels(name);
        }
        for (name, pos) in &quest_teleports {
            self.send_to(name, &packets::encode_player_pos(pos.x, pos.y, pos.plane));
            self.message(name, "The dragon is slain! You sail back to Port Sarim.");
        }
    }

    /// Sets a player's walk destination and plans the route with A*
    /// (walls, water and corners respected from the real cache locs).
    /// Returns true when the walk is reachable.
    pub fn set_walk_target(&mut self, username: &str, x: u16, y: u16, run: bool) -> bool {
        if self.tears_locked(username) {
            return false;
        }
        self.tears_moved(username);
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);

        let from = {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            if self.tick_count < player.stunned_until {
                return false;
            }
            if player.tutorial_step == Some(0)
                || player.tutorial_step.is_some()
                    && !tutorial::on_island(Position {
                        x,
                        y,
                        plane: player.position.plane,
                    })
            {
                return false;
            }
            player.cancel_route();
            player.tutorial_talking = None;
            player.tutorial_smithing = false;
            player.combat_target = None; // walking cancels combat
            player.skill_action = None; // ...and any skilling action
            player.skilling_cooldown = 0;
            player.running = run && player.run_energy > 0;
            player.position
        };
        if let Some(map) = construction::inside(&self.players[username]) {
            let to = Position {
                x,
                y,
                plane: from.plane,
            };
            let Some(path) = crate::movement::find_path(&map, from, to, 4_000) else {
                self.message(username, "Use the garden portal to leave your house.");
                return false;
            };
            let player = self.players.get_mut(username).unwrap();
            player.walk_path = path.into();
            player.walk_target = Some(to);
            return true;
        }
        if rs2009_protocol::construction::private_region(x, y) {
            return false;
        }
        if let Some(map) = &mut self.terrain {
            map.prepare_route(
                from,
                Position {
                    x,
                    y,
                    plane: from.plane,
                },
            );
        }
        let to = Position {
            x,
            y,
            plane: from.plane,
        };
        let path = match &self.terrain {
            Some(map) => crate::movement::find_path(map, from, to, 4_000),
            None => crate::movement::find_path(&OpenWorldMap, from, to, 4_000),
        };
        let Some(steps) = path else {
            self.message(username, "You can't reach that.");
            if let Some(player) = self.players.get_mut(username) {
                player.cancel_route();
            }
            return false;
        };
        if let Some(player) = self.players.get_mut(username) {
            player.walk_target = Some(to);
            player.walk_path = steps.into();
        }
        true
    }

    /// Starts a melee fight with an NPC (click-attack).
    pub fn attack_npc(&mut self, username: &str, index: u16) -> bool {
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        if let Some(p) = self.players.get_mut(username) {
            p.jungle_search = None;
        }
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        if !self.nature_spirit_can_attack(username, index)
            || !self.barbarian_can_attack(username, index)
        {
            return false;
        }
        if !self.family_can_attack(username, index) {
            return false;
        }
        if !self.priest_can_attack(username, index) {
            return false;
        }
        if !self.recruitment_can_attack(username, index) {
            return false;
        }
        if !self.troll_attack(username, index) {
            return false;
        }
        if !self.heroes_can_attack(username, index) {
            return false;
        }
        if !self.lost_can_attack(username, index) {
            return false;
        }
        if !self.witch_can_attack(username, index) {
            return false;
        }
        if self
            .players
            .get(username)
            .and_then(construction::inside)
            .is_some()
        {
            return false;
        }
        let Some(npc) = self.npcs.iter().find(|n| n.index == index && n.alive()) else {
            return false;
        };
        if trails::actor_def(npc.npc_id).is_some()
            && !self
                .players
                .get(username)
                .is_some_and(|p| p.encounter_index == Some(index))
        {
            return false;
        }
        // attack clicks on talkables that aren't combat targets (cows with a
        // bucket, sheep with shears during the quest) convert to interactions
        if hunter::handler(npc.npc_id)
            || matches!(npc.npc_id, 42 | 43 | 5148..=5165)
            || (matches!(npc.npc_id, 81 | 955 | 1767 | 3309)
                && self
                    .players
                    .get(username)
                    .is_some_and(|p| p.count_item(ITEM_BUCKET) > 0))
        {
            return self.talk_to(username, index);
        }
        // quest combat gates (#58): the iconic guards refuse without their
        // real counter-measures (Elvarg's dragonfire, Delrith's Silverlight
        // immunity, Count Draynor's stake)
        {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            if player.position.plane != npc.position.plane {
                return false;
            }
            if let Some(reason) = slayer::refusal(player, npc.npc_id, &self.item_defs) {
                self.message(username, &reason);
                return true;
            }
            let gate_msg: Option<&'static str> = match npc.npc_id {
                742 if !player.equipment.iter().any(|s| s.id == 1540) => Some(
                    "Elvarg's dragonfire roars over you! You need the anti-dragon shield equipped to survive her.",
                ),
                879 if player.count_item(2402) == 0 => Some(
                    "Delrith ignores your blows — only the sword Silverlight can harm the demon.",
                ),
                757 if player.count_item(1549) == 0 => Some(
                    "Your weapons pass through the vampire like mist. You need a wooden stake.",
                ),
                _ => None,
            };
            if let Some(text) = gate_msg {
                self.message(username, text);
                return true; // handled: no combat without the counter
            }
        }
        let npc_id = npc.npc_id;
        let def = npc_def(npc_id);
        if def.max_hp == 0
            || tutorial::tutor_name(npc_id).is_some()
            || farming::worker(npc_id)
            || travel::is_operator(npc_id)
            || matches!(npc_id, 494 | 495 | 952)
        {
            let _ = def;
            self.message(username, "You can't attack that.");
            return true; // handled, no combat
        }
        let Some(player) = self.players.get_mut(username) else {
            return false;
        };
        player.cancel_route();
        player.skill_action = None;
        player.combat_target = Some(index);
        self.tutorial_event(username, tutorial::Action::Scenery(npc_id));
        true
    }

    /// Picks up a ground item (click on the tile). The player must stand on
    /// or next to the item. Returns true when the item moved to the pack.
    pub fn pickup_item(&mut self, username: &str, x: u16, y: u16, item_id: u16) -> bool {
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        if let Some(result) = self.rag_pickup(username, x, y, item_id) {
            return result;
        }
        if let Some(result) = self.family_pickup(username, x, y, item_id) {
            return result;
        }
        if let Some(result) = self.heroes_pickup(username, x, y, item_id) {
            return result;
        }
        if let Some(result) = self.witch_pickup(username, x, y, item_id) {
            return result;
        }
        let Some(player) = self.players.get(username) else {
            return false;
        };
        // find the item on that tile
        let Some(pos) = self.ground_items.iter().position(|i| {
            i.position.x == x
                && i.position.y == y
                && i.position.plane == player.position.plane
                && i.item_id == item_id
        }) else {
            return false; // already gone (or never existed)
        };
        let item = self.ground_items[pos];
        if chebyshev(&player.position, &item.position) > 1 {
            self.message(username, "You need to move closer to pick that up.");
            return false;
        }
        // make room first so a full pack leaves the item on the ground
        let Some(player) = self.players.get_mut(username) else {
            return false;
        };
        if !player.add_item(item.item_id, item.amount) {
            self.message(username, "You don't have enough inventory space.");
            return false;
        }
        self.ground_items.remove(pos);
        let label = item_name(item.item_id);
        let text = if item.amount > 1 {
            format!("You pick up the {label} ({})x.", item.amount)
        } else {
            format!("You pick up the {label}.")
        };
        self.message(username, &text);
        self.broadcast(&packets::encode_ground_item_remove(x, y, item.item_id));
        true
    }

    /// Builds the wire snapshot of a player's inventory.
    pub fn inventory_views(player: &Player, defs: &ItemDefs) -> Vec<packets::InvItemView> {
        player
            .inventory
            .iter()
            .enumerate()
            .map(|(slot, stack)| packets::InvItemView {
                slot: slot as u8,
                item_id: stack.id,
                amount: stack.amount,
                name: defs.name(stack.id).to_string(),
            })
            .collect()
    }

    /// Pushes the current inventory + equipment frames to one player.
    pub fn send_item_panels(&self, username: &str) {
        let Some(player) = self.players.get(username) else {
            return;
        };
        self.send_to(
            username,
            &packets::encode_inventory(&Self::inventory_views(player, &self.item_defs)),
        );
        self.send_to(
            username,
            &packets::encode_equipment(&Self::equipment_views(player, &self.item_defs)),
        );
    }

    pub fn equipment_views(player: &Player, defs: &ItemDefs) -> Vec<packets::InvItemView> {
        player
            .equipment
            .iter()
            .enumerate()
            .map(|(slot, stack)| packets::InvItemView {
                slot: slot as u8,
                item_id: stack.id,
                amount: stack.amount,
                name: defs.name(stack.id).to_string(),
            })
            .collect()
    }

    /// Bank rows as wire views (slot = bank slot index).
    pub fn bank_views(player: &Player, defs: &ItemDefs) -> Vec<packets::InvItemView> {
        player
            .bank
            .iter()
            .enumerate()
            .map(|(slot, stack)| packets::InvItemView {
                slot: slot as u8,
                item_id: stack.id,
                amount: stack.amount,
                name: defs.name(stack.id).to_string(),
            })
            .collect()
    }

    // ---- experience lamps (#112) ---------------------------------------------

    /// Rub a lamp: opens the skill picker (upstream `LampPlugin`, interface
    /// 134 — rendered here as the two-step dialogue menu).
    fn rub_item(&mut self, username: &str, slot: u8) {
        let item_id = {
            let Some(player) = self.players.get(username) else {
                return;
            };
            match player.inventory.get(slot as usize) {
                Some(stack) => stack.id,
                None => return,
            }
        };
        if crate::lamps::lamp_for(item_id).is_some() {
            if let Some(player) = self.players.get_mut(username) {
                player.pending_lamp = Some((slot, None));
                player.pending_fletch = None; // one menu at a time
                player.pending_jewellery = None;
            }
            let options = crate::lamps::SKILL_GROUPS
                .iter()
                .map(|(name, _)| (*name).to_string())
                .collect();
            self.send_to(
                username,
                &packets::encode_dialogue(&packets::DialogueView {
                    npc_index: 0,
                    name: "Lamp".into(),
                    line: "Which skill would you like the lamp's experience in?".into(),
                    options,
                }),
            );
            return;
        }
        // enchanted jewellery (#107): rub opens the destination menu, or
        // teleports at once for the single-destination pieces
        if let Some(family_index) = crate::jewellery::family_index(item_id) {
            self.start_jewellery(username, slot, family_index);
        }
    }

    // ---- enchanted jewellery (#107) -----------------------------------------

    /// Opens the destination menu of an enchanted jewellery piece. Pieces
    /// with no options (digsite pendant, ring of life) teleport on the spot.
    fn start_jewellery(&mut self, username: &str, slot: u8, family_index: usize) {
        let Some(family) = crate::jewellery::JEWELLERY.get(family_index) else {
            return;
        };
        if family.options.is_empty() {
            self.teleport_with_jewellery(username, slot, family_index, 0);
            return;
        }
        if let Some(player) = self.players.get_mut(username) {
            player.pending_jewellery = Some((slot, family_index as u8));
            player.pending_fletch = None; // one menu at a time
            player.pending_lamp = None;
        }
        let options = family.options.iter().map(|s| (*s).to_string()).collect();
        self.send_to(
            username,
            &packets::encode_dialogue(&packets::DialogueView {
                npc_index: 0,
                name: family.name.into(),
                line: "Where would you like to teleport to?".into(),
                options,
            }),
        );
    }

    /// Teleports to one jewellery destination and drains a charge: the item
    /// swaps to its next lower-charge id, or is consumed/left as its depleted
    /// base item on the last charge. "Nowhere" options do nothing.
    fn teleport_with_jewellery(
        &mut self,
        username: &str,
        slot: u8,
        family_index: usize,
        option: u8,
    ) {
        let Some(family) = crate::jewellery::JEWELLERY.get(family_index) else {
            return;
        };
        if family.name == "Ring of slaying" && option == 4 {
            self.slayer_status(username);
            return;
        }
        // "Nowhere" and out-of-range options do not teleport
        let Some((x, y, plane)) = family.location(option as usize) else {
            return;
        };
        let index = {
            let Some(player) = self.players.get(username) else {
                return;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return;
            };
            match family.index_of(stack.id) {
                Some(index) => index,
                None => return,
            }
        };
        let limit = region::jewellery_limit(family.name);
        let p = &self.players[username];
        if p.tutorial_step.is_some() || p.teleblock_ticks > 0 || region::level(p.position) > limit {
            self.message(
                username,
                "You cannot teleport from here. Your jewellery keeps its charge.",
            );
            return;
        }
        let mut depleted_msg: Option<String> = None;
        {
            let Some(player) = self.players.get_mut(username) else {
                return;
            };
            if family.is_last(index) {
                if family.crumble {
                    if family.depleted != 0 {
                        player.inventory[slot as usize].id = family.depleted;
                        if family.name == "Ring of slaying" {
                            depleted_msg = Some(
                                "Your Ring of Slaying reverts back into a regular enchanted gem."
                                    .to_string(),
                            );
                        }
                    } else {
                        stack_decrement(player, slot);
                        depleted_msg = Some(format!(
                            "Your {} crumbles to dust.",
                            family.name.to_lowercase()
                        ));
                    }
                }
            } else {
                player.inventory[slot as usize].id = family.next_id(index);
            }
        }
        let label = family
            .options
            .get(option as usize)
            .copied()
            .unwrap_or("")
            .trim_end_matches('.')
            .to_string();
        let flavor = if label.is_empty() {
            "You teleport.".to_string()
        } else {
            format!("You teleport to {label}.")
        };
        self.teleport_player_plane(username, x, y, plane, &flavor);
        self.send_item_panels(username);
        if let Some(msg) = depleted_msg {
            self.message(username, &msg);
        }
    }

    /// Second lamp menu: the skills of the chosen group.
    fn send_lamp_skills(&mut self, username: &str, group: u8) {
        let Some((_, skills)) = crate::lamps::SKILL_GROUPS.get(group as usize) else {
            return;
        };
        let options = skills
            .iter()
            .map(|&skill| crate::SKILL_NAMES[skill].to_string())
            .collect();
        self.send_to(
            username,
            &packets::encode_dialogue(&packets::DialogueView {
                npc_index: 0,
                name: "Lamp".into(),
                line: "Which skill would you like the lamp's experience in?".into(),
                options,
            }),
        );
    }

    /// Spends the lamp on one skill. The lamp is consumed before the XP is
    /// awarded (upstream order), and the level gate leaves it untouched.
    fn award_lamp(&mut self, username: &str, slot: u8, group: u8, option: u8) {
        let Some((_, skills)) = crate::lamps::SKILL_GROUPS.get(group as usize) else {
            return;
        };
        let Some(&skill) = skills.get(option as usize) else {
            return;
        };
        let (item_id, level) = {
            let Some(player) = self.players.get(username) else {
                return;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return;
            };
            (stack.id, player.skills.levels()[skill])
        };
        let Some(lamp) = crate::lamps::lamp_for(item_id) else {
            return;
        };
        if level < lamp.level_req {
            self.message(
                username,
                &format!(
                    "You need at least {} {} to do this.",
                    lamp.level_req,
                    crate::SKILL_NAMES[skill]
                ),
            );
            return;
        }
        let base = lamp.xp_for(level) as f64;
        let consumed = {
            let Some(player) = self.players.get_mut(username) else {
                return;
            };
            match player.inventory.get_mut(slot as usize) {
                Some(stack) if stack.id == item_id && stack.amount > 1 => {
                    stack.amount -= 1;
                    true
                }
                Some(stack) if stack.id == item_id => {
                    player.inventory.remove(slot as usize);
                    true
                }
                _ => false,
            }
        };
        if !consumed {
            return;
        }
        let label = crate::SKILL_NAMES[skill];
        if let Some(gain) = self.add_player_xp(username, skill, base) {
            let xp_after = self
                .players
                .get(username)
                .map(|p| p.skills.xp[skill])
                .unwrap_or(0);
            self.send_to(
                username,
                &packets::encode_skill_update(
                    skill,
                    self.players[username].visible_skill_level(skill),
                    xp_after as i32,
                ),
            );
            if gain.level_up {
                self.message(
                    username,
                    &format!("Congratulations, you just advanced a {label} level."),
                );
            }
        }
        self.message(
            username,
            &format!("You rub the lamp... and gain {base:.0} {label} experience!"),
        );
        self.send_item_panels(username);
    }

    /// Announces the player's max hit after changing gear or stance.
    pub(crate) fn announce_max_hit(&self, username: &str) {
        let Some(player) = self.players.get(username) else {
            return;
        };
        if ranged::weapon(player).is_some() {
            match ranged::prepare(player, &self.item_defs) {
                Ok(shot) => self.message(
                    username,
                    &format!("Your ranged max hit is now {}.", shot.max),
                ),
                Err(message) => self.message(username, message),
            }
            return;
        }
        let bonus = self.item_defs.strength_bonus(&player.equipment);
        let str_level = player.skills.levels()[skill_id::STRENGTH];
        let max = crate::combat::max_hit(str_level, bonus);
        self.message(username, &format!("Your max hit is now {max}."));
    }

    /// Applies an inventory/equipment action (equip / unequip / drop).
    /// Returns true when something changed.
    pub fn item_action(&mut self, username: &str, slot: u8, action: u8) -> bool {
        self.digsite_cleanup(username);
        if self.rag_item(username, slot, action) {
            return true;
        }
        if self.digsite_item(username, slot, action) {
            self.golem_cleanup(username);
            self.rag_cleanup(username);
            self.tribal_cleanup(username);
            return true;
        }
        if let Some(p) = self.players.get_mut(username) {
            p.jungle_search = None;
        }
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        if matches!(
            action,
            packets::item_action::READ | packets::item_action::CHECK
        ) && self.tribal_read(username, slot)
        {
            return true;
        }
        if matches!(
            action,
            packets::item_action::READ | packets::item_action::CHECK
        ) && self.barbarian_read(username, slot)
        {
            return true;
        }
        if !self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
            && matches!(
                action,
                packets::item_action::READ | packets::item_action::CHECK
            )
            && self.golem_read(username, slot)
        {
            return true;
        }
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_none())
            && self.nature_spirit_item(username, slot, action)
        {
            return true;
        }
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        if let Some(p) = self.players.get_mut(username) {
            p.pending_travel = None;
            p.pending_farm = None;
        }
        if matches!(
            action,
            packets::item_action::DROP
                | packets::item_action::LIGHT
                | packets::item_action::LAY_TRAP
        ) && self
            .players
            .get(username)
            .and_then(construction::inside)
            .is_some()
        {
            self.message(username, "Take that outside the house first.");
            return true;
        }
        // bank open: inventory clicks deposit instead (#43)
        {
            let bank_open = self
                .players
                .get(username)
                .map(|p| p.shop_open.is_none())
                .unwrap_or(false);
            let _ = bank_open;
        }
        match action {
            packets::item_action::READ => self.read_ardougne_scroll(username, slot),
            packets::item_action::TRAIL => self.trail_item(username, slot),
            packets::item_action::LAY_TRAP => self.lay_trap(username, slot),
            packets::item_action::RELEASE => self.release_jar(username, slot),
            packets::item_action::SUMMON => self.summon_item(username, slot),
            packets::item_action::EQUIP => self.equip_item(username, slot),
            packets::item_action::UNEQUIP => self.unequip_item(username, slot),
            packets::item_action::DROP => self.drop_item(username, slot),
            packets::item_action::EAT => self.eat_item(username, slot),
            packets::item_action::BURY => self.bury_item(username, slot),
            packets::item_action::DYE => {
                self.dye_item(username, slot);
                true
            }
            packets::item_action::RUB => {
                self.rub_item(username, slot);
                true
            }
            packets::item_action::LOCATE => {
                self.locate_talisman(username, slot);
                true
            }
            packets::item_action::CLEAN => self.clean_herb(username, slot),
            packets::item_action::LIGHT => self.light_item(username, slot),
            packets::item_action::EXTINGUISH => self.extinguish_source(username, slot),
            packets::item_action::CHECK => {
                if self.recruitment_read(username, slot) {
                    return true;
                }
                if self.witch_read(username, slot) {
                    return true;
                }
                if self.plateau_read(username, slot) {
                    return true;
                }
                if self.check_activity_item(username, slot) {
                    return true;
                }
                if self
                    .players
                    .get(username)
                    .and_then(|p| p.inventory.get(slot as usize))
                    .is_some_and(|s| s.id == 4155 || (13281..=13288).contains(&s.id))
                {
                    self.slayer_status(username);
                    true
                } else {
                    self.check_book(username, slot)
                }
            }
            packets::item_action::PREACH => self.preach_menu(username, slot),
            packets::item_action::COOK => self.cook_from_pack(username, slot),
            packets::item_action::SMELT | packets::item_action::SMITH => {
                // smelting/smithing happen at the furnace/anvil objects;
                // clicking the ore/bar tells the player where to go
                let name = {
                    let Some(player) = self.players.get(username) else {
                        return false;
                    };
                    player
                        .inventory
                        .get(slot as usize)
                        .map(|s| self.item_defs.name(s.id).to_string())
                        .unwrap_or_default()
                };
                if !name.is_empty() {
                    let target = if action == packets::item_action::SMELT {
                        "the furnace"
                    } else {
                        "an anvil"
                    };
                    self.message(username, &format!("Use the {name} at {target} to work it."));
                }
                true
            }
            _ => false,
        }
    }

    // ---- consumables / firemaking (#44 #49) ------------------------------------

    /// Eats a food item: heals hitpoints by the food's value. Curative items
    /// (#75: antipoison, antidote, Sanfew, Relicym's, Guthix rest, strange
    /// fruit) also cure poison/disease. Poison karambwan hurts the eater by
    /// 5 when above 5 hitpoints (upstream `PoisonKarambwanEffect`).
    fn eat_item(&mut self, username: &str, slot: u8) -> bool {
        let (id, heal, name) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return false;
            };
            (
                stack.id,
                food_heal(stack.id),
                self.item_defs.name(stack.id).to_string(),
            )
        };
        // poison karambwan: 5 damage when above 5 hitpoints
        if id == crate::conditions::POISON_KARAMBWAN {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            if player.current_hp > 5 {
                player.current_hp -= 5;
            }
            stack_decrement(player, slot);
            self.message(username, &format!("You eat the {name}."));
            self.send_item_panels(username);
            return true;
        }
        // curative potions / fruit (#75)
        if let Some(effect) = crate::conditions::cure_effect(id) {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            if effect.cure_poison {
                player.poison_severity = 0;
                player.poison_ticks = 0;
                if effect.immunity_ticks > 0 {
                    player.poison_immunity_ticks = effect.immunity_ticks;
                }
            }
            if effect.cure_disease {
                player.disease_hits = 0;
                player.disease_ticks = 0;
            } else if effect.ease_disease && player.disease_hits > 0 {
                player.disease_hits = player.disease_hits.saturating_sub(9);
                if player.disease_hits == 0 {
                    player.disease_ticks = 0;
                }
            }
            if effect.heal > 0 {
                player.current_hp = (player.current_hp + effect.heal).min(player.max_hp());
            }
            stack_decrement(player, slot);
            let verb = if effect.potion { "drink" } else { "eat" };
            let ease_msg = if effect.ease_disease && player.disease_hits > 0 {
                " You feel slightly better."
            } else if effect.ease_disease && effect.cure_poison {
                ""
            } else if effect.ease_disease {
                " The disease has been cured."
            } else {
                ""
            };
            self.message(username, &format!("You {verb} the {name}.{ease_msg}"));
            self.send_item_panels(username);
            return true;
        }
        if heal == 0 {
            self.message(username, "You can't eat that.");
            return true;
        }
        let Some(player) = self.players.get_mut(username) else {
            return false;
        };
        let before = player.current_hp;
        player.current_hp = (player.current_hp + heal).min(player.max_hp());
        stack_decrement(player, slot);
        let restored = player.current_hp - before;
        let msg = if restored > 0 {
            format!("You eat the {name}. It heals {restored} health.")
        } else {
            format!("You eat the {name}.")
        };
        self.message(username, &msg);
        self.send_item_panels(username);
        true
    }

    /// Buries bones: prayer XP (regular bones 4.5, big bones 15).
    fn bury_item(&mut self, username: &str, slot: u8) -> bool {
        let (id, name) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return false;
            };
            (stack.id, self.item_defs.name(stack.id).to_string())
        };
        let xp = match id {
            526 => 4.5,  // bones
            532 => 15.0, // big bones
            _ => 0.0,
        };
        if xp == 0.0 {
            self.message(username, "Nothing interesting happens.");
            return true;
        }
        let Some(player) = self.players.get_mut(username) else {
            return false;
        };
        stack_decrement(player, slot);
        self.diary_event(username, diary::Event::Bury);
        self.message(username, "You dig a hole in the ground and bury the bones.");
        self.send_item_panels(username);
        let bonus = self.players.get_mut(username).is_some_and(|p| {
            if p.barbarian_training.prayer_bonus > 0 {
                p.barbarian_training.prayer_bonus -= 1;
                true
            } else {
                false
            }
        });
        self.add_player_xp(
            username,
            skill_id::PRAYER,
            if bonus { xp * 4.0 } else { xp },
        );
        if bonus {
            self.send_quest_list(username);
        }
        true
    }

    /// Grants XP and pushes the skill frame (with the level-up message).
    fn play_sequence(&self, username: &str, sequence: u16) {
        self.send_to(username, &packets::encode_player_sequence(sequence));
    }

    fn award_xp(&mut self, username: &str, skill: usize, base_xp: f64) {
        let Some(gain) = self.add_player_xp(username, skill, base_xp) else {
            return;
        };
        let xp_after = self
            .players
            .get(username)
            .map(|p| p.skills.xp[skill])
            .unwrap_or(0);
        self.send_to(
            username,
            &packets::encode_skill_update(
                skill,
                self.players[username].visible_skill_level(skill),
                xp_after as i32,
            ),
        );
        if gain.level_up {
            let label = crate::SKILL_NAMES.get(skill).copied().unwrap_or("skill");
            self.message(
                username,
                &format!("Congratulations, you just advanced a {label} level."),
            );
        }
    }

    /// Cleans a grimy herb in place (Herblore #67).
    fn clean_herb(&mut self, username: &str, slot: u8) -> bool {
        let (herb, level) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return false;
            };
            let Some(herb) = crate::herblore::herb_by_grimy(stack.id) else {
                return false;
            };
            if (1525..=1533).contains(&herb.grimy)
                && player.quests.get(&19).copied() != Some(crate::quests::STAGE_COMPLETE)
            {
                self.message(
                    username,
                    "Complete Druidic Ritual before you can use Herblore.",
                );
                return true;
            }
            (
                *herb,
                if (1525..=1533).contains(&herb.grimy) {
                    player.visible_skill_level(skill_id::HERBLORE)
                } else {
                    player.skills.levels()[skill_id::HERBLORE]
                },
            )
        };
        if level < herb.level {
            self.message(
                username,
                &format!(
                    "You cannot clean this herb. You need a Herblore level of {} to attempt this.",
                    herb.level
                ),
            );
            return true;
        }
        let Some(player) = self.players.get_mut(username) else {
            return false;
        };
        let Some(stack) = player.inventory.get_mut(slot as usize) else {
            return false;
        };
        if stack.id != herb.grimy {
            return false;
        }
        stack.id = herb.clean;
        self.message(
            username,
            &format!("You clean the dirt from the {}.", herb.name),
        );
        self.send_item_panels(username);
        self.award_xp(username, skill_id::HERBLORE, herb.xp);
        true
    }

    /// Uses one inventory item on another (#65 fletching, #67 herblore).
    ///
    /// Covers carving, stringing, arrows and bolts, the vial-of-water ->
    /// unfinished potion step and the unfinished potion + secondary step.
    /// Any other pair is a no-op with the classic message.
    pub fn use_item_on_item(&mut self, username: &str, used: u8, target: u8) -> bool {
        self.digsite_cleanup(username);
        if let Some(p) = self.players.get_mut(username) {
            p.jungle_search = None;
        }
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        if let Some(p) = self.players.get_mut(username) {
            p.pending_travel = None;
            p.pending_farm = None;
        }
        if used == target {
            return false;
        }
        let (a, b, level) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(first) = player.inventory.get(used as usize) else {
                return false;
            };
            let Some(second) = player.inventory.get(target as usize) else {
                return false;
            };
            (
                first.id,
                second.id,
                player.skills.levels()[skill_id::HERBLORE],
            )
        };
        if self.rag_items(username, a, b) {
            return true;
        }
        if self.digsite_items(username, a, b) {
            self.golem_cleanup(username);
            self.rag_cleanup(username);
            self.tribal_cleanup(username);
            self.barbarian_cleanup(username);
            return true;
        }
        if self.barbarian_items(username, a, b) {
            self.digsite_cleanup(username);
            self.golem_cleanup(username);
            self.rag_cleanup(username);
            self.tribal_cleanup(username);
            return true;
        }
        if self.golem_items(username, a, b) {
            return true;
        }
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        if self.tears_items(username, a, b) {
            return true;
        }
        if self.recruitment_items(username, a, b) {
            return true;
        }
        if self.gertrude_items(username, a, b) {
            return true;
        }
        if self.lost_items(username, a, b) {
            return true;
        }
        if self.nature_spirit_items(username, a, b) {
            return true;
        }
        if self.family_items(username, a, b) {
            return true;
        }
        if self.heroes_items(username, a, b) {
            return true;
        }
        if self.farm_items(username, a, b) || self.slayer_craft(username, a, b) {
            return true;
        }
        if matches!((a, b), (1929, 1933) | (1933, 1929))
            && self.players[username].tutorial_step == Some(19)
        {
            let player = self.players.get_mut(username).unwrap();
            consume_two(player, used, target);
            for id in [1925, 1931, 2307] {
                let _ = player.add_item(id, 1);
            }
            self.message(
                username,
                "You mix the flour and water to make some bread dough.",
            );
            self.send_item_panels(username);
            self.tutorial_event(username, tutorial::Action::Dough);
            return true;
        }
        if matches!((a, b), (590, 1511) | (1511, 590)) {
            return self.light_item(username, if a == 1511 { used } else { target });
        }
        // light sources + tinderbox (#110)
        if a == ITEM_TINDERBOX && crate::lights::for_raw(b).is_some() {
            return self.ignite_source(username, target);
        }
        if b == ITEM_TINDERBOX && crate::lights::for_raw(a).is_some() {
            return self.ignite_source(username, used);
        }
        // fletching (#65)
        if let Some(log) = crate::fletching::knife_log(a, b) {
            return self.knife_on_log(username, log);
        }
        if let Some(row) = crate::fletching::string_pair(a, b) {
            return self.string_bow(username, row);
        }
        if crate::fletching::shaft_feather(a, b) {
            return self.attach_feathers(username);
        }
        if let Some(row) = crate::fletching::arrow_pair(a, b) {
            return self.tip_arrows(username, row);
        }
        if let Some(row) = crate::fletching::bolt_pair(a, b) {
            return self.finish_bolts(username, row);
        }
        // god books (#108): page into damaged book, book on symbol
        if let Some((book_idx, page_idx)) = crate::godbooks::page_pair(a, b) {
            return self.insert_god_page(username, used, target, a, b, book_idx, page_idx);
        }
        if let Some((book_idx, symbol, product)) = crate::godbooks::bless_pair(a, b) {
            return self.bless_symbol(username, used, target, a, b, book_idx, symbol, product);
        }
        // item dyes (#109): mixing, capes and goblin mail
        if let Some(handled) = self.dye_pair(username, used, target, a, b) {
            return handled;
        }
        // clean herb + vial of water -> unfinished potion
        if let Some(row) = crate::herblore::unfinished_pair(a, b) {
            if level < row.level {
                self.message(
                    username,
                    &format!(
                        "You need a Herblore level of {} to make this potion.",
                        row.level
                    ),
                );
                return true;
            }
            let herb = crate::herblore::herb_by_clean(if a == crate::herblore::VIAL_OF_WATER {
                b
            } else {
                a
            })
            .map(|herb| herb.name)
            .unwrap_or("herb");
            let product = row.unf;
            let added = {
                let Some(player) = self.players.get_mut(username) else {
                    return false;
                };
                consume_two(player, used, target);
                player.add_item(product, 1)
            };
            if added {
                self.message(
                    username,
                    &format!("You put the {herb} in the vial of water."),
                );
                self.send_item_panels(username);
            }
            return added;
        }
        // unfinished potion + secondary -> 3-dose potion
        if let Some(row) = crate::herblore::finished_pair(a, b) {
            if level < row.level {
                self.message(
                    username,
                    &format!(
                        "You need a Herblore level of {} to make this potion.",
                        row.level
                    ),
                );
                return true;
            }
            let potion_name = self.item_defs.name(row.potion).to_string();
            let (product, xp) = (row.potion, row.xp);
            let added = {
                let Some(player) = self.players.get_mut(username) else {
                    return false;
                };
                consume_two(player, used, target);
                player.add_item(product, 1)
            };
            if added {
                self.message(username, &format!("You mix the {potion_name}."));
                self.send_item_panels(username);
                self.award_xp(username, skill_id::HERBLORE, xp);
            }
            return added;
        }
        self.message(username, "Nothing interesting happens.");
        true
    }

    /// Two items in the pack used together for a dye recipe (#109): two
    /// dyes mix, a dye colours a cape or a goblin mail. `None` = not a dye
    /// recipe, so the caller keeps looking.
    fn dye_pair(&mut self, username: &str, used: u8, target: u8, a: u16, b: u16) -> Option<bool> {
        // dye + dye: red+yellow, yellow+blue, blue+red (upstream mixes)
        if crate::dyes::is_dye(a) && crate::dyes::is_dye(b) {
            let Some(mix) = crate::dyes::mix_pair(a, b) else {
                self.message(username, crate::dyes::MIX_FAIL);
                return Some(true);
            };
            let added = {
                let player = self.players.get_mut(username)?;
                consume_two(player, used, target);
                player.add_item(mix.product, 1)
            };
            if added {
                self.message(username, &crate::dyes::mix_message(mix.name));
                self.send_item_panels(username);
            }
            return Some(true);
        }
        // goblin mail + dye -> the dyed goblin mail
        let mail = if a == ITEM_GOBLIN_MAIL {
            Some((used, b, target))
        } else if b == ITEM_GOBLIN_MAIL {
            Some((target, a, used))
        } else {
            None
        };
        if let Some((mail_slot, dye_id, dye_slot)) = mail {
            let Some((product, colour)) = crate::dyes::mail_for_dye(dye_id) else {
                return Some(false);
            };
            let added = {
                let player = self.players.get_mut(username)?;
                consume_two(player, dye_slot, mail_slot);
                player.add_item(product, 1)
            };
            if added {
                self.message(username, &crate::dyes::mail_message(colour));
                self.send_item_panels(username);
            }
            return Some(true);
        }
        // any dyeable cape + dye -> the coloured cape (and an empty vial)
        let cape = if crate::dyes::is_cape(a) && crate::dyes::cape_for_dye(b).is_some() {
            Some((used, b, target))
        } else if crate::dyes::is_cape(b) && crate::dyes::cape_for_dye(a).is_some() {
            Some((target, a, used))
        } else {
            None
        };
        if let Some((cape_slot, dye_id, dye_slot)) = cape {
            let Some(product) = crate::dyes::cape_for_dye(dye_id) else {
                return Some(false);
            };
            let added = {
                let player = self.players.get_mut(username)?;
                consume_two(player, dye_slot, cape_slot);
                player.add_item(product, 1) && player.add_item(crate::dyes::VIAL, 1)
            };
            if added {
                self.message(username, crate::dyes::CAPE_DYED_MSG);
                self.send_item_panels(username);
            }
            return Some(true);
        }
        None
    }

    // ---- fletching (#65) -----------------------------------------------------

    /// Knife + log: a single-recipe log crafts at once; a log with several
    /// products opens the option menu (the dialogue box doubles as the
    /// skill menu for this rewrite).
    fn knife_on_log(&mut self, username: &str, log: u16) -> bool {
        let recipes = crate::fletching::log_recipes(log);
        let Some(first) = recipes.first().copied() else {
            return false;
        };
        if recipes.len() == 1 {
            return self.craft_from_log(username, log, first.product);
        }
        let options: Vec<String> = recipes
            .iter()
            .map(|row| self.item_defs.name(row.product).to_string())
            .collect();
        let line = format!(
            "What would you like to make from the {}?",
            self.item_defs.name(log)
        );
        {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            if player.count_item(crate::fletching::KNIFE) == 0 {
                return false;
            }
            player.pending_fletch = Some(log);
            player.pending_lamp = None; // one menu at a time
            player.pending_jewellery = None;
        }
        self.send_to(
            username,
            &packets::encode_dialogue(&packets::DialogueView {
                npc_index: 0,
                name: "Fletching".into(),
                line,
                options,
            }),
        );
        true
    }

    /// Carves one log into `product` (the menu choice lands here).
    fn craft_from_log(&mut self, username: &str, log: u16, product: u16) -> bool {
        let Some(row) = crate::fletching::log_recipes(log)
            .into_iter()
            .find(|row| row.product == product)
            .copied()
        else {
            return false;
        };
        let level = match self.players.get(username) {
            Some(player) => player.skills.levels()[skill_id::FLETCHING],
            None => return false,
        };
        let name = self.item_defs.name(product).to_string();
        if level < row.level {
            let friendly = friendly_name(&name);
            self.message(
                username,
                &format!(
                    "You need a Fletching skill of {} or above to make {} {friendly}.",
                    row.level,
                    a_or_an(&friendly)
                ),
            );
            return true;
        }
        let (amount, xp) = (row.amount as u32, row.xp);
        {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            if player.count_item(crate::fletching::KNIFE) == 0 || player.count_item(log) == 0 {
                return false;
            }
            remove_items(player, log, 1);
            player.add_item(product, amount);
        }
        if product == crate::fletching::ARROW_SHAFT {
            self.message(
                username,
                &format!("You carefully cut the wood into {amount} arrow shafts."),
            );
        } else {
            let friendly = friendly_name(&name);
            self.message(
                username,
                &format!(
                    "You carefully cut the wood into {} {friendly}.",
                    a_or_an(&friendly)
                ),
            );
        }
        self.send_item_panels(username);
        self.diary_event(username, diary::Event::Carve(product));
        self.award_xp(username, skill_id::FLETCHING, xp);
        true
    }

    /// Bowstring / crossbow string + unstrung bow -> strung bow.
    fn string_bow(&mut self, username: &str, row: &crate::fletching::StringRecipe) -> bool {
        let level = match self.players.get(username) {
            Some(player) => player.skills.levels()[skill_id::FLETCHING],
            None => return false,
        };
        if level < row.level {
            self.message(
                username,
                &format!("You need a fletching level of {} to do this.", row.level),
            );
            return true;
        }
        let (strung, xp) = (row.strung, row.xp);
        {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            if player.count_item(row.unstrung) == 0 || player.count_item(row.string) == 0 {
                return false;
            }
            remove_items(player, row.unstrung, 1);
            remove_items(player, row.string, 1);
            player.add_item(strung, 1);
        }
        self.message(username, "You add a string to the bow.");
        self.send_item_panels(username);
        self.award_xp(username, skill_id::FLETCHING, xp);
        true
    }

    /// Feather + arrow shaft -> headless arrows (up to 15 per step).
    fn attach_feathers(&mut self, username: &str) -> bool {
        let amount = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            pack_count(player, crate::fletching::ARROW_SHAFT)
                .min(pack_count(player, crate::fletching::FEATHER))
                .min(15)
        };
        if amount == 0 {
            return false;
        }
        {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            remove_items(player, crate::fletching::ARROW_SHAFT, amount);
            remove_items(player, crate::fletching::FEATHER, amount);
            player.add_item(crate::fletching::HEADLESS_ARROW, amount);
        }
        let msg = if amount == 1 {
            "You attach a feather to a shaft.".to_string()
        } else {
            format!("You attach feathers to {amount} arrow shafts.")
        };
        self.message(username, &msg);
        self.send_item_panels(username);
        self.award_xp(username, skill_id::FLETCHING, amount as f64);
        true
    }

    /// Headless arrow + arrowhead -> arrows (up to 15 per step).
    fn tip_arrows(&mut self, username: &str, row: &crate::fletching::ArrowRecipe) -> bool {
        let level = match self.players.get(username) {
            Some(player) => player.skills.levels()[skill_id::FLETCHING],
            None => return false,
        };
        if level < row.level {
            self.message(
                username,
                &format!("You need a fletching level of {} to do this.", row.level),
            );
            return true;
        }
        let amount = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            pack_count(player, crate::fletching::HEADLESS_ARROW)
                .min(pack_count(player, row.tip))
                .min(15)
        };
        if amount == 0 {
            return false;
        }
        let (arrow, xp) = (row.arrow, row.xp * amount as f64);
        {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            remove_items(player, crate::fletching::HEADLESS_ARROW, amount);
            remove_items(player, row.tip, amount);
            player.add_item(arrow, amount);
        }
        let msg = if amount == 1 {
            "You attach an arrow head to an arrow shaft.".to_string()
        } else {
            format!("You attach arrow heads to {amount} arrow shafts.")
        };
        self.message(username, &msg);
        self.send_item_panels(username);
        self.award_xp(username, skill_id::FLETCHING, xp);
        true
    }

    /// Feather + unfinished bolt -> finished bolts (up to 10 per step).
    fn finish_bolts(&mut self, username: &str, row: &crate::fletching::BoltRecipe) -> bool {
        let level = match self.players.get(username) {
            Some(player) => player.skills.levels()[skill_id::FLETCHING],
            None => return false,
        };
        if level < row.level {
            self.message(
                username,
                &format!("You need a fletching level of {} to do this.", row.level),
            );
            return true;
        }
        let amount = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            pack_count(player, crate::fletching::FEATHER)
                .min(pack_count(player, row.unfinished))
                .min(10)
        };
        if amount == 0 {
            return false;
        }
        let (bolt, xp) = (row.bolt, row.xp * amount as f64);
        {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            remove_items(player, crate::fletching::FEATHER, amount);
            remove_items(player, row.unfinished, amount);
            player.add_item(bolt, amount);
        }
        let msg = if amount == 1 {
            "You attach a feather to a bolt.".to_string()
        } else {
            format!("You fletch {amount} bolts")
        };
        self.message(username, &msg);
        self.send_item_panels(username);
        self.award_xp(username, skill_id::FLETCHING, xp);
        true
    }

    // ---- god books (#108) ----------------------------------------------------

    /// "Check" on a damaged book: reports which of the four pages are in.
    fn check_book(&mut self, username: &str, slot: u8) -> bool {
        let (book_idx, pages) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return false;
            };
            let Some(book_idx) = crate::godbooks::book_for_damaged(stack.id) else {
                return false;
            };
            let pages = if player.god_book == book_idx as u8 {
                player.god_pages
            } else {
                0
            };
            (book_idx, pages)
        };
        for line in crate::godbooks::check_lines(book_idx, pages) {
            self.message(username, &line);
        }
        true
    }

    /// "Preach" on a filled book: opens the sermon menu.
    fn preach_menu(&mut self, username: &str, slot: u8) -> bool {
        let book_idx = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return false;
            };
            let Some(book_idx) = crate::godbooks::book_for_filled(stack.id) else {
                return false;
            };
            book_idx
        };
        let book = &crate::godbooks::BOOKS[book_idx];
        if let Some(player) = self.players.get_mut(username) {
            player.pending_book = Some(book_idx as u8);
            player.pending_fletch = None;
            player.pending_lamp = None;
            player.pending_jewellery = None;
            player.pending_jossik = false;
        }
        let options = vec![
            "Weddings".to_string(),
            "Last Rites".to_string(),
            "Blessings".to_string(),
            "Preaching".to_string(),
        ];
        self.send_to(
            username,
            &packets::encode_dialogue(&packets::DialogueView {
                npc_index: 0,
                name: book.name.into(),
                line: "Choose a sermon.".into(),
                options,
            }),
        );
        true
    }

    /// Plays the chosen sermon: upstream `HOLY_DIALOGUE.say` (animation,
    /// the line, then the "Amen" line for a preaching).
    fn preach_sermon(&mut self, username: &str, book_idx: u8, option: u8) {
        let Some(book) = crate::godbooks::BOOKS.get(book_idx as usize) else {
            return;
        };
        let (line, preach) = match option {
            0 => (book.wedding, false),
            1 => (book.last_rites, false),
            2 => (book.blessing, false),
            3 => {
                let idx = (self.tick_count as usize) % book.preachings.len();
                (book.preachings[idx], true)
            }
            _ => return,
        };
        self.play_sequence(username, book.animation);
        self.message(username, line);
        if preach {
            self.message(username, book.amen);
        }
    }

    /// Puts a page into its damaged book (#108, `GodBook.insertPage`).
    /// Completing the fourth page turns the damaged book into the filled
    /// book and announces the symbols it can bless.
    #[allow(clippy::too_many_arguments)]
    fn insert_god_page(
        &mut self,
        username: &str,
        used: u8,
        target: u8,
        a: u16,
        b: u16,
        book_idx: usize,
        page_idx: usize,
    ) -> bool {
        let book = &crate::godbooks::BOOKS[book_idx];
        let (book_id, filled_id, page_id) = (book.damaged, book.filled, book.pages[page_idx]);
        let page_slot = if a == page_id { used } else { target };
        let pages_before = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            if player.god_book == book_idx as u8 {
                player.god_pages
            } else {
                0
            }
        };
        if pages_before & (1 << page_idx) != 0 {
            self.message(username, "The book already has that page.");
            return true;
        }
        let pages = pages_before | (1 << page_idx);
        let complete = pages == 0b1111;
        let Some(player) = self.players.get_mut(username) else {
            return false;
        };
        let remove_page = match player.inventory.get_mut(page_slot as usize) {
            Some(stack) => {
                stack.amount = stack.amount.saturating_sub(1);
                stack.amount == 0
            }
            None => false,
        };
        if remove_page {
            player.inventory.remove(page_slot as usize);
        }
        if complete {
            if let Some(stack) = player.inventory.iter_mut().find(|s| s.id == book_id) {
                stack.id = filled_id;
            }
            player.god_book = rs2009_db::saves::no_god_book();
            player.god_pages = 0;
        } else {
            player.god_book = book_idx as u8;
            player.god_pages = pages;
        }
        drop(player);
        self.message(username, "You add the page to the book...");
        if complete {
            self.message(username, "The book is now complete!");
            self.message(
                username,
                &format!(
                    "You can now use it to bless {}!",
                    crate::godbooks::bless_target_name(book_idx)
                ),
            );
        }
        self.send_item_panels(username);
        true
    }

    /// Uses a filled book on a symbol (#108, `GodBookListeners.bless`):
    /// needs Prayer 50 and 4 prayer points, drains the points and swaps
    /// the symbol for its blessed version.
    #[allow(clippy::too_many_arguments)]
    fn bless_symbol(
        &mut self,
        username: &str,
        used: u8,
        target: u8,
        a: u16,
        b: u16,
        _book_idx: usize,
        symbol: u16,
        product: u16,
    ) -> bool {
        let (level, points) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            (
                player.skills.levels()[skill_id::PRAYER],
                player.prayer_points,
            )
        };
        if level < 50 {
            self.message(
                username,
                "You need a Prayer level of at least 50 in order to do this.",
            );
            return true;
        }
        if points < 4 {
            self.message(
                username,
                "You need at least 4 prayer points in order to do this.",
            );
            return true;
        }
        let symbol_slot = if a == symbol { used } else { target };
        self.message(
            username,
            &format!("You bless the {}.", crate::godbooks::symbol_name(symbol)),
        );
        if let Some(player) = self.players.get_mut(username) {
            player.prayer_points = player.prayer_points.saturating_sub(4);
            if let Some(stack) = player.inventory.get_mut(symbol_slot as usize) {
                stack.id = product;
            }
        }
        self.send_item_panels(username);
        true
    }

    /// Jossik's damaged-book sale (#108, `JossikDialogue`): each book
    /// costs 5000 coins.
    fn jossik_talk(&mut self, username: &str, index: u16) -> bool {
        if let Some(player) = self.players.get_mut(username) {
            player.pending_jossik = true;
            player.pending_book = None;
            player.pending_fletch = None;
            player.pending_lamp = None;
            player.pending_jewellery = None;
        }
        let mut options: Vec<String> = crate::godbooks::BOOKS
            .iter()
            .map(|b| b.name.to_string())
            .collect();
        options.push("Don't buy anything.".to_string());
        self.send_to(
            username,
            &packets::encode_dialogue(&packets::DialogueView {
                npc_index: index,
                name: "Jossik".into(),
                line: "Funnily enough I have! I found some books in caskets just the other day! I'll sell one to you for 5000 coins; what do you say?".into(),
                options,
            }),
        );
        true
    }

    /// Buys one damaged book from Jossik (option 3 = cancel).
    fn buy_god_book(&mut self, username: &str, option: u8) {
        let Some(book) = crate::godbooks::BOOKS.get(option as usize) else {
            return;
        };
        let (coins, has_space) = {
            let Some(player) = self.players.get(username) else {
                return;
            };
            (player.count_item(995), player.inventory.len() < 28)
        };
        if coins < crate::godbooks::BOOK_PRICE {
            self.message(username, "Sorry, I don't seem to have enough coins.");
            return;
        }
        if !has_space {
            self.message(username, "Sorry, I don't have enough inventory space.");
            return;
        }
        if let Some(player) = self.players.get_mut(username) {
            remove_items(player, 995, crate::godbooks::BOOK_PRICE);
            player.add_item(book.damaged, 1);
        }
        self.message(username, "Here you go!");
        self.send_item_panels(username);
    }

    /// Lights a light source with a tinderbox (#110, upstream
    /// `LightSourceLighter`). Checks the region, the Firemaking level and
    /// swaps the unlit item for its lit id.
    fn ignite_source(&mut self, username: &str, slot: u8) -> bool {
        let (id, pos, level, has_tinder) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize).copied() else {
                return false;
            };
            (
                stack.id,
                player.position,
                player.skills.levels()[skill_id::FIREMAKING],
                player.count_item(ITEM_TINDERBOX) > 0,
            )
        };
        let Some(light) = crate::lights::for_raw(id) else {
            return false;
        };
        if !has_tinder {
            self.message(username, "You need a tinderbox to light this.");
            return true;
        }
        if crate::lights::tinderbox_damp(pos) {
            self.message(
                username,
                "Your tinderbox is damp from the sea crossing. It won't work here.",
            );
            return true;
        }
        if level < light.level {
            self.message(
                username,
                &format!(
                    "You need a Firemaking level of at least {} to light this.",
                    light.level
                ),
            );
            return true;
        }
        if let Some(player) = self.players.get_mut(username) {
            player.inventory[slot as usize].id = light.lit;
        }
        self.send_item_panels(username);
        self.update_darkness(username);
        true
    }

    /// Extinguishes a lit light source (#110, upstream
    /// `LightSourceExtinguisher`): swaps it for the unlit id. Refused in a
    /// dark zone or in the Temple of Ikov basement.
    fn extinguish_source(&mut self, username: &str, slot: u8) -> bool {
        let (lit, pos) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return false;
            };
            (stack.id, player.position)
        };
        let Some(light) = crate::lights::for_lit(lit) else {
            return false;
        };
        if crate::lights::blocks_removal(pos) {
            self.message(
                username,
                &format!(
                    "Extinguishing the {} would leave you without a light source.",
                    light.name
                ),
            );
            return true;
        }
        if let Some(player) = self.players.get_mut(username) {
            player.inventory[slot as usize].id = light.raw;
        }
        self.send_item_panels(username);
        self.update_darkness(username);
        true
    }

    /// Sends the darkness overlay frame when the player's overlay changed
    /// (#110). Safe to call after any movement or light-source change.
    fn update_darkness(&mut self, username: &str) {
        let frame = {
            let Some(player) = self.players.get_mut(username) else {
                return;
            };
            crate::lights::sync(
                &mut player.dark_overlay,
                player.position,
                &player.inventory,
                &player.equipment,
            )
            .map(packets::encode_overlay)
        };
        if let Some(frame) = frame {
            self.send_to(username, &frame);
        }
    }

    /// Lights logs with a tinderbox: spawns a fire object on the player's
    /// tile that burns for ~60 ticks (36 s) and enables cooking there.
    fn light_item(&mut self, username: &str, slot: u8) -> bool {
        let is_source = self
            .players
            .get(username)
            .and_then(|p| p.inventory.get(slot as usize))
            .is_some_and(|s| crate::lights::for_raw(s.id).is_some());
        if is_source {
            return self.ignite_source(username, slot);
        }
        if let Some((bow, log)) = self.players.get(username).and_then(|p| {
            let log = p.inventory.get(slot as usize)?.id;
            let bow = [841, 839, 843, 845, 849, 847, 853, 851, 857, 855, 861, 859]
                .into_iter()
                .find(|&id| p.inventory_count(id) > 0)?;
            (p.inventory_count(590) == 0).then_some((bow, log))
        }) {
            if self.barbarian_items(username, bow, log) {
                return true;
            }
        }
        {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return false;
            };
            if stack.id != ITEM_LOGS {
                self.message(username, "You can only light logs.");
                return true;
            }
            if player.count_item(ITEM_TINDERBOX) == 0 {
                self.message(username, "You need a tinderbox to light a fire.");
                return true;
            }
            let level = player.skills.levels()[skill_id::FIREMAKING];
            if level < 1 {
                self.message(username, "You need Firemaking level 1 to do that.");
                return true;
            }
        }
        let fire_at = self
            .players
            .get(username)
            .map(|p| p.position)
            .expect("player exists");
        let Some(player) = self.players.get_mut(username) else {
            return false;
        };
        stack_decrement(player, slot);
        // the fire object: depleted until it burns out, then gone
        self.objects.push(LiveObject {
            obj_id: OBJECT_FIRE,
            position: fire_at,
            respawn_at: None,
            restore_id: None,
        });
        self.broadcast(&packets::encode_object_update(&packets::ObjectView {
            x: fire_at.x,
            y: fire_at.y,
            plane: fire_at.plane,
            obj_id: OBJECT_FIRE,
            depleted: 0,
        }));
        self.play_sequence(username, 733);
        self.message(username, "You light a fire and the logs begin to burn.");
        self.send_item_panels(username);
        self.add_player_xp(username, skill_id::FIREMAKING, 40.0);
        // schedule burnout
        self.fires_started.push((fire_at, self.tick_count + 100));
        self.diary_event(username, diary::Event::Fire);
        self.tutorial_event(username, tutorial::Action::FinishingFire);
        true
    }

    /// Cooks one raw item from the pack (needs a fire/range adjacent).
    fn cook_from_pack(&mut self, username: &str, slot: u8) -> bool {
        let near_heat = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            self.objects.iter().any(|o| {
                o.ready()
                    && matches!(o.obj_id, OBJECT_FIRE | OBJECT_RANGE)
                    && chebyshev(&o.position, &player.position) <= 1
            })
        };
        if !near_heat {
            self.message(
                username,
                "You need to stand next to a fire or a cooking range.",
            );
            return true;
        }
        if self
            .players
            .get(username)
            .and_then(|p| p.inventory.get(slot as usize))
            .is_some_and(|s| s.id == 2148)
        {
            return self.heroes_cook(username);
        }
        let Some(player) = self.players.get_mut(username) else {
            return false;
        };
        let raw = player
            .inventory
            .get(slot as usize)
            .map(|s| s.id)
            .unwrap_or(0);
        let Some((cooked, burnt, xp, req)) = raw_food(raw) else {
            self.message(username, "You can't cook that.");
            return true;
        };
        let level = player.skills.levels()[skill_id::COOKING];
        if level < req {
            self.message(
                username,
                &format!("You need Cooking level {req} to cook that."),
            );
            return true;
        }
        // burn chance: stops burning at (req + 33) cooking
        let stop_at = req + 33;
        let burn = if let Some((low, high)) =
            adventures::family_crest::supplies::cooking_curve(player, raw)
        {
            1.0 - crate::thieving::success_chance(low as f64, high as f64, level)
        } else if level >= stop_at || capes::grants(&player.equipment, skill_id::COOKING) {
            0.0
        } else {
            ((stop_at - level) as f64 / 33.0 * 0.55).clamp(0.02, 0.55)
        };
        stack_decrement(player, slot);
        let tutorial_shrimp = raw == 317 && matches!(player.tutorial_step, Some(14 | 15));
        let burns = if tutorial_shrimp {
            player.tutorial_step == Some(14)
        } else {
            rand::thread_rng().gen::<f64>() < burn
        };
        let product = if burns { burnt } else { cooked };
        let _ = player.add_item(product, 1);
        let msg = if product == burnt {
            "You accidentally burn the food.".to_string()
        } else {
            "You successfully cook the food.".to_string()
        };
        self.play_sequence(username, 897);
        self.message(username, &msg);
        self.send_item_panels(username);
        if !burns {
            self.diary_event(username, diary::Event::Cook);
        }
        if !burns || !tutorial_shrimp {
            self.award_xp(username, skill_id::COOKING, xp);
        }
        if tutorial_shrimp {
            self.tutorial_event(username, tutorial::Action::CookShrimp(!burns));
        }
        true
    }

    fn equip_item(&mut self, username: &str, slot: u8) -> bool {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        // phase 1: validate against the definition + skill levels
        let (stack, def_slot, two_handed, item_name) = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize).copied() else {
                return false;
            };
            let Some(def) = self.item_defs.get(stack.id) else {
                self.message(username, "You can't wear that.");
                return false;
            };
            if stack.id == 4587 && player.quests.get(&48) != Some(&crate::quests::STAGE_COMPLETE) {
                self.message(
                    username,
                    "Complete Monkey Madness to wield a dragon scimitar.",
                );
                return false;
            }
            if def.name.to_ascii_lowercase().contains("hasta")
                && player.barbarian_training.stages
                    [rs2009_protocol::adventures::barbarian_training::HASTA]
                    < 2
            {
                self.message(
                    username,
                    "Make a hasta during Otto's training before equipping one.",
                );
                return false;
            }
            if !player.can_wear_cape(stack.id) {
                self.message(username, "You haven't earned the right to wear that yet.");
                return false;
            }
            if !def.equipable {
                self.message(username, "You can't wear that.");
                return false;
            }
            let levels = player.skills.levels();
            for (skill, level) in &def.requirements {
                if levels[*skill as usize] < *level {
                    let label = crate::SKILL_NAMES
                        .get(*skill as usize)
                        .copied()
                        .unwrap_or("that skill");
                    self.message(
                        username,
                        &format!("You need {label} level {level} to equip this."),
                    );
                    return false;
                }
            }
            (stack, def.equipment_slot, def.two_handed, def.name.clone())
        };
        // phase 2: mutate the pack / worn items
        let equipped = {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            // The two-handed bow can displace both a sword and shield.
            // Move the incoming stack first and roll back the whole swap if
            // the pack cannot hold both. Merging equipped ammo must not lose
            // the previously worn stack when the pack row is removed.
            let before = player.inventory.clone();
            player.inventory.remove(slot as usize);
            let mut equipment = player.equipment.clone();
            let mut incoming = stack;
            let mut fits = true;
            equipment.retain(|s| {
                let Some(d) = self.item_defs.get(s.id) else {
                    return true;
                };
                if s.id == stack.id && Player::stackable(s.id) {
                    if let Some(total) = incoming.amount.checked_add(s.amount) {
                        incoming.amount = total;
                    } else {
                        fits = false;
                    }
                    return false;
                }
                let conflicts = d.equipment_slot == def_slot
                    || (def_slot == crate::items::slot::SHIELD
                        && d.equipment_slot == crate::items::slot::WEAPON
                        && d.two_handed)
                    || (def_slot == crate::items::slot::WEAPON
                        && two_handed
                        && d.equipment_slot == crate::items::slot::SHIELD);
                if conflicts {
                    fits &= player.add_item(s.id, s.amount);
                }
                !conflicts
            });
            if fits {
                equipment.push(incoming);
                player.equipment = equipment;
                Some(())
            } else {
                player.inventory = before;
                None
            }
        };
        if equipped.is_none() {
            self.message(username, "You don't have enough inventory space.");
            return false;
        }
        if def_slot == crate::items::slot::WEAPON || def_slot == crate::items::slot::SHIELD {
            self.disarm_special(username);
        }
        self.message(username, &format!("You equip the {item_name}."));
        self.send_item_panels(username);
        self.announce_max_hit(username);
        self.update_darkness(username);
        self.tutorial_event(username, tutorial::Action::Wear(stack.id));
        true
    }

    /// Takes one equipped item off into the pack.
    fn unequip_item(&mut self, username: &str, slot: u8) -> bool {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        let outcome = {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            let Some(stack) = player.equipment.get(slot as usize).copied() else {
                return false;
            };
            if !player.add_item(stack.id, stack.amount) {
                None
            } else {
                player.equipment.remove(slot as usize);
                Some(stack)
            }
        };
        let Some(stack) = outcome else {
            self.message(username, "You don't have enough inventory space.");
            return false;
        };
        let name = self.item_defs.name(stack.id).to_string();
        if self
            .item_defs
            .get(stack.id)
            .is_some_and(|d| d.equipment_slot == crate::items::slot::WEAPON)
        {
            self.disarm_special(username);
        }
        self.message(username, &format!("You remove the {name}."));
        self.send_item_panels(username);
        self.announce_max_hit(username);
        self.update_darkness(username);
        true
    }

    /// Drops an inventory item onto the player's tile.
    fn drop_item(&mut self, username: &str, slot: u8) -> bool {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        // dropping the only light source in a dark zone is refused (#110)
        if let Some(player) = self.players.get(username) {
            if let Some(stack) = player.inventory.get(slot as usize) {
                if let Some(light) = crate::lights::for_lit(stack.id) {
                    if crate::lights::blocks_removal(player.position) {
                        self.message(
                            username,
                            &format!(
                                "Dropping the {} would leave you without a light source.",
                                light.name
                            ),
                        );
                        return true;
                    }
                }
            }
        }
        let outcome = {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            let Some(stack) = player.inventory.get(slot as usize).copied() else {
                return false;
            };
            let tile = player.position;
            player.inventory.remove(slot as usize);
            (stack, tile)
        };
        let (stack, tile) = outcome;
        // a dropped mining helmet goes out (upstream LightSourceListeners)
        let (dropped_id, went_out) = if stack.id == 5013 {
            (5014, true)
        } else {
            (stack.id, false)
        };
        self.spawn_ground_item(dropped_id, stack.amount, tile);
        let name = self.item_defs.name(stack.id).to_string();
        self.message(username, &format!("You drop the {name}."));
        if went_out {
            self.message(username, "The helmet goes out as you drop it.");
        }
        self.send_item_panels(username);
        self.update_darkness(username);
        true
    }

    // ---- NPC interaction: talk, dialogue, shops, shear, milk (##46 ##47) ---

    /// Starts (or resumes) a conversation with an NPC: quest dialogue,
    /// shop opening, shearing or milking, depending on the NPC and the
    /// player's pack. Returns true when the click was handled.
    pub fn talk_to(&mut self, username: &str, index: u16) -> bool {
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        if let Some(p) = self.players.get_mut(username) {
            p.jungle_search = None;
        }
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        if self.own_follower(username, index) {
            return true;
        }
        if let Some(p) = self.players.get_mut(username) {
            p.pending_travel = None;
            p.pending_farm = None;
        }
        if self
            .players
            .get(username)
            .and_then(construction::inside)
            .is_some()
        {
            return false;
        }
        // which NPC is this?
        let (npc_id, npc_pos) = {
            let Some(npc) = self.npcs.iter().find(|n| n.index == index && n.alive()) else {
                return false;
            };
            (npc.npc_id, npc.position)
        };
        if self.approach_interaction(username, npc_pos, Interaction::Talk(index), None) {
            return true;
        }
        if let Some(player) = self.players.get_mut(username) {
            if matches!(
                player.dialogue,
                Some((
                    _,
                    slayer::DIALOGUE
                        | competition::DIALOGUE
                        | arenas::DIALOGUE
                        | activities::DIALOGUE
                        | skilling_games::DIALOGUE
                        | summoning::DIALOGUE
                        | construction::DIALOGUE
                        | trails::DIALOGUE,
                    _
                ))
            ) {
                player.dialogue = None;
            }
        }
        // a new conversation abandons an open skill menu (fletching/lamp/
        // jewellery)
        if let Some(player) = self.players.get_mut(username) {
            player.pending_fletch = None;
            player.pending_lamp = None;
            player.pending_jewellery = None;
        }
        let Some(player) = self.players.get(username) else {
            return false;
        };
        // reach gate: talk within 2 tiles (or get pulled adjacent below)
        if player.position.plane != npc_pos.plane || chebyshev(&player.position, &npc_pos) > 3 {
            self.message(username, "You need to get closer to do that.");
            return true;
        }
        if self.activity_talk(username, index, npc_id) {
            return true;
        }
        if self.barbarian_talk(username, npc_id, npc_pos, index) {
            return true;
        }
        if self.rag_talk(username, npc_id, npc_pos, index) {
            return true;
        }
        if self.tribal_talk(username, npc_id, npc_pos, index) {
            return true;
        }
        if self.curse_talk(username, npc_id, npc_pos, index) {
            return true;
        }
        if self.digsite_talk(username, npc_id, npc_pos, index) {
            return true;
        }
        if self.golem_talk(username, npc_id, npc_pos, index) {
            return true;
        }
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        if self.family_talk(username, npc_id, npc_pos, index) {
            return true;
        }
        if self.adventure_event(username, Kind::Talk, npc_id, npc_pos, index) {
            return true;
        }
        let player = &self.players[username];
        if matches!(npc_id, 494 | 495) && player.tutorial_step.is_none() {
            self.players.get_mut(username).unwrap().deposit_only = false;
            self.send_bank_panel(username);
            self.send_to(username, &[packets::OPCODE_OPEN_BANK]);
            return true;
        }
        if rs2009_protocol::exchange::is_clerk(npc_id) {
            self.show_exchange(username, true);
            return true;
        }
        if npc_id == 952 && player.tutorial_step.is_some() {
            return self.object_action(username, npc_pos.x, npc_pos.y);
        }
        if matches!(npc_id, 494 | 495)
            && player.tutorial_step.is_some_and(|s| s >= 56)
            && tutorial::on_island(npc_pos)
        {
            self.send_bank_panel(username);
            self.send_to(username, &[packets::OPCODE_OPEN_BANK]);
            self.tutorial_event(username, tutorial::Action::Bank);
            return true;
        }
        if tutorial::tutor_name(npc_id).is_some() && player.tutorial_step.is_some() {
            return self.tutorial_talk(username, npc_id, index);
        }
        if let Some(player) = self.players.get_mut(username) {
            player.tutorial_talking = None;
        }
        if farming::worker(npc_id) {
            self.farm_npc(username, index);
            return true;
        }
        if travel::is_operator(npc_id) && self.start_travel(username, index, npc_pos) {
            return true;
        }
        if self.trail_talk(username, index, npc_id) {
            return true;
        }
        if self.hunter_npc(username, index, npc_id) {
            return true;
        }
        if let Some(master) = slayer::master(npc_id) {
            self.slayer_menu(username, index, master, 0);
            return true;
        }
        if npc_id == crate::godbooks::JOSSIK {
            return self.jossik_talk(username, index);
        }
        let Some(player) = self.players.get(username) else {
            return false;
        };
        // Quest dialogue wins while the quest is still active: several
        // shopkeepers (Aubury, Oziach, Sedridor) also hand out quest steps.
        let quest_pending = crate::quests::quest_of_npc(npc_id)
            .map(|q| *player.quests.get(&q).unwrap_or(&0) < 100)
            .unwrap_or(false);
        // shops: any of the shopkeeper ids opens the store
        if !quest_pending {
            if let Some(shop) = crate::shops::shop_of_npc(npc_id) {
                self.open_shop(username, shop, index);
                return true;
            }
        }
        if !quest_pending && rs2009_protocol::capes::master(npc_id).is_some() {
            return self.cape_shop(username, index);
        }
        // sheep shearing (Sheep Shearer active and shears carried)
        if matches!(npc_id, 42 | 43 | 5148..=5165) {
            let quest = crate::quests::quest_id::SHEEP_SHEARER;
            let stage = *player.quests.get(&quest).unwrap_or(&0);
            if stage == 1 && player.count_item(ITEM_SHEARS) > 0 {
                let gained = {
                    let Some(player) = self.players.get_mut(username) else {
                        return false;
                    };
                    player.add_item(ITEM_WOOL, 1)
                };
                self.message(username, "You shear the sheep and get some wool.");
                if gained {
                    self.send_item_panels(username);
                } else {
                    self.message(username, "Your pack is full.");
                }
                return true;
            }
            self.message(
                username,
                if stage != 1 {
                    "The sheep has nothing for you."
                } else {
                    "You need shears to shear this sheep."
                },
            );
            return true;
        }
        // cows: milking with a bucket in the pack
        if matches!(npc_id, 81 | 955 | 1767 | 3309) {
            if player.count_item(ITEM_BUCKET) > 0 {
                // replace one empty bucket with a full one
                let done = {
                    let Some(player) = self.players.get_mut(username) else {
                        return false;
                    };
                    let mut done = false;
                    for stack in player.inventory.iter_mut() {
                        if stack.id == ITEM_BUCKET {
                            stack.id = ITEM_MILK;
                            done = true;
                            break;
                        }
                    }
                    done
                };
                if done {
                    self.message(username, "You milk the cow.");
                    self.send_item_panels(username);
                }
                return true;
            }
            self.message(username, "The cow stares at you blankly.");
            return true;
        }
        // quest dialogues — an NPC may act in several quests (the Duke is
        // both Rune Mysteries and Dragon Slayer); the in-progress quest
        // takes the conversation, then not-started, then completed
        let mut stages: Vec<(u8, u8)> = crate::quests::actor_quests(npc_id)
            .iter()
            .map(|quest| (*quest, player.quests.get(quest).copied().unwrap_or(0)))
            .collect();
        stages.sort_by_key(|(_, stage)| match stage {
            1..=99 => 0, // in progress: the NPC is mid-quest with you
            0 => 1,      // not started: the NPC can introduce it
            _ => 2,      // completed: after-quest chatter
        });
        for (quest, stage) in stages {
            if let Some(tree) = crate::quests::tree_for(quest, npc_id, stage) {
                let node = tree.entry;
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = Some((index, quest, node));
                }
                let view = self.dialogue_node_view(index, npc_id, tree, node);
                self.send_to(username, &packets::encode_dialogue(&view));
                return true;
            }
        }
        // a quest NPC with no tree at this stage never fights back
        if !crate::quests::actor_quests(npc_id).is_empty() {
            let name = crate::quests::npc_label(npc_id);
            self.message(username, &format!("{name} has nothing to say right now."));
            return true;
        }
        if rs2009_protocol::adventures::actor(npc_id).is_some_and(|s| s.kind == Kind::Talk) {
            self.message(username, "There's nothing more to discuss right now.");
            return true;
        }
        // An unimplemented conversation must not turn a Talk-to request into
        // combat. Attack has its own command and original NPC menu slot.
        false
    }

    /// Rubs a dye (red/blue/orange) on a goblin mail in the pack —
    /// the Goblin Diplomacy armour colours.
    fn dye_item(&mut self, username: &str, slot: u8) {
        const MAIL: u16 = crate::world::ITEM_GOBLIN_MAIL;
        enum Outcome {
            Dyed(&'static str),
            NoMail,
            Nothing,
        }
        let outcome = {
            let Some(player) = self.players.get_mut(username) else {
                return;
            };
            let Some(stack) = player.inventory.get(slot as usize).copied() else {
                return;
            };
            let result = crate::dyes::mail_for_dye(stack.id);
            match result {
                Some((out, colour)) if player.count_item(MAIL) >= 1 => {
                    // consume one dye from this slot + one goblin mail
                    if stack.amount > 1 {
                        player.inventory[slot as usize].amount -= 1;
                    } else {
                        player.inventory.remove(slot as usize);
                    }
                    remove_items(player, MAIL, 1);
                    player.add_item(out, 1);
                    Outcome::Dyed(colour)
                }
                Some(_) => Outcome::NoMail,
                None => Outcome::Nothing,
            }
        };
        match outcome {
            Outcome::Dyed(colour) => {
                self.message(username, &crate::dyes::mail_message(colour));
                self.send_item_panels(username);
            }
            Outcome::NoMail => self.message(username, "You need a goblin mail to dye."),
            Outcome::Nothing => self.message(username, "Nothing interesting happens."),
        }
    }

    /// Aggie brews one dye (#109, upstream `AggieDialogue`): 5 coins plus
    /// the real ingredients, or her "you need" line.
    fn aggie_brew_dye(&mut self, username: &str, colour: u8) {
        let Some(brew) = crate::dyes::brew(colour) else {
            return;
        };
        let brewed = {
            let Some(player) = self.players.get_mut(username) else {
                return;
            };
            if player.count_item(995) < brew.coins
                || player.count_item(brew.ingredient) < brew.amount
            {
                false
            } else {
                remove_items(player, 995, brew.coins);
                remove_items(player, brew.ingredient, brew.amount);
                player.add_item(brew.product, 1)
            }
        };
        if brewed {
            self.message(username, brew.success);
            self.send_item_panels(username);
        } else {
            self.message(username, brew.failure);
        }
    }

    /// Builds the wire view of one dialogue node.
    fn dialogue_node_view(
        &self,
        index: u16,
        npc_id: u16,
        tree: &'static crate::quests::Tree,
        node: u8,
    ) -> packets::DialogueView {
        let name = crate::quests::npc_label(npc_id).to_string();
        let node = tree.node(node).expect("node exists");
        packets::DialogueView {
            npc_index: index,
            name,
            line: node.line.to_string(),
            options: node
                .options
                .iter()
                .map(|(label, _)| label.to_string())
                .collect(),
        }
    }

    /// A blank dialogue dismisses the client's modal option list.
    fn close_dialogue(&self, username: &str) {
        self.send_to(
            username,
            &packets::encode_dialogue(&packets::DialogueView::npc(0, "", "")),
        );
    }

    /// Advances the open dialogue by a chosen option (or click-to-continue).
    pub fn dialogue_choice(&mut self, username: &str, option: u8) {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return;
        }

        if self.tutorial_choice(username, option) || self.tutorial_smith_choice(username, option) {
            return;
        }
        if self.farm_choice(username, option) || self.travel_choice(username, option) {
            return;
        }
        // fletching menu (#65): a pending log has no quest dialogue state
        let pending = self
            .players
            .get_mut(username)
            .and_then(|player| player.pending_fletch.take());
        if let Some(log) = pending {
            let products: Vec<u16> = crate::fletching::log_recipes(log)
                .iter()
                .map(|row| row.product)
                .collect();
            if let Some(product) = products.get(option as usize).copied() {
                self.craft_from_log(username, log, product);
            }
            return;
        }
        // lamp skill picker (#112): group menu first, then the skill menu
        let pending_lamp = self
            .players
            .get_mut(username)
            .and_then(|player| player.pending_lamp.take());
        if let Some((slot, group)) = pending_lamp {
            match group {
                None => {
                    if (option as usize) < crate::lamps::SKILL_GROUPS.len() {
                        if let Some(player) = self.players.get_mut(username) {
                            player.pending_lamp = Some((slot, Some(option)));
                        }
                        self.send_lamp_skills(username, option);
                        return;
                    }
                }
                Some(chosen) => self.award_lamp(username, slot, chosen, option),
            }
            self.close_dialogue(username);
            return;
        }
        // enchanted jewellery destination menu (#107)
        let pending_jewellery = self
            .players
            .get_mut(username)
            .and_then(|player| player.pending_jewellery.take());
        if let Some((slot, family)) = pending_jewellery {
            self.teleport_with_jewellery(username, slot, family as usize, option);
            return;
        }
        // god book sermon menu (#108)
        let pending_book = self
            .players
            .get_mut(username)
            .and_then(|player| player.pending_book.take());
        if let Some(book_idx) = pending_book {
            self.preach_sermon(username, book_idx, option);
            return;
        }
        // Jossik's book sale menu (#108)
        let pending_jossik = self
            .players
            .get_mut(username)
            .is_some_and(|player| std::mem::take(&mut player.pending_jossik));
        if pending_jossik {
            self.buy_god_book(username, option);
            return;
        }
        let state = {
            let Some(player) = self.players.get(username) else {
                return;
            };
            player.dialogue
        };
        let Some((index, quest, node_id)) = state else {
            return;
        };
        if quest == adventures::kandarin_unlocks::DIALOGUE {
            self.kandarin_unlock_reply(username, index, node_id, option);
            return;
        }
        if quest == 68 {
            self.barbarian_reply(username, index, node_id, option);
            return;
        }
        if quest == 36 {
            self.rag_reply(username, index, node_id, option);
            return;
        }
        if quest == 39 {
            self.tribal_reply(username, index, node_id, option);
            return;
        }
        if quest == 26 {
            self.curse_reply(username, index, node_id, option);
            return;
        }
        if quest == 29 {
            self.digsite_reply(username, index, node_id, option);
            return;
        }
        if quest == 207 {
            self.golem_reply(username, index, node_id, option);
            return;
        }
        if quest == 40 {
            self.nature_spirit_reply(username, index, node_id, option);
            return;
        }
        if quest == 38 {
            self.jungle_reply(username, index, node_id, option);
            return;
        }
        if quest == 32 {
            self.family_reply(username, index, node_id, option);
            return;
        }
        if quest == 31 {
            self.tears_reply(username, index, node_id, option);
            return;
        }
        if quest == 204 {
            self.priest_reply(username, index, node_id, option);
            return;
        }
        if quest == 22 {
            self.recruitment_reply(username, index, node_id, option);
            return;
        }
        if quest == 23 {
            self.troll_reply(username, index, node_id, option);
            return;
        }
        if quest == 21 {
            self.heroes_reply(username, index, node_id, option);
            return;
        }
        if quest == 28 {
            self.lost_reply(username, index, node_id, option);
            return;
        }
        if quest == 27 {
            self.gertrude_reply(username, index, node_id, option);
            return;
        }
        if quest == 24 {
            self.witch_reply(username, index, node_id, option);
            return;
        }
        if quest == 20 {
            self.plateau_reply(username, index, node_id, option);
            return;
        }
        if let Some(q) = rs2009_protocol::adventures::find(quest) {
            self.adventure_reply(username, index, q, node_id as usize, option as usize);
            return;
        }
        if quest == competition::DIALOGUE {
            self.competition_choice(username, index, node_id, option);
            return;
        }
        if quest == activities::DIALOGUE {
            self.activity_choice(username, index, node_id, option);
            return;
        }
        if quest == arenas::DIALOGUE {
            self.arena_choice(username, index, node_id, option);
            return;
        }
        if quest == skilling_games::DIALOGUE {
            self.skilling_game_choice(username, index, node_id, option);
            return;
        }
        if quest == trails::DIALOGUE {
            self.trail_choice(username, index, node_id, option);
            return;
        }
        if quest == slayer::DIALOGUE {
            self.slayer_choice(username, index, node_id, option);
            return;
        }
        if quest == construction::DIALOGUE {
            self.house_choice(username, index, node_id, option);
            return;
        }
        if quest == summoning::DIALOGUE {
            self.summoning_choice(username, index, node_id, option);
            return;
        }
        let Some(player) = self.players.get(username) else {
            return;
        };
        let stage = *player.quests.get(&quest).unwrap_or(&0);
        let npc_id = self
            .npcs
            .iter()
            .find(|n| n.index == index)
            .map(|n| n.npc_id);
        let Some(npc_id) = npc_id else {
            if let Some(p) = self.players.get_mut(username) {
                p.dialogue = None;
            }
            return;
        };
        let Some(tree) = crate::quests::tree_for(quest, npc_id, stage) else {
            if let Some(p) = self.players.get_mut(username) {
                p.dialogue = None;
            }
            return;
        };
        let Some(node) = tree.node(node_id) else {
            if let Some(p) = self.players.get_mut(username) {
                p.dialogue = None;
            }
            return;
        };
        // click-to-continue on optionless nodes advances to the first
        // option's target when there is exactly one
        let target = if node.options.is_empty() {
            crate::quests::Target::End
        } else {
            let idx = option as usize;
            match node.options.get(idx) {
                Some((_, target)) => *target,
                None => crate::quests::Target::End,
            }
        };
        match target {
            crate::quests::Target::Node(next) => {
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = Some((index, quest, next));
                }
                let view = self.dialogue_node_view(index, npc_id, tree, next);
                self.send_to(username, &packets::encode_dialogue(&view));
            }
            crate::quests::Target::End => {
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = None;
                }
            }
            crate::quests::Target::Accept => {
                // requirement gates first (#58): QP and skill checks with the
                // real numbers before the quest can start
                let gate = crate::quests::quest_def(quest).and_then(|def| {
                    crate::quests::requirement_failure(
                        def,
                        player.quest_points,
                        player.skills.levels(),
                    )
                });
                if let Some(reason) = gate {
                    if let Some(p) = self.players.get_mut(username) {
                        p.dialogue = None;
                    }
                    self.message(username, &reason);
                    return;
                }
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = None;
                    player.quests.insert(quest, 1);
                    // the NPC hands out the starter items (bucket/pot/shears)
                    for (item, amount) in crate::quests::quest_def(quest)
                        .map(|d| d.starter_items)
                        .unwrap_or(&[])
                    {
                        player.add_item(*item, *amount);
                    }
                }
                let name = crate::quests::quest_def(quest)
                    .map(|q| q.name)
                    .unwrap_or("quest");
                self.message(username, &format!("You have started {name}."));
                self.send_item_panels(username);
                self.send_quest_list(username);
            }
            crate::quests::Target::Advance(stage) => {
                // mid-quest hand-ins (#58): the real items gate the step
                let needed = crate::quests::stage_consume(quest, stage);
                let missing: Vec<(u16, u32)> = needed
                    .iter()
                    .filter(|(item, amount)| player.count_item(*item) < *amount)
                    .copied()
                    .collect();
                if !missing.is_empty() {
                    // keep the dialogue open; tell the player what's missing
                    let names: Vec<String> = missing
                        .iter()
                        .map(|(item, amount)| format!("{}x {}", amount, item_name(*item)))
                        .collect();
                    self.message(username, &format!("You don't have {}.", names.join(", ")));
                    return;
                }
                let granted = crate::quests::stage_grant(quest, stage).to_vec();
                let teleport = crate::quests::stage_teleport(quest, stage);
                {
                    let Some(player) = self.players.get_mut(username) else {
                        return;
                    };
                    player.dialogue = None;
                    player.quests.insert(quest, stage);
                    // consume the handed-in items, then hand out the next
                    // stage's items (Sedridor's package, Silverlight...)
                    for (item, amount) in needed {
                        remove_items(player, *item, *amount);
                    }
                    for (item, amount) in granted {
                        player.add_item(item, amount);
                    }
                }
                if let Some(dest) = teleport {
                    // Klarense's voyage: the Lady Lumbridge sails to Crandor
                    // (same wire flow as ::home — the client re-anchors its
                    // terrain meshes on the new position)
                    let pos = rs2009_db::saves::Position {
                        x: dest.x,
                        y: dest.y,
                        plane: dest.plane,
                    };
                    if let Some(player) = self.players.get_mut(username) {
                        player.cancel_route();
                        player.combat_target = None;
                        player.position = pos;
                    }
                    self.send_to(
                        username,
                        &packets::encode_player_pos(pos.x, pos.y, pos.plane),
                    );
                    self.message(username, "You set sail and land on the shores of Crandor.");
                }
                self.message(username, "Your quest journal has been updated.");
                self.send_quest_list(username);
                self.send_item_panels(username);
            }
            crate::quests::Target::Complete => {
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = None;
                }
                self.complete_quest(username, quest);
            }
            crate::quests::Target::AggieDye(colour) => {
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = None;
                }
                self.aggie_brew_dye(username, colour);
            }
            crate::quests::Target::AggieFine => {
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = None;
                }
                let paid = match self.players.get_mut(username) {
                    Some(player) if player.count_item(995) >= 20 => {
                        remove_items(player, 995, 20);
                        true
                    }
                    _ => false,
                };
                if paid {
                    self.message(
                        username,
                        "Aggie waves her hands about, and you seem to be 20 coins poorer.",
                    );
                    self.send_item_panels(username);
                } else {
                    self.message(
                        username,
                        "You should be careful about insulting a witch. You never know what shape you could wake up in.",
                    );
                }
            }
            crate::quests::Target::Shop => {
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = None;
                }
                if let Some(shop) = crate::shops::shop_of_npc(npc_id) {
                    self.open_shop(username, shop, index);
                }
            }
            crate::quests::Target::Shear => {
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = None;
                }
                self.message(username, "Use the shears on the sheep in the pen.");
            }
            crate::quests::Target::EssenceMine => {
                if let Some(player) = self.players.get_mut(username) {
                    player.dialogue = None;
                }
                // Sedridor's spell (upstream EssenceTeleport: one of the
                // four rock clusters) — "Senventior Disthine Molenko!"
                let landing = crate::runecrafting::ESSENCE_MINE_LANDINGS
                    [self.tick_count as usize % crate::runecrafting::ESSENCE_MINE_LANDINGS.len()];
                self.message(username, "Senventior Disthine Molenko!");
                self.teleport_player(
                    username,
                    landing.0,
                    landing.1,
                    "You teleport to the Rune Essence mine.",
                );
            }
        }
    }

    /// Hands in the quest items, grants rewards and closes the quest.
    fn complete_quest(&mut self, username: &str, quest: u8) {
        let Some(def) = crate::quests::quest_def(quest) else {
            return;
        };
        let has_items = {
            let Some(player) = self.players.get(username) else {
                return;
            };
            def.hand_over
                .iter()
                .all(|(item, amount)| player.count_item(*item) >= *amount)
        };
        if !has_items {
            self.message(username, "You don't have everything the NPC asked for.");
            return;
        }
        {
            let Some(player) = self.players.get_mut(username) else {
                return;
            };
            // remove the handed-over items
            for (item, amount) in def.hand_over {
                remove_items(player, *item, *amount);
            }
            player.quests.insert(quest, crate::quests::STAGE_COMPLETE);
            player.quest_points += def.points;
            // reward items (coins, gold bar, amulet...)
            for (item, amount) in def.reward_items {
                player.add_item(*item, *amount);
            }
        }
        let mut reward_text = format!(
            "Congratulations! Quest complete: {}. +{} quest points.",
            def.name, def.points
        );
        for (skill, xp) in def.rewards {
            self.add_player_xp(username, *skill, *xp as f64);
            let label = crate::SKILL_NAMES.get(*skill).copied().unwrap_or("skill");
            reward_text.push_str(&format!(" +{xp} {label} XP."));
        }
        if def.points >= 5 {
            // quest-point coins reward for the classic 5-pointers
        }
        self.diary_event(username, diary::Event::Quest(quest));
        self.message(username, &reward_text);
        self.send_item_panels(username);
        self.send_quest_list(username);
    }

    /// The quest journal rows for one player.
    pub fn send_quest_list(&self, username: &str) {
        let Some(player) = self.players.get(username) else {
            return;
        };
        self.send_to(username, &player.rag_view().encode());
        let views = player.journal();
        self.send_to(username, &packets::encode_quest_list(&views));
        self.send_to(
            username,
            &rs2009_protocol::adventures::tribal_totem::View {
                book_read: player.tribal_totem.book_read,
                door_unlocked: player.tribal_totem.door_unlocked,
                stairs_checked: player.tribal_totem.stairs_checked,
                chest_open: player.tribal_totem.chest_open,
            }
            .encode(),
        );
        self.send_to(
            username,
            &packets::CurseOfZarosView {
                path: player.curse_of_zaros.path,
                spoken: player.curse_of_zaros.spoken,
            }
            .encode(),
        );
        let d = &player.digsite;
        self.send_to(
            username,
            &packets::DigsiteView {
                requested: d.students_requested,
                answers: d.answers,
                flags: u8::from(d.tea_given)
                    | u8::from(d.ropes[0]) << 1
                    | u8::from(d.ropes[1]) << 2
                    | u8::from(d.chest_open) << 3
                    | u8::from(d.barrel_open) << 4
                    | u8::from(d.opal_requested) << 5,
            }
            .encode(),
        );
        self.send_to(
            username,
            &rs2009_protocol::adventures::barbarian_training::View {
                stages: player.barbarian_training.stages,
                prayer_bonus: player.barbarian_training.prayer_bonus,
                spear_rejected: player.barbarian_training.spear_rejected,
            }
            .encode(),
        );
        let g = &player.golem;
        let flags = u8::from(g.letter_read)
            | u8::from(g.notes_read) << 1
            | u8::from(g.statuette_placed) << 2
            | u8::from(g.rotations_initialized) << 3
            | u8::from(g.door_open) << 4
            | u8::from(g.seen_demon) << 5
            | u8::from(g.gems_taken) << 6;
        self.send_to(
            username,
            &packets::GolemView {
                clay_used: g.clay_used,
                flags,
                rotations: g.rotations,
            }
            .encode(),
        );
    }

    // ---- player trade (#101) --------------------------------------------------

    /// Finds a player name without caring about case.
    fn resolve_player(&self, name: &str) -> Option<String> {
        self.players
            .keys()
            .find(|key| key.eq_ignore_ascii_case(name))
            .cloned()
    }

    fn trade_index(&self, user: &str) -> Option<usize> {
        self.trades.iter().position(|t| t.a == user || t.b == user)
    }

    fn trade_views(&self, offers: &[ItemStack]) -> Vec<packets::TradeItemView> {
        offers
            .iter()
            .map(|stack| packets::TradeItemView {
                item_id: stack.id,
                amount: stack.amount,
                name: self.item_defs.name(stack.id).to_string(),
            })
            .collect()
    }

    /// True when `incoming` fits in the player's current inventory.
    fn trade_offers_fit(player: &Player, incoming: &[ItemStack]) -> bool {
        let mut inventory = player.inventory.clone();
        for stack in incoming {
            if Player::stackable(stack.id) {
                if let Some(existing) = inventory.iter_mut().find(|s| s.id == stack.id) {
                    existing.amount = existing.amount.saturating_add(stack.amount);
                    continue;
                }
            }
            if inventory.len() >= Player::INVENTORY_CAPACITY {
                return false;
            }
            inventory.push(*stack);
        }
        true
    }

    fn trade_view(&self, index: usize, user: &str) -> Option<packets::TradeView> {
        let session = self.trades.get(index)?;
        let partner = session.partner_of(user)?.to_string();
        let my_offers = self.trade_views(session.offers(user)?);
        let their_offers = self.trade_views(session.offers(&partner)?);
        let (my_accepted, their_accepted) = if session.a == user {
            (session.a_accepted, session.b_accepted)
        } else {
            (session.b_accepted, session.a_accepted)
        };
        Some(packets::TradeView {
            stage: session.stage,
            partner,
            my_offers,
            their_offers,
            my_accepted,
            their_accepted,
        })
    }

    fn send_trade_update(&self, index: usize) {
        let Some(session) = self.trades.get(index) else {
            return;
        };
        for user in [&session.a, &session.b] {
            if let Some(view) = self.trade_view(index, user) {
                self.send_to(user, &packets::encode_trade_update(&view));
            }
        }
    }

    /// Sends a trade request to another player.
    pub fn request_trade(&mut self, username: &str, target: &str) -> bool {
        if [username, target].iter().any(|u| {
            self.players
                .get(*u)
                .is_some_and(|p| p.tears_session.is_some())
        }) {
            return false;
        }

        let Some(target) = self.resolve_player(target) else {
            self.message(username, "That player is not online.");
            return false;
        };
        if self.players[&target]
            .social
            .ignored
            .contains(&username.to_ascii_lowercase())
        {
            self.message(username, "That player is unavailable.");
            return false;
        }
        if target.eq_ignore_ascii_case(username) {
            self.message(username, "You cannot trade with yourself.");
            return false;
        }
        if self.trade_index(username).is_some() {
            self.message(username, "You are already trading.");
            return false;
        }
        if self.trade_index(&target).is_some() {
            self.message(username, "That player is already trading.");
            return false;
        }
        let close = match (self.players.get(username), self.players.get(&target)) {
            (Some(a), Some(b)) => chebyshev(&a.position, &b.position) > 3,
            _ => return false,
        };
        if close {
            self.message(
                username,
                "You need to get closer to trade with that player.",
            );
            return false;
        }
        self.trade_requests.insert(
            target.clone(),
            (username.to_string(), self.tick_count + 600),
        );
        self.send_to(&target, &packets::encode_trade_request_in(username));
        self.message(&target, &format!("{username} wishes to trade with you."));
        self.message(&target, "Open the trade request to accept or decline.");
        self.message(username, &format!("Trade request sent to {target}."));
        true
    }

    /// Accepts the pending request sent to this player and opens the trade.
    pub fn accept_trade_request(&mut self, username: &str) -> bool {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        let Some((requester, _)) = self.trade_requests.remove(username) else {
            self.message(username, "You have no trade request.");
            return false;
        };
        let Some(requester) = self.resolve_player(&requester) else {
            self.message(username, "That player is no longer online.");
            return false;
        };
        if self.match_index(username).is_some() || self.match_index(&requester).is_some() {
            self.message(username, "Finish the competition before trading.");
            return false;
        }
        if self.trade_index(username).is_some() || self.trade_index(&requester).is_some() {
            self.message(username, "One of you is already trading.");
            return false;
        }
        let close = match (self.players.get(username), self.players.get(&requester)) {
            (Some(a), Some(b)) => chebyshev(&a.position, &b.position) > 3,
            _ => return false,
        };
        if close {
            self.message(username, "That player is too far away.");
            return false;
        }
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        self.golem_cleanup(&requester);
        self.digsite_cleanup(&requester);
        self.rag_cleanup(&requester);
        self.tribal_cleanup(&requester);
        self.barbarian_cleanup(&requester);
        self.trades.push(TradeSession {
            a: requester.clone(),
            b: username.to_string(),
            a_offers: Vec::new(),
            b_offers: Vec::new(),
            a_accepted: false,
            b_accepted: false,
            a_confirmed: false,
            b_confirmed: false,
            stage: 0,
        });
        let index = self.trades.len() - 1;
        if let Some(player) = self.players.get_mut(username) {
            player.jungle_search = None;
            player.shop_open = None;
            player.dialogue = None;
        }
        if let Some(player) = self.players.get_mut(&requester) {
            player.jungle_search = None;
            player.shop_open = None;
            player.dialogue = None;
        }
        self.send_trade_update(index);
        self.message(username, &format!("Trading with {requester}."));
        self.message(&requester, &format!("Trading with {username}."));
        true
    }

    pub fn decline_trade_request(&mut self, username: &str) -> bool {
        let Some((requester, _)) = self.trade_requests.remove(username) else {
            return false;
        };
        self.message(username, "Trade request declined.");
        self.message(
            &requester,
            &format!("{username} declined your trade request."),
        );
        true
    }

    /// Moves one inventory stack into the player's offer.
    fn trade_offer(&mut self, username: &str, slot: u8, amount: u32) -> bool {
        let Some(index) = self.trade_index(username) else {
            return false;
        };
        let taken = {
            let Some(player) = self.players.get_mut(username) else {
                return false;
            };
            let slot = slot as usize;
            if slot >= player.inventory.len() {
                return false;
            }
            if rs2009_protocol::capes::item(player.inventory[slot].id).is_some() {
                self.message(
                    username,
                    "Capes of accomplishment and their hoods cannot be traded.",
                );
                return false;
            }
            if rs2009_protocol::adventures::rag_and_bone_man::bone_item(player.inventory[slot].id)
                .is_some()
            {
                self.message(username, "These specimens belong with the Odd Old Man.");
                return false;
            }
            let take = amount.max(1).min(player.inventory[slot].amount);
            if take == 0 {
                return false;
            }
            let stack = ItemStack {
                id: player.inventory[slot].id,
                amount: take,
            };
            if take >= player.inventory[slot].amount {
                player.inventory.remove(slot);
            } else {
                player.inventory[slot].amount -= take;
            }
            stack
        };
        if let Some(offers) = self.trades[index].offers_mut(username) {
            if Player::stackable(taken.id) {
                if let Some(existing) = offers.iter_mut().find(|s| s.id == taken.id) {
                    existing.amount = existing.amount.saturating_add(taken.amount);
                } else {
                    offers.push(taken);
                }
            } else {
                offers.push(taken);
            }
        }
        self.trades[index].reset();
        self.send_item_panels(username);
        self.send_trade_update(index);
        true
    }

    /// Returns one offer row to its owner.
    fn trade_remove_offer(&mut self, username: &str, row: u8) -> bool {
        let Some(index) = self.trade_index(username) else {
            return false;
        };
        let taken = {
            let Some(offers) = self.trades[index].offers_mut(username) else {
                return false;
            };
            let row = row as usize;
            if row >= offers.len() {
                return false;
            }
            offers.remove(row)
        };
        self.return_trade_items(username, &[taken]);
        self.trades[index].reset();
        self.send_item_panels(username);
        self.send_trade_update(index);
        true
    }

    /// Gives escrow items back; a full pack drops them at the owner's feet.
    fn return_trade_items(&mut self, username: &str, items: &[ItemStack]) {
        for stack in items {
            let added = self
                .players
                .get_mut(username)
                .map(|p| p.add_item(stack.id, stack.amount))
                .unwrap_or(false);
            if !added {
                let position = self
                    .players
                    .get(username)
                    .map(|p| p.position)
                    .unwrap_or(SPAWN);
                self.spawn_ground_item(stack.id, stack.amount, position);
                self.message(
                    username,
                    "Your pack was full, so the item was placed on the ground.",
                );
            }
        }
    }

    /// Cancels one trade and returns both offers.
    fn cancel_trade(&mut self, index: usize, reason: &str) {
        if index >= self.trades.len() {
            return;
        }
        let session = self.trades.remove(index);
        self.return_trade_items(&session.a, &session.a_offers);
        self.return_trade_items(&session.b, &session.b_offers);
        for user in [&session.a, &session.b] {
            self.send_to(user, &packets::encode_trade_close());
            self.message(user, reason);
            self.send_item_panels(user);
        }
    }

    /// Cancels any trade or pending request for a player (logout).
    pub fn cancel_trade_for(&mut self, username: &str, reason: &str) {
        if let Some(index) = self.trade_index(username) {
            self.cancel_trade(index, reason);
        }
        let pending_from: Vec<String> = self
            .trade_requests
            .iter()
            .filter(|(_, (from, _))| from == username)
            .map(|(target, _)| target.clone())
            .collect();
        for target in pending_from {
            self.trade_requests.remove(&target);
            self.message(&target, &format!("{username} logged out."));
        }
        self.trade_requests.remove(username);
    }

    /// Runs the final swap after both players confirm.
    fn execute_trade(&mut self, index: usize) -> bool {
        let session = self.trades[index].clone();
        let (a_in, b_in) = (session.b_offers.clone(), session.a_offers.clone());
        let fits = match (self.players.get(&session.a), self.players.get(&session.b)) {
            (Some(a), Some(b)) => {
                Self::trade_offers_fit(a, &a_in) && Self::trade_offers_fit(b, &b_in)
            }
            _ => false,
        };
        if !fits {
            self.trades[index].a_confirmed = false;
            self.trades[index].b_confirmed = false;
            self.message(
                &session.a,
                "You do not have enough inventory space for that trade.",
            );
            self.message(
                &session.b,
                "The other player does not have enough inventory space.",
            );
            self.send_trade_update(index);
            return false;
        }
        self.trades.remove(index);
        for stack in &a_in {
            let added = self
                .players
                .get_mut(&session.a)
                .map(|p| p.add_item(stack.id, stack.amount))
                .unwrap_or(false);
            if !added {
                let pos = self
                    .players
                    .get(&session.a)
                    .map(|p| p.position)
                    .unwrap_or(SPAWN);
                self.spawn_ground_item(stack.id, stack.amount, pos);
            }
        }
        for stack in &b_in {
            let added = self
                .players
                .get_mut(&session.b)
                .map(|p| p.add_item(stack.id, stack.amount))
                .unwrap_or(false);
            if !added {
                let pos = self
                    .players
                    .get(&session.b)
                    .map(|p| p.position)
                    .unwrap_or(SPAWN);
                self.spawn_ground_item(stack.id, stack.amount, pos);
            }
        }
        self.message(&session.a, &format!("Accepted trade with {}.", session.b));
        self.message(&session.b, &format!("Accepted trade with {}.", session.a));
        for user in [&session.a, &session.b] {
            self.send_to(user, &packets::encode_trade_close());
            self.send_item_panels(user);
        }
        true
    }

    /// Handles one trade button action from the client.
    pub fn trade_action(&mut self, username: &str, action: u8, index: u8, amount: u32) -> bool {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        use packets::trade_action as act;
        match action {
            act::ACCEPT_REQUEST => return self.accept_trade_request(username),
            act::DECLINE_REQUEST => return self.decline_trade_request(username),
            _ => {}
        }
        let Some(trade) = self.trade_index(username) else {
            return false;
        };
        match action {
            act::OFFER => self.trade_offer(username, index, amount),
            act::REMOVE => self.trade_remove_offer(username, index),
            act::ACCEPT => {
                if self.trades[trade].stage != 0 {
                    return false;
                }
                if self.trades[trade].a == username {
                    self.trades[trade].a_accepted = true;
                } else {
                    self.trades[trade].b_accepted = true;
                }
                let both = self.trades[trade].a_accepted && self.trades[trade].b_accepted;
                if both {
                    self.trades[trade].stage = 1;
                    self.trades[trade].a_confirmed = false;
                    self.trades[trade].b_confirmed = false;
                }
                self.send_trade_update(trade);
                true
            }
            act::CONFIRM => {
                if self.trades[trade].stage != 1 {
                    return false;
                }
                if self.trades[trade].a == username {
                    self.trades[trade].a_confirmed = true;
                } else {
                    self.trades[trade].b_confirmed = true;
                }
                let both = self.trades[trade].a_confirmed && self.trades[trade].b_confirmed;
                if both {
                    self.execute_trade(trade)
                } else {
                    self.send_trade_update(trade);
                    true
                }
            }
            act::DECLINE => {
                self.cancel_trade(trade, "Trade cancelled.");
                true
            }
            _ => false,
        }
    }

    /// Expires stale trade requests.
    fn tick_trades(&mut self) {
        let tick = self.tick_count;
        self.trade_requests
            .retain(|_, (_, expires)| tick < *expires);
    }

    // ---- shops (#46) ----------------------------------------------------------

    /// Opens a shop panel for a player.
    fn open_shop(&mut self, username: &str, shop: usize, npc_index: u16) {
        if !self.kandarin_cannon_shop_allowed(username, npc_index, shop) {
            self.message(
                username,
                "Complete Dwarf Cannon and speak to Nulodion nearby.",
            );
            return;
        }
        if let Some(player) = self.players.get_mut(username) {
            player.shop_open = Some(shop);
            player.dialogue = None;
        }
        let entries = self.shop_entries(shop);
        self.send_to(username, &packets::encode_shop(npc_index, &entries));
        self.message(
            username,
            "Click an item to buy one (shift-click for 10). Click a pack item to sell it.",
        );
    }

    /// Main stock left (default minus units bought).
    fn shop_main_stock(&self, shop: usize, item_id: u16) -> u32 {
        let Some(item) = crate::shops::shops()[shop].item(item_id) else {
            return 0;
        };
        let sold = self.shop_sold.get(&(shop, item_id)).copied().unwrap_or(0);
        item.default_amount.saturating_sub(sold)
    }

    /// Total stock: main plus the player stock sold to the shop.
    fn shop_stock(&self, shop: usize, item_id: u16) -> u32 {
        self.shop_main_stock(shop, item_id).saturating_add(
            self.shop_player_stock
                .get(&(shop, item_id))
                .copied()
                .unwrap_or(0),
        )
    }

    fn shop_base_price(&self, item_id: u16) -> u32 {
        self.item_defs
            .get(item_id)
            .map(|d| d.shop_price)
            .unwrap_or(0)
            .max(1)
    }

    /// Builds the wire view: main stock first, then player-stock-only items.
    fn shop_entries(&self, shop: usize) -> Vec<packets::ShopEntryView> {
        let def = &crate::shops::shops()[shop];
        let mut entries: Vec<packets::ShopEntryView> = def
            .items
            .iter()
            .map(|item| packets::ShopEntryView {
                item_id: item.item_id,
                amount: self.shop_stock(shop, item.item_id),
                price: self
                    .kandarin_cannon_price(shop, item.item_id)
                    .unwrap_or_else(|| {
                        crate::shops::buy_price(
                            self.shop_base_price(item.item_id),
                            item.default_amount,
                            self.shop_main_stock(shop, item.item_id),
                        )
                    }),
                name: self.item_defs.name(item.item_id).to_string(),
            })
            .collect();
        let mut extra: Vec<(u16, u32)> = self
            .shop_player_stock
            .iter()
            .filter_map(|(key, amount)| {
                let (s, id) = *key;
                (s == shop && *amount > 0 && def.item(id).is_none()).then_some((id, *amount))
            })
            .collect();
        extra.sort_unstable_by_key(|(id, _)| *id);
        for (id, amount) in extra {
            entries.push(packets::ShopEntryView {
                item_id: id,
                amount,
                price: self.shop_base_price(id),
                name: self.item_defs.name(id).to_string(),
            });
        }
        entries
    }

    /// Buys or sells from the open shop. Personal cape shops also check the NPC index.
    pub fn shop_action(
        &mut self,
        username: &str,
        npc_index: u16,
        item: u16,
        amount: u32,
        buy: bool,
    ) -> bool {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            return false;
        }

        if rs2009_protocol::adventures::rag_and_bone_man::bone_item(item).is_some() {
            self.message(
                username,
                "The shopkeeper does not trade these quest specimens.",
            );
            return false;
        }
        if item == 7810
            && !self.npcs.iter().any(|n| {
                n.index == npc_index
                    && n.npc_id == 3671
                    && n.alive()
                    && self.players.get(username).is_some_and(|p| {
                        p.current_hp > 0
                            && p.tutorial_step.is_none()
                            && p.position.plane == n.position.plane
                            && chebyshev(&p.position, &n.position) <= 3
                    })
            })
        {
            return false;
        }
        let shop = {
            let Some(player) = self.players.get(username) else {
                return false;
            };
            player.shop_open
        };
        let Some(shop) = shop else {
            self.message(username, "You are not talking to a shopkeeper.");
            return false;
        };
        if shop >= crate::shops::shops().len() {
            return buy && amount == 1 && self.buy_cape(username, npc_index, item);
        }
        if !self.kandarin_cannon_shop_allowed(username, npc_index, shop) {
            self.message(
                username,
                "Complete Dwarf Cannon and speak to Nulodion nearby.",
            );
            return false;
        }
        if rs2009_protocol::capes::item(item).is_some() {
            self.message(
                username,
                "You can only buy capes of accomplishment from their masters.",
            );
            return false;
        }
        let def = &crate::shops::shops()[shop];
        let currency = def.currency;
        let currency_name = self.item_defs.name(currency).to_string();
        if buy {
            let default_amount = def
                .item(item)
                .map(|i| i.default_amount)
                .unwrap_or_else(|| self.shop_main_stock(shop, item));
            let base = self.shop_base_price(item);
            let main = self.shop_main_stock(shop, item);
            let price = self
                .kandarin_cannon_price(shop, item)
                .unwrap_or_else(|| crate::shops::buy_price(base, default_amount, main));
            let amount = amount.max(1).min(10);
            let stock = self.shop_stock(shop, item);
            if stock == 0 {
                self.message(username, "The shop has run out of those.");
                return false;
            }
            let affordable = {
                let Some(player) = self.players.get(username) else {
                    return false;
                };
                player.count_item(currency) / price.max(1)
            };
            let n = amount.min(stock).min(affordable);
            if n == 0 {
                self.message(username, "You can't afford that.");
                return false;
            }
            let cost = n * price;
            let full = {
                let Some(player) = self.players.get_mut(username) else {
                    return false;
                };
                remove_items(player, currency, cost);
                if player.add_item(item, n) {
                    false
                } else {
                    // refund the currency when the pack is full
                    let _ = player.add_item(currency, cost);
                    true
                }
            };
            if full {
                self.message(username, "You don't have enough pack space.");
                return false;
            }
            let player_avail = self
                .shop_player_stock
                .get(&(shop, item))
                .copied()
                .unwrap_or(0);
            let from_player = n.min(player_avail);
            if from_player > 0 {
                let left = player_avail - from_player;
                if left == 0 {
                    self.shop_player_stock.remove(&(shop, item));
                } else {
                    self.shop_player_stock.insert((shop, item), left);
                }
            }
            let from_main = n - from_player;
            if from_main > 0 {
                *self.shop_sold.entry((shop, item)).or_insert(0) += from_main;
            }
            let name = self.item_defs.name(item).to_string();
            self.message(
                username,
                &format!("You buy {n} x {name} for {cost} {currency_name}."),
            );
            self.send_item_panels(username);
            self.reopen_shop_panel(username, shop);
            true
        } else {
            // selling: any item the shop takes, never its own currency
            if item == currency {
                self.message(username, "The shopkeeper doesn't buy that currency.");
                return false;
            }
            let stocked = def.item(item).is_some();
            if !def.general_store && !stocked {
                self.message(username, "The shopkeeper doesn't want that item.");
                return false;
            }
            let base = self.shop_base_price(item);
            let price = crate::shops::sell_price(base);
            let owned = {
                let Some(player) = self.players.get(username) else {
                    return false;
                };
                player.count_item(item)
            };
            if owned == 0 {
                return false;
            }
            let n = amount.max(1).min(10).min(owned);
            let gain = n * price;
            let full = {
                let Some(player) = self.players.get_mut(username) else {
                    return false;
                };
                remove_items(player, item, n);
                if player.add_item(currency, gain) {
                    false
                } else {
                    // give the item back when the currency cannot fit
                    let _ = player.add_item(item, n);
                    true
                }
            };
            if full {
                self.message(username, "You don't have enough pack space.");
                return false;
            }
            let slot = self.shop_player_stock.entry((shop, item)).or_insert(0);
            *slot = slot.saturating_add(n).min(100_000);
            let name = self.item_defs.name(item).to_string();
            self.message(
                username,
                &format!("You sell {n} x {name} for {gain} {currency_name}."),
            );
            self.send_item_panels(username);
            self.reopen_shop_panel(username, shop);
            true
        }
    }

    /// Re-sends the open shop panel with fresh stock.
    fn reopen_shop_panel(&mut self, username: &str, shop: usize) {
        let npc_index = self
            .npcs
            .iter()
            .find(|n| crate::shops::shop_of_npc(n.npc_id) == Some(shop))
            .map(|n| n.index)
            .unwrap_or(0);
        let entries = self.shop_entries(shop);
        self.send_to(username, &packets::encode_shop(npc_index, &entries));
    }

    /// Restocks each sold item on its upstream timer.
    fn tick_shops(&mut self) {
        let keys: Vec<(usize, u16)> = self.shop_sold.keys().copied().collect();
        for key in keys {
            let restock = crate::shops::shops()[key.0]
                .item(key.1)
                .map(|i| i.restock_ticks)
                .unwrap_or(crate::shops::RESTOCK_TICKS);
            if self.tick_count % restock != 0 {
                continue;
            }
            let sold = self.shop_sold.get(&key).copied();
            let empty = match sold {
                Some(sold) if sold > 1 => {
                    *self.shop_sold.get_mut(&key).expect("sold entry") -= 1;
                    false
                }
                Some(_) => true,
                None => false,
            };
            if empty {
                self.shop_sold.remove(&key);
            }
        }
    }

    // ---- doors (#45) -------------------------------------------------------------

    /// Toggles the door on a tile: flips the wall collision, swaps the
    /// object state and broadcasts the update. The client renders the open
    /// door rotated by one quarter (type 9 placement, RSPS-style).
    fn toggle_door(&mut self, username: &str, x: u16, y: u16, plane: u8) -> bool {
        let Some(obj) = self.objects.iter().find(|o| {
            o.position.x == x && o.position.y == y && o.position.plane == plane && o.ready()
        }) else {
            return false;
        };
        let obj_id = obj.obj_id;
        // distance gate (2 tiles)
        if let Some(player) = self.players.get(username) {
            if chebyshev(&player.position, &obj.position) > 2 {
                self.message(username, "You need to stand next to the door.");
                return true;
            }
        }
        // find the original loc geometry for the collision restore
        let loc = self
            .terrain
            .as_ref()
            .and_then(|map| map.loc_at(x, y, plane, obj_id));
        let (loc_type, rotation) = loc.map(|l| (l.loc_type, l.rotation)).unwrap_or((0, 0));
        let open = match self.doors.get(&(x, y, plane)) {
            Some(state) => !state.open,
            None => true, // starts closed → open it
        };
        if let Some(map) = &mut self.terrain {
            map.set_loc_wall(x, y, plane, loc_type, rotation, !open);
        }
        self.doors.insert(
            (x, y, plane),
            DoorState {
                obj_id,
                open,
                loc_type,
                rotation,
            },
        );
        // broadcast the object update: depleted flag carries "open"
        let view = packets::ObjectView {
            x,
            y,
            plane,
            obj_id,
            depleted: u8::from(open),
        };
        self.broadcast(&packets::encode_object_update(&view));
        if let Some(player) = self.players.get(username) {
            let _ = player;
        }
        self.message(
            username,
            if open {
                "The door swings open."
            } else {
                "The door creaks shut."
            },
        );
        true
    }

    /// Moves a player to a tile on the same wire flow as the quest
    /// teleports (#58): drop the walk/combat targets, re-anchor the
    /// client's position frame, then send the flavor message.
    fn teleport_player(&mut self, username: &str, x: u16, y: u16, flavor: &str) {
        self.teleport_player_plane(username, x, y, 0, flavor);
    }

    /// Same as [`teleport_player`] but on an explicit plane (some jewellery
    /// destinations, e.g. the Corporeal Beast lair, sit on plane 2).
    fn teleport_player_plane(&mut self, username: &str, x: u16, y: u16, plane: u8, flavor: &str) {
        if self
            .players
            .get(username)
            .is_some_and(|p| p.tears_session.is_some())
        {
            self.message(
                username,
                "Finish collecting the Tears of Guthix before teleporting.",
            );
            return;
        }

        if self
            .players
            .get(username)
            .is_some_and(|p| p.tutorial_step.is_some())
        {
            self.message(
                username,
                "Finish or skip Tutorial Island through your instructor before teleporting.",
            );
            return;
        }
        // teleblock (#75): no teleporting while the timer is active
        if self
            .players
            .get(username)
            .is_some_and(|p| p.teleblock_ticks > 0)
        {
            self.message(username, "A magical force prevents you from teleporting.");
            return;
        }
        self.move_player_between_floors(username, Position { x, y, plane }, flavor);
    }

    /// Relocates a player through physical scenery after the caller validates access.
    fn move_player_between_floors(&mut self, username: &str, pos: Position, flavor: &str) {
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        self.nature_spirit_cleanup(username);
        if !adventures::family_crest::in_cave(pos)
            && self
                .players
                .get(username)
                .is_some_and(|p| p.crest_trial.npc.is_some() || p.crest_trial.drop.is_some())
        {
            self.family_cleanup(username);
            self.golem_cleanup(username);
            self.digsite_cleanup(username);
            self.rag_cleanup(username);
            self.tribal_cleanup(username);
            self.barbarian_cleanup(username);
        }
        if let Some(player) = self.players.get_mut(username) {
            player.walk_target = None;
            player.combat_target = None;
            player.skill_action = None;
            player.skilling_cooldown = 0;
            player.cancel_route();
            player.position = pos;
        }
        self.send_to(
            username,
            &packets::encode_player_pos(pos.x, pos.y, pos.plane),
        );
        self.update_darkness(username);
        self.message(username, flavor);
    }

    /// Crafts runes at an interior altar (#59): consumes every rune essence
    /// in the pack, pays the per-essence XP and the level multiple.
    fn craft_runes(&mut self, username: &str, def: &crate::runecrafting::AltarDef) {
        let (essence, level) = {
            let Some(player) = self.players.get(username) else {
                return;
            };
            (
                player.count_item(crate::runecrafting::ITEM_RUNE_ESSENCE),
                player.skills.levels()[skill_id::RUNECRAFTING],
            )
        };
        if essence == 0 {
            self.message(
                username,
                "You need rune essence to craft runes. Sedridor can send you to the mine.",
            );
            return;
        }
        if level < def.req_level {
            self.message(
                username,
                &format!(
                    "You need a Runecrafting level of {} to craft {} runes.",
                    def.req_level, def.rune
                ),
            );
            return;
        }
        let multiple = crate::runecrafting::craft_multiple(level, def);
        let runes = essence.saturating_mul(multiple);
        {
            let Some(player) = self.players.get_mut(username) else {
                return;
            };
            remove_items(player, crate::runecrafting::ITEM_RUNE_ESSENCE, essence);
            if !player.add_item(def.rune_item, runes) {
                // pack full and no rune slot: refund the essence
                let _ = player.add_item(crate::runecrafting::ITEM_RUNE_ESSENCE, essence);
                self.message(username, "Your pack is too full to hold the runes.");
                return;
            }
        }
        let xp = essence as f64 * def.xp;
        self.message(
            username,
            &format!("You bind the power into {runes} {} runes.", def.rune),
        );
        self.send_item_panels(username);
        self.add_player_xp(username, skill_id::RUNECRAFTING, xp);
    }

    /// Talisman Locate (#59): the compass pull toward its altar ruins.
    fn locate_talisman(&mut self, username: &str, slot: u8) {
        let (item, pos) = {
            let Some(player) = self.players.get(username) else {
                return;
            };
            let Some(stack) = player.inventory.get(slot as usize) else {
                return;
            };
            (stack.id, player.position)
        };
        let Some(def) = crate::runecrafting::talisman_def(item) else {
            return;
        };
        let dir = crate::runecrafting::locate_direction((pos.x, pos.y), def.ruin_pos);
        if dir.is_empty() {
            self.message(username, "The talisman is pulling you around in circles.");
        } else {
            self.message(username, &format!("The talisman pulls towards the {dir}."));
        }
    }

    /// Seeds every Door/Gate loc of the loaded chunks as an interactive
    /// server object (called once the real cache is wired in).
    pub fn seed_doors_from_cache(&mut self) {
        let Some(map) = &self.terrain else {
            return;
        };
        let mut doors = Vec::new();
        for (chunk_x, chunk_y) in map.loaded_chunks() {
            let Ok(Some(locs)) = map.locs_chunk_public(chunk_x, chunk_y) else {
                continue;
            };
            for loc in locs {
                if DOOR_IDS.contains(&loc.obj_id) || tutorial::is_door(loc.obj_id) {
                    let x = chunk_x * 64 + loc.x as i32;
                    let y = chunk_y * 64 + loc.y as i32;
                    if !(0..=u16::MAX as i32).contains(&x) || !(0..=u16::MAX as i32).contains(&y) {
                        continue;
                    }
                    // only ground-floor doors (multi-plane needs stairs first)
                    if loc.plane != 0 {
                        continue;
                    }
                    doors.push(LiveObject {
                        obj_id: loc.obj_id,
                        position: Position {
                            x: x as u16,
                            y: y as u16,
                            plane: loc.plane,
                        },
                        respawn_at: None,
                        restore_id: None,
                    });
                }
            }
        }
        let count = doors.len();
        for door in doors {
            if !self
                .objects
                .iter()
                .any(|o| o.position == door.position && o.obj_id == door.obj_id)
            {
                self.objects.push(door);
            }
        }
        tracing::info!(doors = count, "interactive doors seeded from the cache");
    }

    fn stream_players(&mut self) {
        for (name, tx) in &self.sessions {
            if self.rt4_sessions.contains(name) {
                continue;
            }
            let Some(viewer) = self.players.get(name) else {
                continue;
            };
            let mut visible: Vec<_> = self
                .players
                .values()
                .filter(|p| {
                    p.username != *name
                        && p.position.plane == viewer.position.plane
                        && chebyshev(&viewer.position, &p.position) <= 32
                })
                .collect();
            if visible.is_empty() && !self.nearby_sent.contains_key(name) {
                continue;
            }
            visible
                .sort_unstable_by_key(|p| (chebyshev(&viewer.position, &p.position), &p.username));
            let players: Vec<_> = visible
                .into_iter()
                .take(255)
                .map(|p| packets::NearbyPlayer {
                    name: p.username.clone(),
                    x: p.position.x,
                    y: p.position.y,
                    plane: p.position.plane,
                    design: Self::visible_design(p).unwrap_or_default(),
                })
                .collect();
            let frame = packets::encode_nearby(&players);
            if self.nearby_sent.get(name) != Some(&frame) {
                let _ = tx.send(frame.clone());
                if players.is_empty() {
                    self.nearby_sent.remove(name);
                } else {
                    self.nearby_sent.insert(name.clone(), frame);
                }
            }
        }
    }

    /// Handles a chat line (public chat or a `::` command).
    pub fn chat(&mut self, username: &str, text: &str) {
        let text = text.trim();
        if let Some(args) = text.strip_prefix("::ge ") {
            self.exchange_action(username, args);
            return;
        }
        if self.social_chat(username, text) {
            return;
        }
        if let Some(cmd) = text.strip_prefix("::") {
            let cmd = cmd.trim_start();
            let mut parts = cmd.split_whitespace();
            match (parts.next().unwrap_or(""), parts.next()) {
                ("trade", Some(name)) => {
                    self.request_trade(username, name);
                }
                ("trade", None) => {
                    self.message(username, "Use ::trade <player>.");
                }
                ("town", _) => self.town_guide(username),
                ("pos", _) => {
                    let Some(player) = self.players.get(username) else {
                        return;
                    };
                    self.message(
                        username,
                        &format!(
                            "You are at {} {} (plane {})",
                            player.position.x, player.position.y, player.position.plane
                        ),
                    );
                }
                ("energy", _) => {
                    let Some(player) = self.players.get(username) else {
                        return;
                    };
                    self.message(username, &format!("Run energy: {}", player.run_energy));
                }
                ("hunter", _) => self.hunter_status(username),
                ("summon", action) => self.summon_command(username, action, parts.next()),
                ("house", _) => self.house_status(username),
                ("slayer", _) => self.slayer_status(username),
                ("npcs", _) => {
                    let alive = self.npcs.iter().filter(|n| n.alive()).count();
                    self.message(username, &format!("{alive} NPCs alive nearby."));
                }
                ("home", _) => {
                    if self
                        .players
                        .get(username)
                        .is_some_and(|p| region::level(p.position) > 20)
                    {
                        self.message(username, "You cannot go home above Wilderness level 20.");
                        return;
                    }
                    self.teleport_player_plane(
                        username,
                        SPAWN.x,
                        SPAWN.y,
                        SPAWN.plane,
                        "You return home.",
                    );
                }
                ("bank", _) => {
                    if let Some(p) = self.players.get_mut(username) {
                        p.deposit_only = false;
                    }
                    self.send_bank_panel(username);
                    self.send_to(username, &[packets::OPCODE_OPEN_BANK]);
                    self.message(
                        username,
                        "Your bank items: click to withdraw, right-click to take all.",
                    );
                }
                ("quest", _) | ("quests", _) => {
                    self.send_quest_list(username);
                    let Some(player) = self.players.get(username) else {
                        return;
                    };
                    self.message(
                        username,
                        &format!(
                            "Quest points: {}. Press Q for the journal.",
                            player.quest_points
                        ),
                    );
                }
                ("special", _) | ("spec", _) => self.toggle_special(username),
                ("stance", arg) => self.set_stance(username, arg),
                ("pray", Some(arg)) => {
                    let bit = match arg {
                        "attack" => Some(0b001u8),
                        "strength" => Some(0b010),
                        "defence" | "defense" => Some(0b100),
                        "off" => None,
                        _ => {
                            self.message(username, "Usage: ::pray attack|strength|defence|off");
                            return;
                        }
                    };
                    let Some(player) = self.players.get_mut(username) else {
                        return;
                    };
                    match bit {
                        Some(mask) => {
                            if player.prayer_points == 0 {
                                self.message(username, "You have no prayer points left.");
                                return;
                            }
                            player.active_prayers ^= mask;
                        }
                        None => player.active_prayers = 0,
                    }
                    let prayers = player.active_prayers;
                    let mut names = Vec::new();
                    if prayers & 1 != 0 {
                        names.push("Attack");
                    }
                    if prayers & 2 != 0 {
                        names.push("Strength");
                    }
                    if prayers & 4 != 0 {
                        names.push("Defence");
                    }
                    if names.is_empty() {
                        self.message(username, "You deactivate your prayers.");
                    } else {
                        self.message(
                            username,
                            &format!(
                                "Active prayers: {} (drains prayer points).",
                                names.join(", ")
                            ),
                        );
                    }
                }
                ("spell", _) => self.cast(username, &cmd["spell".len()..]),
                (unknown, _) => {
                    self.message(username, &format!("Unknown command: {unknown}"));
                }
            }
            return;
        }
        if text.is_empty() {
            return;
        }
        let Some(speaker) = self.players.get(username) else {
            return;
        };
        if text.chars().any(char::is_control) || text.chars().count() > 80 {
            return;
        }
        let speaker_id = username.to_ascii_lowercase();
        let line = packets::encode_message(&format!("{username}: {text}"));
        for (name, tx) in &self.sessions {
            let Some(viewer) = self.players.get(name) else {
                continue;
            };
            if !viewer.social.ignored.contains(&speaker_id)
                && speaker.position.plane == viewer.position.plane
                && chebyshev(&speaker.position, &viewer.position) <= 15
            {
                // The RT4 player mask also creates the history entry.
                if !self.rt4_sessions.contains(name) {
                    let _ = tx.send(line.clone());
                }
                let who = if name == username { "" } else { username };
                let _ = tx.send(packets::encode_speech(who, text));
            }
        }
    }

    // ---- players -------------------------------------------------------------

    /// Logs a player in via the db (`login_or_create`), loads or makes a save,
    /// and inserts the live player. Returns (is_new_account, message).
    pub fn login_player(
        &mut self,
        username: &str,
        password: &str,
    ) -> Result<(LoginResult, String), ServerError> {
        let use_auth = self.props.use_auth;
        let result = rs2009_db::accounts::login_or_create(&self.db, username, password, use_auth)
            .map_err(ServerError::Db)?;
        match &result {
            LoginResult::Failed(_) => return Ok((result, String::new())),
            _ => {}
        }
        let account = match &result {
            LoginResult::LoggedIn(a) => a.clone(),
            LoginResult::AutoCreated(a) => a.clone(),
            LoginResult::Failed(_) => unreachable!(),
        };
        rs2009_db::accounts::touch_last_login(&self.db, account.uid).map_err(ServerError::Db)?;
        let save =
            match rs2009_db::saves::load_save(&self.db, account.uid).map_err(ServerError::Db)? {
                Some(save) => save,
                None => {
                    let mut save = rs2009_db::saves::PlayerSave::default();
                    if self.tutorial_enabled {
                        save.position = tutorial::START;
                        save.inventory.clear();
                        save.tutorial_step = Some(0);
                    }
                    save
                }
            };
        // Singleplayer convenience: noauth_default_admin promotes the first player.
        let rights = match account.rights {
            Rights::Admin => Rights::Admin,
            Rights::Moderator => Rights::Moderator,
            Rights::Player if !use_auth && self.props.noauth_default_admin => Rights::Admin,
            r => r,
        };
        // The wire rights must reflect the effective promotion, so rewrite
        // the returned account's rights before it reaches the net layer.
        let mut account = account;
        account.rights = rights;
        let player = Player::from_save(
            account.uid,
            &account.username,
            rights,
            account.iron_man_mode,
            &save,
            self.tick_count,
        );
        let display_name = player.username.clone();
        let is_new = matches!(result, LoginResult::AutoCreated(_));
        let message = if is_new {
            format!("Welcome to {}, {}!", self.props.world_name, display_name)
        } else {
            format!("Welcome back, {}!", display_name)
        };
        // Make sure the spawn chunks are loaded for the fresh position.
        let (px, py) = (player.position.x, player.position.y);
        self.spell_hits.retain(|hit| hit.caster != display_name);
        self.players.insert(display_name.clone(), player);
        self.restore_encounter(&display_name);
        if let Some(map) = &mut self.terrain {
            map.ensure_chunk(px as i32 / 64, py as i32 / 64);
        }
        let result = match result {
            LoginResult::LoggedIn(_) => LoginResult::LoggedIn(account),
            LoginResult::AutoCreated(_) => LoginResult::AutoCreated(account),
            other => other,
        };
        Ok((result, message))
    }

    /// Saves one player's state to the db.
    pub fn save_player(&self, username: &str) -> Result<(), ServerError> {
        let Some(player) = self.players.get(username) else {
            return Ok(());
        };
        let save = player.to_save();
        rs2009_db::saves::store_save(&self.db, player.uid, &save).map_err(ServerError::Db)?;
        Ok(())
    }

    /// Saves everyone and removes them from the live map (shutdown).
    pub fn save_all(&self) -> Result<(), ServerError> {
        for player in self.players.values() {
            let save = player.to_save();
            rs2009_db::saves::store_save(&self.db, player.uid, &save).map_err(ServerError::Db)?;
        }
        Ok(())
    }

    /// Removes a player (logout), saving first. Returns true when the player
    /// was online.
    pub fn logout_player(&mut self, username: &str) -> Result<bool, ServerError> {
        self.tears_cancel(username);

        if !self.players.contains_key(username) {
            return Ok(false);
        }
        self.nature_spirit_cleanup(username);
        self.family_cleanup(username);
        self.golem_cleanup(username);
        self.digsite_cleanup(username);
        self.rag_cleanup(username);
        self.tribal_cleanup(username);
        self.barbarian_cleanup(username);
        self.leave_competition(username);
        // Return escrow items before the save is taken.
        self.cancel_trade_for(username, "The other player left the trade.");
        self.dismiss_follower(username);
        self.recruitment_leave(username);
        let player = &self.players[username];
        let save = player.to_save();
        let uid = player.uid;
        rs2009_db::saves::store_save(&self.db, uid, &save).map_err(ServerError::Db)?;
        self.hunter_logout(username);
        self.remove_encounter(username);
        self.witch_cleanup(username);
        self.lost_cleanup(username);
        self.players.remove(username);
        self.detach_session(username);
        Ok(true)
    }

    pub fn player_count(&self) -> u32 {
        self.players.len() as u32
    }

    /// Adds XP to a player (world rate applied), returns the gain.
    pub fn add_player_xp(
        &mut self,
        username: &str,
        skill: usize,
        base_xp: f64,
    ) -> Option<SkillGain> {
        let rate = if self.props.xp_rates_enabled {
            self.props.default_xp_rate
        } else {
            1.0
        };
        let player = self.players.get_mut(username)?;
        let rate = if player.tutorial_step.is_some() {
            1.0
        } else {
            rate
        };
        let gain = if skill == skill_id::SUMMONING && base_xp > 0.0 {
            let scaled = ((base_xp * rate * 10.0).round() as u64)
                .saturating_add(u64::from(player.summoning.tenths));
            player.summoning.tenths = (scaled % 10) as u8;
            if scaled < 10 {
                return Some(SkillGain {
                    skill,
                    xp_gained: 0,
                    level_up: false,
                    new_level: player.skills.levels()[skill],
                });
            }
            player.skills.add_xp(skill, (scaled / 10) as f64, 1.0)
        } else {
            player.skills.add_xp(skill, base_xp, rate)
        };
        if gain.level_up && gain.new_level == 99 {
            self.mastery_gained(username, skill);
        }
        Some(gain)
    }

    // ---- persistence helpers ---------------------------------------------------

    /// Registers this world in the db `worlds` table (upstream row shape).
    pub fn register_world_row(
        &self,
        world_id: u16,
        players: u32,
    ) -> Result<(), rs2009_db::DbError> {
        rs2009_db::worlds::register_world(
            &self.db,
            &rs2009_db::WorldRegistration {
                id: world_id,
                revision: 530,
                activity: self.props.activity.clone(),
                country: 22,
                address: "127.0.0.1".into(),
                members: self.props.members,
                players,
            },
        )
    }

    /// Updates the live player count heartbeat.
    pub fn heartbeat_world_row(&self) -> Result<(), rs2009_db::DbError> {
        rs2009_db::worlds::update_player_count(&self.db, self.props.world_id, self.player_count())
    }
}

/// Convenience constructor for a plane-0 tile, used by tests and seeds.
#[allow(dead_code)]
pub const fn p(x: u16, y: u16) -> Position {
    Position { x, y, plane: 0 }
}

/// Chebyshev (chessboard) distance between two tiles.
pub fn chebyshev(a: &Position, b: &Position) -> i32 {
    (a.x as i32 - b.x as i32)
        .abs()
        .max((a.y as i32 - b.y as i32).abs())
}

/// How many units of `id` fit in the backpack (stackables merge, so a whole
/// stack fits when one matching row exists; otherwise one free slot each).
fn free_space_for(player: &Player, id: u16) -> u32 {
    if Player::stackable(id) {
        for stack in &player.inventory {
            if stack.id == id {
                return u32::MAX;
            }
        }
        if player.inventory.len() < Player::INVENTORY_CAPACITY {
            return u32::MAX;
        }
        return 0;
    }
    (Player::INVENTORY_CAPACITY - player.inventory.len()) as u32
}

/// True when the backpack has at least one free slot.
fn has_free_slot(player: &Player) -> bool {
    player.inventory.len() < Player::INVENTORY_CAPACITY
}

/// Counts one item across the backpack only (not the worn equipment).
fn pack_count(player: &Player, id: u16) -> u32 {
    player
        .inventory
        .iter()
        .filter(|stack| stack.id == id)
        .map(|stack| stack.amount)
        .sum()
}

/// Lower-case a product name and strip the "(u)"/"(unf)" craft suffix.
fn friendly_name(name: &str) -> String {
    name.replace("(u)", "")
        .replace("(unf)", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// "a" or "an" before a product name.
fn a_or_an(word: &str) -> &'static str {
    match word.chars().next() {
        Some('a' | 'e' | 'i' | 'o' | 'u') => "an",
        _ => "a",
    }
}

/// Decrements/removes the two slots an item-on-item use consumes. The higher
/// slot goes first so removing it cannot shift the lower slot's index.
fn consume_two(player: &mut Player, first: u8, second: u8) {
    let (high, low) = if first > second {
        (first, second)
    } else {
        (second, first)
    };
    stack_decrement(player, high);
    stack_decrement(player, low);
}

/// Decrements/removes one inventory stack at `slot`.
fn stack_decrement(player: &mut Player, slot: u8) {
    if let Some(stack) = player.inventory.get_mut(slot as usize) {
        stack.amount = stack.amount.saturating_sub(1);
        if stack.amount == 0 {
            player.inventory.remove(slot as usize);
        }
    }
}

/// Removes `amount` of `item` from the backpack (stackables and singles).
fn remove_items(player: &mut Player, item: u16, amount: u32) {
    let mut left = amount;
    while left > 0 {
        let pos = player.inventory.iter().position(|s| s.id == item);
        let Some(pos) = pos else {
            break;
        };
        let take = left.min(player.inventory[pos].amount);
        player.inventory[pos].amount -= take;
        left -= take;
        if player.inventory[pos].amount == 0 {
            player.inventory.remove(pos);
        }
    }
}

/// Food heal values (real RS2-era numbers).
fn food_heal(id: u16) -> i32 {
    match id {
        315 => 3,   // shrimp
        319 => 3,   // anchovies? (anchovies 319)
        325 => 4,   // sardine
        347 => 4,   // herring
        355 => 5,   // mackerel
        333 => 7,   // trout
        339 => 7,   // cod
        329 => 9,   // salmon
        361 => 9,   // tuna
        379 => 12,  // lobster
        373 => 16,  // swordfish
        385 => 20,  // shark
        391 => 22,  // manta ray
        397 => 21,  // sea turtle
        2084 => 9,  // fruit blast
        2191 => 12, // worm hole
        2209 => 7,  // chocchip crunchies
        2259 => 11, // cheese and tomato batta
        1969 => 2,  // cabbage
        2309 => 2,  // bread
        6961 | 6962 | 6965 => 6,
        1971 => 5, // kebab
        _ => 0,
    }
}

/// Raw food: (cooked id, burnt id, xp, level req).
fn raw_food(id: u16) -> Option<(u16, u16, f64, u8)> {
    match id {
        317 => Some((315, 7954, 30.0, 1)),   // raw shrimp
        2132 => Some((2142, 2146, 30.0, 1)), // raw beef (burnt = Witch's Potion)
        327 => Some((325, 323, 40.0, 1)),    // raw sardine
        345 => Some((347, 357, 50.0, 5)),    // raw herring
        349 => Some((351, 343, 60.0, 10)),   // raw anchovies? (pike uses 349/351)
        335 => Some((333, 343, 70.0, 15)),   // raw trout
        341 => Some((339, 343, 75.0, 18)),   // raw cod
        331 => Some((329, 343, 90.0, 25)),   // raw salmon
        359 => Some((361, 367, 100.0, 30)),  // raw tuna
        377 => Some((379, 381, 120.0, 40)),  // raw lobster
        371 => Some((373, 375, 140.0, 45)),  // raw swordfish
        395 => Some((397, 400, 211.3, 82)),  // raw sea turtle
        389 => Some((391, 394, 216.3, 91)),  // raw manta ray
        _ => None,
    }
}

/// Smelts the backpack's ores at a furnace: copper+tin → bronze bar,
/// iron → iron bar (50% success below 45 Smithing, classic). Returns the
/// message when at least one bar was made.
fn smelt_backpack(player: &mut Player) -> Option<String> {
    let level = player.skills.levels()[skill_id::SMITHING];
    let copper = player.count_item(ITEM_COPPER_ORE);
    let tin = player.count_item(ITEM_TIN_ORE);
    let iron = player.count_item(ITEM_IRON_ORE);
    let mut made: Option<String> = None;
    if copper > 0 && tin > 0 && level >= 1 {
        let n = copper.min(tin);
        remove_items(player, ITEM_COPPER_ORE, n);
        remove_items(player, ITEM_TIN_ORE, n);
        let free = free_space_for(player, ITEM_BRONZE_BAR).min(n);
        let _ = player.add_item(ITEM_BRONZE_BAR, free);
        made = Some(format!("You smelt {free} bronze bars."));
    }
    if iron > 0 && level >= 15 {
        let ok = if level >= 45 {
            iron
        } else {
            ((iron as f64) * 0.5).floor() as u32
        };
        remove_items(player, ITEM_IRON_ORE, iron);
        let free = free_space_for(player, ITEM_IRON_BAR).min(ok);
        let _ = player.add_item(ITEM_IRON_BAR, free);
        let msg = format!("You smelt {free} iron bars.");
        made = Some(match made {
            Some(prev) => format!("{prev} {msg}"),
            None => msg,
        });
    }
    made
}

/// Smiths one bronze bar at an anvil into a bronze dagger (1 bar + hammer).
/// Returns the message when a dagger was smithed.
fn smith_backpack(player: &mut Player) -> Option<String> {
    let level = player.skills.levels()[skill_id::SMITHING];
    let bars = player.count_item(ITEM_BRONZE_BAR);
    if bars == 0 {
        return Some("You need bronze bars to smith here.".to_string());
    }
    if level < 1 {
        return Some("You need Smithing level 1 to do that.".to_string());
    }
    if player.count_item(ITEM_HAMMER) == 0 {
        return Some("You need a hammer to work the metal.".to_string());
    }
    if !has_free_slot(player) {
        return Some("You don't have enough pack space.".to_string());
    }
    remove_items(player, ITEM_BRONZE_BAR, 1);
    let _ = player.add_item(ITEM_BRONZE_DAGGER, 1);
    Some("You hammer the bronze bar into a dagger.".to_string())
}

/// Cooks the first raw food in the pack on a range/fire. Returns
/// (message, cooking XP, success). Burnt food earns XP but no diary credit.
fn cook_backpack(player: &mut Player, on_range: bool) -> (String, f64, bool) {
    let level = player.skills.levels()[skill_id::COOKING];
    for (slot, stack) in player.inventory.iter().enumerate() {
        if let Some((cooked, burnt, xp, req)) = raw_food(stack.id) {
            if level < req {
                return (
                    format!("You need Cooking level {req} to cook that."),
                    0.0,
                    false,
                );
            }
            // ranges burn less (classic bonus)
            let stop_at = req + if on_range { 27 } else { 33 };
            let burn = if level >= stop_at || capes::grants(&player.equipment, skill_id::COOKING) {
                0.0
            } else {
                ((stop_at - level) as f64 / 33.0 * 0.55).clamp(0.02, 0.55)
            };
            let slot = slot as u8;
            stack_decrement(player, slot);
            let product = if rand::thread_rng().gen::<f64>() < burn {
                burnt
            } else {
                cooked
            };
            let _ = player.add_item(product, 1);
            let msg = if product == burnt {
                "You accidentally burn the food.".to_string()
            } else {
                "You successfully cook the food.".to_string()
            };
            return (msg, xp, product == cooked);
        }
    }
    ("You have nothing to cook.".to_string(), 0.0, false)
}

/// Combat styles resolved from equipment and the selected spell (#48).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatStyle {
    Melee,
    Ranged,
    /// Index into the shared spell catalogue.
    Magic(u8),
}

/// A selected spell or bow keeps its style even if supplies run out. A
/// failed cast must stop combat before a melee attack can be attempted.
pub fn combat_style(player: &Player, _defs: &ItemDefs) -> CombatStyle {
    if player.spell != u8::MAX {
        return CombatStyle::Magic(player.spell);
    }
    if ranged::weapon(player).is_some() {
        return CombatStyle::Ranged;
    }
    CombatStyle::Melee
}

/// Rune costs for a catalogue entry, before equipped staff substitutions.
pub fn spell_runes(spell: u8) -> &'static [(u16, u32)] {
    rs2009_protocol::magic::SPELLS
        .get(usize::from(spell))
        .map_or(&[], |s| s.runes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rs2009_config::WorldProps;

    fn test_world() -> WorldState {
        let db = Db::open_in_memory().unwrap();
        WorldState::new(WorldProps::default(), db)
    }

    #[test]
    fn tick_advances_and_regen_energy() {
        let mut world = test_world();
        let (result, msg) = world.login_player("ticktest", "pw").unwrap();
        assert!(matches!(result, LoginResult::AutoCreated(_)));
        assert!(msg.contains("Welcome"));

        // Agility 99 restore is 60 / (175 - 99) = 0.7895 a tick (#66)
        {
            let pl = world.players.get_mut("ticktest").unwrap();
            pl.run_energy = 50;
            pl.skills.add_xp(skill_id::AGILITY, 13_034_431.0, 1.0);
        }
        for _ in 0..10 {
            world.step_tick();
        }
        // 50 + 10 * 0.7895 = 57.89 -> shown as 57
        assert_eq!(world.players.get("ticktest").unwrap().run_energy, 57);
        assert_eq!(world.tick_count, 10);
    }

    #[test]
    fn login_auto_creates_and_saves_round_trip() {
        let mut world = test_world();
        let (result, _) = world.login_player("saver", "pw").unwrap();
        assert!(matches!(result, LoginResult::AutoCreated(_)));
        // noauth_default_admin promotes
        let player = world.players.get("saver").unwrap();
        assert_eq!(player.rights, Rights::Admin);
        assert_eq!(player.position.x, 3222);

        // change something then save/logout
        world.players.get_mut("saver").unwrap().position.y = 9999;
        assert!(world.logout_player("saver").unwrap());

        // relogin loads the saved position
        let (_, _) = world.login_player("saver", "pw").unwrap();
        let player = world.players.get("saver").unwrap();
        assert_eq!(player.position.y, 9999);
    }

    #[test]
    fn use_auth_true_rejects_unknown_login() {
        let db = Db::open_in_memory().unwrap();
        let mut props = WorldProps::default();
        props.use_auth = true;
        let mut world = WorldState::new(props, db);
        let (result, _) = world.login_player("ghost", "pw").unwrap();
        assert!(matches!(result, LoginResult::Failed(_)));
        assert!(world.players.is_empty());
    }

    #[test]
    fn xp_rate_multiplies() {
        let mut world = test_world();
        world.login_player("xp", "pw").unwrap();
        // default props: rate 5.0
        let gain = world.add_player_xp("xp", 0, 10.0).unwrap();
        assert_eq!(gain.xp_gained, 50);
    }

    #[test]
    fn ge_order_via_world() {
        let mut world = test_world();
        world.login_player("trader", "pw").unwrap();
        world.players.get_mut("trader").unwrap().add_item(995, 360);
        let trades = world
            .ge_place_order("trader", 1511, GeSide::Buy, 3, 120)
            .unwrap();
        assert_eq!(trades.len(), 1, "autostock fills at guide price");
        assert_eq!(trades[0].amount, 3);
    }

    #[test]
    fn lumbridge_spawns_present_when_bots_enabled() {
        let world = test_world();
        assert!(!world.npcs.is_empty());
        // most spawns are on the ground plane; batch 3 places Captain
        // Rovin (plane 2) and Sir Vyvin (plane 1) in the Varrock palace
        assert!(world.npcs.iter().filter(|n| n.position.plane > 0).count() >= 2);
    }

    #[test]
    fn world_row_registered_and_heartbeat() {
        let world = test_world();
        world.register_world_row(1, 0).unwrap();
        world.heartbeat_world_row().unwrap();
        let worlds = rs2009_db::worlds::list_worlds(&world.db).unwrap();
        assert_eq!(worlds.len(), 1, "seed row reused via upsert");
    }

    #[test]
    fn walk_target_moves_player_over_ticks() {
        let mut world = test_world();
        world.login_player("walker", "pw").unwrap();
        assert!(world.set_walk_target("walker", 3227, 3218, false));
        // 5 tiles east (3222 -> 3227) with the pass-all map: 5 ticks walking
        for _ in 0..5 {
            world.step_tick();
        }
        let pos = world.players.get("walker").unwrap().position;
        assert_eq!((pos.x, pos.y), (3227, 3218));
        assert!(world.players.get("walker").unwrap().walk_target.is_none());
    }

    #[test]
    fn walk_sessions_receive_position_frames() {
        let mut world = test_world();
        world.login_player("mover", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        assert!(world.attach_session("mover", tx));
        assert!(world.set_walk_target("mover", 3224, 3218, false));
        for _ in 0..2 {
            world.step_tick();
        }
        let mut pos_frames = 0;
        while let Ok(frame) = rx.try_recv() {
            if frame[0] == packets::OPCODE_PLAYER_POS {
                pos_frames += 1;
            }
        }
        assert!(pos_frames >= 2, "one frame per step, got {pos_frames}");
        let pos = world.players.get("mover").unwrap().position;
        assert_eq!((pos.x, pos.y), (3224, 3218));
    }

    #[test]
    fn nearby_appearance_speech_and_departure() {
        let mut world = test_world();
        world.login_player("alice", "pw").unwrap();
        world.login_player("bob", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("alice", tx);
        let (tx, mut own) = mpsc::unbounded_channel();
        world.attach_session("bob", tx);
        let bob = world.players.get_mut("bob").unwrap();
        bob.appearance.gender = 1;
        bob.appearance.kit_indices = Some([0; 7]);
        world.stream_players();
        let frame = rx.try_recv().unwrap();
        let views = packets::decode_nearby(&frame[1..]).unwrap();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].name, "bob");
        assert_eq!(views[0].design.gender, 1);
        own.try_recv().unwrap();
        world.stream_players();
        assert!(rx.try_recv().is_err());
        world.chat("bob", "hey");
        for (queue, who) in [(&mut own, ""), (&mut rx, "bob")] {
            assert_eq!(
                queue.try_recv().unwrap(),
                packets::encode_message("bob: hey")
            );
            assert_eq!(
                queue.try_recv().unwrap(),
                packets::encode_speech(who, "hey")
            );
        }
        world.players.get_mut("bob").unwrap().position.plane = 1;
        world.stream_players();
        assert_eq!(rx.try_recv().unwrap(), packets::encode_nearby(&[]));
        world.chat("bob", "out of sight");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn chat_command_pos_replies() {
        let mut world = test_world();
        world.login_player("cmdr", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("cmdr", tx);
        world.chat("cmdr", "::pos");
        let mut saw = false;
        while let Ok(frame) = rx.try_recv() {
            if frame[0] == packets::OPCODE_MESSAGE {
                saw = true;
            }
        }
        assert!(saw);
    }

    #[test]
    fn attack_npc_kills_and_grants_xp() {
        let mut world = test_world();
        world.login_player("slayer", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("slayer", tx);
        // pick a Man (npc_id 1) spawn
        let man = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 1 && n.alive())
            .expect("Man spawn exists");
        let idx = man.index;
        let pos = man.position;
        // teleport next to the Man
        world.players.get_mut("slayer").unwrap().position = Position {
            x: pos.x,
            y: pos.y + 1,
            plane: 0,
        };
        assert!(world.attack_npc("slayer", idx));
        // fight until dead (attack every 4 ticks; Man has 7 hp)
        let mut died = false;
        for _ in 0..200 {
            world.step_tick();
            if !world.npcs.iter().any(|n| n.index == idx && n.alive()) {
                died = true;
                break;
            }
        }
        assert!(died, "the Man should die eventually");
        let player = world.players.get("slayer").unwrap();
        assert!(player.skills.xp[packets::skill_id::ATTACK] > 0);
        // and it respawns after 16 ticks
        for _ in 0..20 {
            world.step_tick();
        }
        assert!(world.npcs.iter().any(|n| n.index == idx && n.alive()));
    }

    #[test]
    fn walking_cancels_combat() {
        let mut world = test_world();
        world.login_player("coward", "pw").unwrap();
        let man = world.npcs.iter().find(|n| n.npc_id == 1).unwrap();
        let idx = man.index;
        assert!(world.attack_npc("coward", idx));
        assert!(world.set_walk_target("coward", 3222, 3218, false));
        assert!(world.players.get("coward").unwrap().combat_target.is_none());
    }

    #[test]
    fn npc_death_drops_ground_items_and_frames() {
        let mut world = test_world();
        world.login_player("looter", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("looter", tx);
        let man = world
            .npcs
            .iter_mut()
            .find(|n| n.npc_id == 1 && n.alive())
            .unwrap();
        // This checks death loot, not who wins a random duel. Keep the corpse
        // tile fixed and deliver one known lethal hit through the real queue.
        man.wander_cooldown = 10;
        man.hp = 1;
        let idx = man.index;
        let pos = man.position;
        world.players.get_mut("looter").unwrap().position = Position {
            x: pos.x,
            y: pos.y + 1,
            plane: 0,
        };
        while rx.try_recv().is_ok() {}
        world.spell_hits.push(magic::PendingHit {
            caster: "looter".into(),
            caster_uid: world.players["looter"].uid,
            target: idx,
            generation: world.npc_generation(idx),
            spell: *rs2009_protocol::magic::SPELLS
                .iter()
                .find(|s| s.name == "Wind Strike")
                .unwrap(),
            damage: 1,
            at: world.tick_count + 1,
        });
        assert!(!world
            .ground_items
            .iter()
            .any(|i| i.item_id == ITEM_BONES && i.position == pos));
        world.step_tick();
        assert!(!world.npcs.iter().any(|n| n.index == idx && n.alive()));
        // bones always drop on the corpse tile
        assert!(world
            .ground_items
            .iter()
            .any(|i| i.item_id == ITEM_BONES && i.position == pos));
        // The session receives these bones, not an unrelated spawn frame.
        let expected = packets::GroundItemView {
            x: pos.x,
            y: pos.y,
            plane: pos.plane,
            item_id: ITEM_BONES,
            amount: 1,
        };
        let mut bone_spawns = 0;
        while let Ok(frame) = rx.try_recv() {
            if frame[0] == packets::OPCODE_GROUND_ITEM_SPAWN
                && packets::decode_ground_item_spawn(&frame[1..]).unwrap() == expected
            {
                bone_spawns += 1;
            }
        }
        assert_eq!(
            bone_spawns, 1,
            "sessions receive the bone drop exactly once"
        );
        world.step_tick();
        while let Ok(frame) = rx.try_recv() {
            if frame[0] == packets::OPCODE_GROUND_ITEM_SPAWN {
                assert_ne!(
                    packets::decode_ground_item_spawn(&frame[1..]).unwrap(),
                    expected,
                    "a later tick cannot replay death loot"
                );
            }
        }
    }

    #[test]
    fn pickup_moves_item_into_inventory() {
        let mut world = test_world();
        world.login_player("grabber", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("grabber", tx);
        let drop_tile = Position {
            x: 3222,
            y: 3219,
            plane: 0,
        };
        world.spawn_ground_item(ITEM_BONES, 1, drop_tile);
        let before = world.players.get("grabber").unwrap().inventory.len();
        assert!(world.pickup_item("grabber", drop_tile.x, drop_tile.y, ITEM_BONES));
        // (only the quest items — eggs/skull — remain, never despawning)
        assert!(!world.ground_items.iter().any(|i| i.item_id == ITEM_BONES));
        let player = world.players.get("grabber").unwrap();
        assert_eq!(player.inventory.len(), before + 1);
        assert!(player.inventory.iter().any(|s| s.id == ITEM_BONES));
        // remove frame broadcast
        let mut saw_remove = false;
        while let Ok(frame) = rx.try_recv() {
            if frame[0] == packets::OPCODE_GROUND_ITEM_REMOVE {
                saw_remove = true;
            }
        }
        assert!(saw_remove);
        // picking up again finds nothing
        assert!(!world.pickup_item("grabber", drop_tile.x, drop_tile.y, ITEM_BONES));
    }

    #[test]
    fn pickup_requires_closeness_and_space() {
        let mut world = test_world();
        world.login_player("faraway", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("faraway", tx);
        // An identical stack upstairs must not mask the one on this floor.
        let upstairs = Position { plane: 1, ..SPAWN };
        world.spawn_ground_item(ITEM_BONES, 1, upstairs);
        assert!(!world.pickup_item("faraway", SPAWN.x, SPAWN.y, ITEM_BONES));
        world.spawn_ground_item(ITEM_BONES, 1, SPAWN);
        assert!(world.pickup_item("faraway", SPAWN.x, SPAWN.y, ITEM_BONES));
        assert!(world.ground_items.iter().any(|i| i.position == upstairs));
        // item 10 tiles away: refused
        world.spawn_ground_item(ITEM_COINS, 5, p(3232, 3218));
        assert!(!world.pickup_item("faraway", 3232, 3218, ITEM_COINS));
        assert!(world
            .ground_items
            .iter()
            .any(|i| i.item_id == ITEM_COINS && i.position == p(3232, 3218)));
        // fill the pack (no coin stack in it, so coins cannot merge), then an
        // adjacent item must stay on the ground
        {
            let player = world.players.get_mut("faraway").unwrap();
            player.inventory.clear();
            while player.add_item(526, 1) {}
        }
        let nearby = p(3222, 3219);
        world.spawn_ground_item(ITEM_COINS, 5, nearby);
        assert!(!world.pickup_item("faraway", nearby.x, nearby.y, ITEM_COINS));
        assert!(world
            .ground_items
            .iter()
            .any(|i| i.item_id == ITEM_COINS && i.position == nearby));
    }

    #[test]
    fn ground_items_despawn_after_timeout() {
        let mut world = test_world();
        world.login_player("slowpoke", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("slowpoke", tx);
        world.spawn_ground_item(ITEM_BONES, 1, p(3222, 3219));
        // tick past the despawn deadline
        for _ in 0..GROUND_ITEM_DESPAWN_TICKS + 1 {
            world.step_tick();
        }
        // (only the never-despawning quest items — eggs/skull — remain)
        assert!(!world.ground_items.iter().any(|i| i.item_id == ITEM_BONES));
        let mut saw_remove = false;
        while let Ok(frame) = rx.try_recv() {
            if frame[0] == packets::OPCODE_GROUND_ITEM_REMOVE {
                saw_remove = true;
            }
        }
        assert!(saw_remove, "despawn must broadcast a remove frame");
    }

    #[test]
    fn drop_table_always_contains_bones() {
        for id in 1..=9u16 {
            let drops = roll_npc_drops(id);
            assert!(drops.contains(&(ITEM_BONES, 1)), "npc {id} drops bones");
        }
    }

    #[test]
    fn tutorial_dough_recipe_survives_quest_recipe_dispatch() {
        let mut world = test_world();
        world.login_player("tutorialdough", "pw").unwrap();
        let p = world.players.get_mut("tutorialdough").unwrap();
        p.tutorial_step = Some(19);
        p.position = tutorial::START;
        p.inventory.clear();
        assert!(p.add_item(1929, 1));
        assert!(p.add_item(1933, 1));
        assert!(world.use_item_on_item("tutorialdough", 0, 1));
        let p = &world.players["tutorialdough"];
        assert_eq!(p.inventory_count(2307), 1);
        assert_eq!(p.inventory_count(1929), 0);
        assert_eq!(p.inventory_count(1933), 0);
        assert_ne!(p.tutorial_step, Some(19));
    }

    #[test]
    fn shop_buy_raises_price_and_restocks() {
        let mut world = test_world();
        world.login_player("buyer", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("buyer", tx);
        let shop = crate::shops::shop_of_npc(520).expect("Lumbridge general store");
        {
            let player = world.players.get_mut("buyer").unwrap();
            player.inventory.clear();
            player.add_item(ITEM_COINS, 1_000);
        }
        world.open_shop("buyer", shop, 520);
        // 10 pots from the 30-strong main stock
        assert!(world.shop_action("buyer", 520, 1931, 10, true));
        assert_eq!(world.shop_main_stock(shop, 1931), 20);
        let entry = world
            .shop_entries(shop)
            .into_iter()
            .find(|e| e.item_id == 1931)
            .unwrap();
        assert_eq!(entry.amount, 20);
        assert!(entry.price >= 2, "price rises as stock falls");
        // one unit restocks on the item's timer
        world.tick_count = crate::shops::RESTOCK_TICKS;
        world.tick_shops();
        assert_eq!(world.shop_main_stock(shop, 1931), 21);
    }

    #[test]
    fn shop_sell_adds_player_stock() {
        let mut world = test_world();
        world.login_player("seller", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("seller", tx);
        let shop = crate::shops::shop_of_npc(520).expect("Lumbridge general store");
        {
            let player = world.players.get_mut("seller").unwrap();
            player.inventory.clear();
            player.add_item(1931, 5);
        }
        world.open_shop("seller", shop, 520);
        assert!(world.shop_action("seller", 520, 1931, 5, false));
        assert_eq!(world.shop_player_stock.get(&(shop, 1931)).copied(), Some(5));
        let entry = world
            .shop_entries(shop)
            .into_iter()
            .find(|e| e.item_id == 1931)
            .unwrap();
        assert_eq!(entry.amount, 35, "main 30 + player 5");
        // specialty shops refuse items they do not stock
        let bob = crate::shops::shop_of_npc(519).expect("Bob's axes");
        world.open_shop("seller", bob, 519);
        assert!(!world.shop_action("seller", 519, 526, 1, false));
    }

    fn trade_pair() -> WorldState {
        let mut world = test_world();
        world.login_player("alice", "pw").unwrap();
        world.login_player("bob", "pw").unwrap();
        for name in ["alice", "bob"] {
            let player = world.players.get_mut(name).unwrap();
            player.inventory.clear();
            player.position = SPAWN;
        }
        world
    }

    #[test]
    fn herblore_cleans_herbs_and_mixes_potions() {
        let mut world = test_world();
        // pin the XP rate so the test can assert the exact tuned values
        world.props.default_xp_rate = 1.0;
        world.login_player("herbalist", "pw").unwrap();
        {
            let player = world.players.get_mut("herbalist").unwrap();
            player.inventory.clear();
            player.add_item(199, 1); // grimy guam
            player.add_item(227, 2); // two vials of water
            player.add_item(221, 1); // eye of newt
        }
        // level 1: cleaning guam (level 3) is refused and does not consume it
        assert!(world.item_action("herbalist", 0, packets::item_action::CLEAN));
        assert_eq!(world.players.get("herbalist").unwrap().count_item(199), 1);
        assert_eq!(
            world.players.get("herbalist").unwrap().skills.xp[skill_id::HERBLORE],
            0
        );
        // level 99: clean, then mix guam (unf) + eye of newt
        world.add_player_xp("herbalist", skill_id::HERBLORE, 13_034_431.0);
        let before = world.players.get("herbalist").unwrap().skills.xp[skill_id::HERBLORE];
        assert!(world.item_action("herbalist", 0, packets::item_action::CLEAN));
        {
            let player = world.players.get("herbalist").unwrap();
            assert_eq!(player.count_item(199), 0);
            assert_eq!(player.count_item(249), 1);
            assert_eq!(player.skills.xp[skill_id::HERBLORE], before + 3);
        }
        // clean guam (slot 0) + vial of water (slot 1) -> guam potion (unf)
        assert!(world.use_item_on_item("herbalist", 0, 1));
        let (unf_slot, eye_slot) = {
            let player = world.players.get("herbalist").unwrap();
            assert_eq!(player.count_item(249), 0);
            assert_eq!(player.count_item(227), 1);
            assert_eq!(player.count_item(91), 1);
            let slot = |id: u16| player.inventory.iter().position(|s| s.id == id).unwrap() as u8;
            (slot(91), slot(221))
        };
        // unfinished potion + eye of newt -> attack potion (3)
        assert!(world.use_item_on_item("herbalist", unf_slot, eye_slot));
        {
            let player = world.players.get("herbalist").unwrap();
            assert_eq!(player.count_item(91), 0);
            assert_eq!(player.count_item(221), 0);
            assert_eq!(player.count_item(121), 1);
            assert_eq!(player.count_item(227), 1, "the spare vial stays");
            assert_eq!(player.skills.xp[skill_id::HERBLORE], before + 3 + 25);
        }
        // a pair with no recipe does nothing
        assert!(world.use_item_on_item("herbalist", 0, 1));
        assert_eq!(world.players.get("herbalist").unwrap().count_item(227), 1);
    }

    #[test]
    fn fletching_carves_strings_and_tips_over_the_item_on_item_path() {
        let mut world = test_world();
        world.props.default_xp_rate = 1.0;
        world.login_player("fletcher", "pw").unwrap();
        {
            let player = world.players.get_mut("fletcher").unwrap();
            player.inventory.clear();
            player.add_item(946, 1); // knife
            player.add_item(1515, 1); // yew log
        }
        // level 1: the menu opens, but the yew shortbow is refused
        assert!(world.use_item_on_item("fletcher", 0, 1));
        assert_eq!(
            world.players.get("fletcher").unwrap().pending_fletch,
            Some(1515)
        );
        world.dialogue_choice("fletcher", 0);
        {
            let player = world.players.get("fletcher").unwrap();
            assert_eq!(player.count_item(1515), 1, "the log stays");
            assert_eq!(player.count_item(68), 0);
            assert_eq!(player.skills.xp[skill_id::FLETCHING], 0);
            assert!(player.pending_fletch.is_none());
        }
        // level 99: carve, string, feathers and arrow heads
        world.add_player_xp("fletcher", skill_id::FLETCHING, 13_034_431.0);
        let before = world.players.get("fletcher").unwrap().skills.xp[skill_id::FLETCHING];
        assert!(world.use_item_on_item("fletcher", 0, 1));
        world.dialogue_choice("fletcher", 0);
        {
            let player = world.players.get("fletcher").unwrap();
            assert_eq!(player.count_item(1515), 0);
            assert_eq!(player.count_item(68), 1, "yew shortbow (u)");
            assert_eq!(player.skills.xp[skill_id::FLETCHING], before + 68);
        }
        // (slot 0 knife, slot 1 unstrung bow)
        {
            let player = world.players.get_mut("fletcher").unwrap();
            player.add_item(1777, 1); // bow string
        }
        assert!(world.use_item_on_item("fletcher", 1, 2));
        {
            let player = world.players.get("fletcher").unwrap();
            assert_eq!(player.count_item(68), 0);
            assert_eq!(player.count_item(1777), 0);
            assert_eq!(player.count_item(857), 1, "strung yew shortbow");
            assert_eq!(player.skills.xp[skill_id::FLETCHING], before + 68 + 68);
        }
        // feather + 15 shafts -> 15 headless arrows (1 XP each)
        {
            let player = world.players.get_mut("fletcher").unwrap();
            player.add_item(52, 15);
            player.add_item(314, 15);
        }
        assert!(world.use_item_on_item("fletcher", 2, 3));
        {
            let player = world.players.get("fletcher").unwrap();
            assert_eq!(player.count_item(52), 0);
            assert_eq!(player.count_item(314), 0);
            assert_eq!(player.count_item(53), 15);
            assert_eq!(player.skills.xp[skill_id::FLETCHING], before + 68 + 68 + 15);
        }
        // bronze arrowtips + headless arrows -> bronze arrows (1.3 XP each)
        {
            let player = world.players.get_mut("fletcher").unwrap();
            player.add_item(39, 15);
        }
        assert!(world.use_item_on_item("fletcher", 2, 3));
        {
            let player = world.players.get("fletcher").unwrap();
            assert_eq!(player.count_item(53), 0);
            assert_eq!(player.count_item(39), 0);
            assert_eq!(player.count_item(882), 15);
            assert_eq!(
                player.skills.xp[skill_id::FLETCHING],
                before + 68 + 68 + 15 + 20,
                "1.3 XP x 15 rounds to 20"
            );
        }
    }

    #[test]
    fn fletching_refuses_wrong_pairs_without_touching_items() {
        let mut world = test_world();
        world.login_player("nofletch", "pw").unwrap();
        {
            let player = world.players.get_mut("nofletch").unwrap();
            player.inventory.clear();
            player.add_item(946, 1); // knife: not a fletching pair with a feather
            player.add_item(314, 1);
            player.add_item(9454, 1); // bronze crossbow (u)
        }
        assert!(world.use_item_on_item("nofletch", 0, 1));
        {
            let player = world.players.get("nofletch").unwrap();
            assert_eq!(player.count_item(946), 1);
            assert_eq!(player.count_item(314), 1);
            assert_eq!(player.skills.xp[skill_id::FLETCHING], 0);
        }
        // a bow string cannot string a crossbow
        {
            let player = world.players.get_mut("nofletch").unwrap();
            player.add_item(1777, 1);
        }
        assert!(world.use_item_on_item("nofletch", 2, 3));
        let player = world.players.get("nofletch").unwrap();
        assert_eq!(player.count_item(1777), 1);
        assert_eq!(player.count_item(9454), 1);
        assert_eq!(player.count_item(9174), 0);
    }

    #[test]
    fn trade_completes_with_items_and_coins() {
        use packets::trade_action as act;
        let mut world = trade_pair();
        {
            let alice = world.players.get_mut("alice").unwrap();
            alice.add_item(995, 1_000);
            alice.add_item(1277, 1);
            world.players.get_mut("bob").unwrap().add_item(1511, 2);
        }
        assert!(world.request_trade("alice", "bob"));
        assert!(world.accept_trade_request("bob"));
        assert!(world.trade_action("alice", act::OFFER, 0, 1_000));
        // the sword moved into slot 0 after the coins left
        assert!(world.trade_action("alice", act::OFFER, 0, 1));
        assert!(world.trade_action("bob", act::OFFER, 0, 2));
        assert!(world.trade_action("alice", act::ACCEPT, 0, 0));
        assert_eq!(
            world.trade_view(0, "alice").unwrap().stage,
            0,
            "one accept stays on the offer screen"
        );
        assert!(world.trade_action("bob", act::ACCEPT, 0, 0));
        let view = world.trade_view(0, "alice").unwrap();
        assert_eq!(view.stage, 1, "both accepts open the confirm screen");
        assert!(view.my_accepted && view.their_accepted);
        assert!(world.trade_action("alice", act::CONFIRM, 0, 0));
        assert!(world.trade_action("bob", act::CONFIRM, 0, 0));
        assert!(world.trades.is_empty(), "the trade ended");
        let alice = world.players.get("alice").unwrap();
        let bob = world.players.get("bob").unwrap();
        assert_eq!(alice.count_item(995), 0);
        assert_eq!(alice.count_item(1277), 0);
        assert_eq!(alice.count_item(1511), 2);
        assert_eq!(bob.count_item(995), 1_000);
        assert_eq!(bob.count_item(1277), 1);
        assert_eq!(bob.count_item(1511), 0);
    }

    #[test]
    fn trade_decline_returns_every_item() {
        use packets::trade_action as act;
        let mut world = trade_pair();
        {
            world.players.get_mut("alice").unwrap().add_item(995, 500);
            world.players.get_mut("bob").unwrap().add_item(1511, 3);
        }
        assert!(world.request_trade("alice", "bob"));
        assert!(world.accept_trade_request("bob"));
        assert!(world.trade_action("alice", act::OFFER, 0, 500));
        assert!(world.trade_action("bob", act::OFFER, 0, 3));
        assert!(world.trade_action("bob", act::DECLINE, 0, 0));
        assert!(world.trades.is_empty());
        let alice = world.players.get("alice").unwrap();
        let bob = world.players.get("bob").unwrap();
        assert_eq!(alice.count_item(995), 500);
        assert_eq!(alice.count_item(1511), 0);
        assert_eq!(bob.count_item(1511), 3);
        assert_eq!(bob.count_item(995), 0);
    }

    #[test]
    fn trade_offer_change_resets_both_accepts() {
        use packets::trade_action as act;
        let mut world = trade_pair();
        {
            let alice = world.players.get_mut("alice").unwrap();
            alice.add_item(995, 100);
            alice.add_item(1277, 1);
            world.players.get_mut("bob").unwrap().add_item(1511, 1);
        }
        assert!(world.request_trade("alice", "bob"));
        assert!(world.accept_trade_request("bob"));
        assert!(world.trade_action("alice", act::OFFER, 0, 100));
        assert!(world.trade_action("bob", act::OFFER, 0, 1));
        assert!(world.trade_action("alice", act::ACCEPT, 0, 0));
        assert!(world.trade_action("bob", act::ACCEPT, 0, 0));
        assert_eq!(world.trade_view(0, "alice").unwrap().stage, 1);
        // adding an item after the first accept resets both players
        assert!(world.trade_action("alice", act::OFFER, 0, 1));
        let view = world.trade_view(0, "alice").unwrap();
        assert_eq!(view.stage, 0);
        assert!(!view.my_accepted && !view.their_accepted);
        assert!(world.trade_action("alice", act::DECLINE, 0, 0));
        let alice = world.players.get("alice").unwrap();
        assert_eq!(alice.count_item(995), 100);
        assert_eq!(alice.count_item(1277), 1);
        assert_eq!(world.players.get("bob").unwrap().count_item(1511), 1);
    }

    #[test]
    fn trade_blocks_when_the_receiver_has_no_space() {
        use packets::trade_action as act;
        let mut world = trade_pair();
        {
            world.players.get_mut("alice").unwrap().add_item(995, 100);
            let bob = world.players.get_mut("bob").unwrap();
            for id in 1_000u16..1_028 {
                assert!(bob.add_item(id, 1));
            }
        }
        assert!(world.request_trade("alice", "bob"));
        assert!(world.accept_trade_request("bob"));
        assert!(world.trade_action("alice", act::OFFER, 0, 100));
        assert!(world.trade_action("alice", act::ACCEPT, 0, 0));
        assert!(world.trade_action("bob", act::ACCEPT, 0, 0));
        assert!(world.trade_action("alice", act::CONFIRM, 0, 0));
        assert!(!world.trade_action("bob", act::CONFIRM, 0, 0));
        assert_eq!(world.trades.len(), 1, "the trade stays open");
        assert!(world.trade_action("bob", act::DECLINE, 0, 0));
        assert_eq!(world.players.get("alice").unwrap().count_item(995), 100);
        assert_eq!(world.players.get("bob").unwrap().inventory.len(), 28);
    }

    #[test]
    fn equip_moves_item_and_boosts_strength() {
        let mut world = test_world();
        world.login_player("knight", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("knight", tx);
        // find the bronze sword in the default starter pack
        let sword_slot = {
            let player = world.players.get("knight").unwrap();
            player
                .inventory
                .iter()
                .position(|s| s.id == 1277)
                .expect("starter pack has the bronze sword") as u8
        };
        // sword (+5 str) + shield (0): total bonus 5
        assert!(world.item_action("knight", sword_slot, packets::item_action::EQUIP));
        let player = world.players.get("knight").unwrap();
        assert!(player.equipment.iter().any(|s| s.id == 1277));
        assert!(!player.inventory.iter().any(|s| s.id == 1277));
        assert_eq!(world.item_defs.strength_bonus(&player.equipment), 5);
        // wire: inventory + equipment frames pushed
        let (mut saw_inv, mut saw_equip) = (false, false);
        while let Ok(frame) = rx.try_recv() {
            match frame[0] {
                packets::OPCODE_INVENTORY => saw_inv = true,
                packets::OPCODE_EQUIPMENT => saw_equip = true,
                _ => {}
            }
        }
        assert!(saw_inv && saw_equip);
        // unequip returns it to the pack
        assert!(world.item_action("knight", 0, packets::item_action::UNEQUIP));
        let player = world.players.get("knight").unwrap();
        assert!(player.inventory.iter().any(|s| s.id == 1277));
        assert_eq!(world.item_defs.strength_bonus(&player.equipment), 0);
    }

    #[test]
    fn equip_rejects_nonwearables_and_unknown() {
        let mut world = test_world();
        world.login_player("fashion", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("fashion", tx);
        // bones (slot 0 after clearing? find bones if present; use tinderbox 590)
        let tinder = {
            let player = world.players.get("fashion").unwrap();
            player
                .inventory
                .iter()
                .position(|s| s.id == 590)
                .expect("starter pack has a tinderbox") as u8
        };
        assert!(!world.item_action("fashion", tinder, packets::item_action::EQUIP));
        // unknown slot
        assert!(!world.item_action("fashion", 27, packets::item_action::EQUIP));
        // unknown action id
        assert!(!world.item_action("fashion", 0, 99));
        let _ = &mut rx; // messages may be queued; nothing to assert
    }

    #[test]
    fn equip_respects_level_requirements() {
        let mut world = test_world();
        world.login_player("noob", "pw").unwrap();
        // rune axe 1359: str +29 but requires Mining/Axe... our fallback has
        // no rune axe, so use a custom defs table with requirements
        let mut defs = crate::items::ItemDefs::fallback();
        defs.insert(crate::items::ItemDef {
            id: 1359,
            name: "Rune axe".into(),
            examine: String::new(),
            equipable: true,
            equipment_slot: crate::items::slot::WEAPON,
            melee_strength: 29,
            shop_price: 0,
            two_handed: false,
            requirements: vec![(rs2009_protocol::packets::skill_id::MINING as u8, 41)],
        });
        world.item_defs = defs;
        {
            let player = world.players.get_mut("noob").unwrap();
            player.inventory.clear();
            player.inventory.push(rs2009_db::saves::ItemStack {
                id: 1359,
                amount: 1,
            });
        }
        assert!(!world.item_action("noob", 0, packets::item_action::EQUIP));
        assert!(
            world.players.get("noob").unwrap().equipment.is_empty(),
            "requirement blocks equipping"
        );
        // grant the level and it works
        world.players.get_mut("noob").unwrap().skills.add_xp(
            rs2009_protocol::packets::skill_id::MINING,
            50_000.0,
            1.0,
        );
        assert!(world.item_action("noob", 0, packets::item_action::EQUIP));
        assert_eq!(
            world
                .item_defs
                .strength_bonus(&world.players.get("noob").unwrap().equipment),
            29
        );
    }

    #[test]
    fn drop_item_spawns_ground_item_at_player_tile() {
        let mut world = test_world();
        world.login_player("litterbug", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("litterbug", tx);
        let bones = {
            let player = world.players.get_mut("litterbug").unwrap();
            player.inventory.clear();
            player
                .inventory
                .push(rs2009_db::saves::ItemStack { id: 526, amount: 1 });
            player.position
        };
        assert!(world.item_action("litterbug", 0, packets::item_action::DROP));
        assert!(world
            .ground_items
            .iter()
            .any(|i| i.item_id == 526 && i.position == bones));
        assert!(world.players.get("litterbug").unwrap().inventory.is_empty());
        let mut saw_spawn = false;
        while let Ok(frame) = rx.try_recv() {
            if frame[0] == packets::OPCODE_GROUND_ITEM_SPAWN {
                saw_spawn = true;
            }
        }
        assert!(saw_spawn, "dropping broadcasts a ground item spawn");
    }

    #[test]
    fn chopping_yields_logs_xp_depletes_and_regrows() {
        let mut world = test_world();
        world.login_player("woodcutter", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("woodcutter", tx);
        // the tutorial tree next to the spawn; the starter pack has an axe
        let tree_tile = world
            .objects
            .iter()
            .find(|o| o.obj_id == crate::skilling::OBJECT_TREE && o.ready())
            .expect("a ready tree exists")
            .position;
        // stand adjacent and start chopping
        world.players.get_mut("woodcutter").unwrap().position = Position {
            x: tree_tile.x,
            y: tree_tile.y + 1,
            plane: 0,
        };
        assert!(world.object_action("woodcutter", tree_tile.x, tree_tile.y));
        // run ticks until the tree depletes (~65% per roll, 4-tick rolls)
        let mut logs = false;
        for _ in 0..600 {
            world.step_tick();
            if world
                .players
                .get("woodcutter")
                .unwrap()
                .inventory
                .iter()
                .any(|s| s.id == 1511)
            {
                logs = true;
                break;
            }
        }
        assert!(logs, "chopping eventually yields logs");
        let player = world.players.get("woodcutter").unwrap();
        assert!(player.skills.xp[skill_id::WOODCUTTING] > 0);
        // the tree is depleted and a stump frame went out
        let tree_now = world
            .objects
            .iter()
            .find(|o| o.position == tree_tile)
            .unwrap();
        assert!(!tree_now.ready(), "the tree is a stump after a success");
        let mut saw_update = false;
        while let Ok(frame) = rx.try_recv() {
            if frame[0] == packets::OPCODE_OBJECT_UPDATE {
                saw_update = true;
            }
        }
        assert!(saw_update, "depletion broadcasts an object update");
        // and it regrows
        for _ in 0..20 {
            world.step_tick();
        }
        let tree_then = world
            .objects
            .iter()
            .find(|o| o.position == tree_tile)
            .unwrap();
        assert!(tree_then.ready(), "the tree regrows after its respawn");
    }

    #[test]
    fn skilling_gates_tool_and_level() {
        let mut world = test_world();
        world.login_player("barehands", "pw").unwrap();
        let tree_tile = world
            .objects
            .iter()
            .find(|o| o.obj_id == crate::skilling::OBJECT_TREE)
            .unwrap()
            .position;
        // remove the axe from the pack
        {
            let player = world.players.get_mut("barehands").unwrap();
            player
                .inventory
                .retain(|s| s.id != crate::skilling::TOOL_AXE);
        }
        assert!(world.object_action("barehands", tree_tile.x, tree_tile.y));
        assert!(
            world
                .players
                .get("barehands")
                .unwrap()
                .skill_action
                .is_none(),
            "no axe: the action never starts"
        );
        // oak requires level 15 woodcutting
        let oak_tile = world
            .objects
            .iter()
            .find(|o| o.obj_id == crate::skilling::OBJECT_OAK)
            .unwrap()
            .position;
        assert!(world.object_action("barehands", oak_tile.x, oak_tile.y));
        assert!(
            world
                .players
                .get("barehands")
                .unwrap()
                .skill_action
                .is_none(),
            "low level: the action never starts"
        );
    }

    #[test]
    fn fishing_repeats_until_pack_full() {
        let mut world = test_world();
        world.login_player("fisher", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("fisher", tx);
        let spot = world
            .objects
            .iter()
            .find(|o| o.obj_id == crate::skilling::OBJECT_FISHING_SPOT)
            .unwrap()
            .position;
        world.players.get_mut("fisher").unwrap().position = Position {
            x: spot.x - 1,
            y: spot.y,
            plane: 0,
        };
        assert!(world.object_action("fisher", spot.x, spot.y));
        // shrimp pile up; the spot never depletes
        let mut shrimps = 0;
        for _ in 0..2000 {
            world.step_tick();
            shrimps = world
                .players
                .get("fisher")
                .unwrap()
                .inventory
                .iter()
                .filter(|s| s.id == 317)
                .count();
            if shrimps >= 2 {
                break;
            }
        }
        assert!(shrimps >= 2, "multiple catches without depleting the spot");
        assert!(
            world
                .objects
                .iter()
                .find(|o| o.obj_id == crate::skilling::OBJECT_FISHING_SPOT)
                .unwrap()
                .ready(),
            "fishing spots never deplete"
        );
        // a full pack ends the action
        {
            let player = world.players.get_mut("fisher").unwrap();
            while player.add_item(526, 1) {}
        }
        for _ in 0..40 {
            world.step_tick();
        }
        assert!(
            world.players.get("fisher").unwrap().skill_action.is_none(),
            "a full pack stops fishing"
        );
    }

    #[test]
    fn walking_cancels_skilling() {
        let mut world = test_world();
        world.login_player("wanderer", "pw").unwrap();
        let tree_tile = world
            .objects
            .iter()
            .find(|o| o.obj_id == crate::skilling::OBJECT_TREE)
            .unwrap()
            .position;
        assert!(world.object_action("wanderer", tree_tile.x, tree_tile.y));
        assert!(world
            .players
            .get("wanderer")
            .unwrap()
            .skill_action
            .is_some());
        assert!(world.set_walk_target("wanderer", 3222, 3218, false));
        assert!(
            world
                .players
                .get("wanderer")
                .unwrap()
                .skill_action
                .is_none(),
            "walking cancels the skilling action"
        );
    }

    #[test]
    fn romeo_and_juliet_full_chain() {
        let mut world = test_world();
        world.login_player("rj", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("rj", tx);
        // move the player next to Romeo
        world.players.get_mut("rj").unwrap().position = p(3221, 3223);
        let romeo = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 639)
            .map(|n| n.index)
            .expect("romeo spawned");
        let juliet = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 637)
            .map(|n| n.index)
            .expect("juliet spawned");
        let lawrence = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 640)
            .map(|n| n.index)
            .expect("lawrence spawned");

        // stage 0: Romeo intro -> choice 0 -> choice 0 (Accept)
        assert!(world.talk_to("rj", romeo));
        let stage = |w: &WorldState| {
            w.players
                .get("rj")
                .unwrap()
                .quests
                .get(&crate::quests::quest_id::ROMEO_AND_JULIET)
                .copied()
                .unwrap_or(0)
        };
        world.dialogue_choice("rj", 0); // "Yes, I've seen her."
        world.dialogue_choice("rj", 0); // "I'll find her." = Accept
        assert_eq!(stage(&world), 1, "Romeo accepts -> stage 1");

        // stage 1: Juliet: three choice-0s lead to Advance(2)
        world.players.get_mut("rj").unwrap().position = p(3211, 3229);
        assert!(world.talk_to("rj", juliet));
        world.dialogue_choice("rj", 0); // Romeo still loves you
        world.dialogue_choice("rj", 0); // I'll speak with them
        world.dialogue_choice("rj", 0); // Farewell -> Advance(2)
        assert_eq!(stage(&world), 2, "Juliet's talk advances to stage 2");

        // stage 2: Father Lawrence hands the potion -> Advance(3)
        world.players.get_mut("rj").unwrap().position = p(3231, 3245);
        assert!(world.talk_to("rj", lawrence));
        world.dialogue_choice("rj", 0); // Can you help them?
        world.dialogue_choice("rj", 0); // I'll take it to her -> Advance(3)
        assert_eq!(stage(&world), 3);

        // stage 3: Juliet drinks -> Advance(4)
        world.players.get_mut("rj").unwrap().position = p(3211, 3229);
        assert!(world.talk_to("rj", juliet));
        world.dialogue_choice("rj", 0); // Drink it, then
        world.dialogue_choice("rj", 0); // Sleep well
        world.dialogue_choice("rj", 0); // Zzz -> Advance(4)
        assert_eq!(stage(&world), 4);

        // stage 4: Romeo completes the quest (5 QP)
        world.players.get_mut("rj").unwrap().position = p(3221, 3223);
        assert!(world.talk_to("rj", romeo));
        world.dialogue_choice("rj", 0); // She drank it
        world.dialogue_choice("rj", 0); // Congratulations -> Complete
        assert_eq!(stage(&world), 100, "quest complete");
        assert_eq!(
            world.players.get("rj").unwrap().quest_points,
            5,
            "Romeo & Juliet grants 5 quest points"
        );
    }

    /// Maxes out a test hero for the boss fights: combat levels to 99 and
    /// the rune scimitar equipped (Elvarg's dragonfire demands it).
    fn max_out_hero(world: &mut WorldState, name: &str) {
        for skill in [
            packets::skill_id::ATTACK,
            packets::skill_id::STRENGTH,
            packets::skill_id::DEFENCE,
            packets::skill_id::HITPOINTS,
        ] {
            world.add_player_xp(name, skill, 3_000_000.0);
        }
        let slot = world
            .players
            .get(name)
            .unwrap()
            .inventory
            .iter()
            .position(|s| s.id == 1333)
            .map(|s| s as u8);
        let slot = match slot {
            Some(s) => s,
            None => {
                world.players.get_mut(name).unwrap().add_item(1333, 1);
                (world.players.get(name).unwrap().inventory.len() - 1) as u8
            }
        };
        world.item_action(name, slot, packets::item_action::EQUIP);
        let p = world.players.get_mut(name).unwrap();
        p.current_hp = p.max_hp();
    }

    /// Helper: find an NPC's index by id.
    fn npc_index(world: &WorldState, npc_id: u16) -> Option<u16> {
        world
            .npcs
            .iter()
            .find(|n| n.npc_id == npc_id && n.alive())
            .map(|n| n.index)
    }

    /// Helper: teleport the player next to an NPC and open its dialogue.
    fn talk_at(world: &mut WorldState, name: &str, npc_id: u16) -> bool {
        let Some(idx) = npc_index(world, npc_id) else {
            return false;
        };
        let pos = world
            .npcs
            .iter()
            .find(|n| n.index == idx)
            .map(|n| n.position)
            .unwrap();
        world.players.get_mut(name).unwrap().position = pos;
        world.talk_to(name, idx)
    }

    #[test]
    fn quest_gates_block_and_admit() {
        let mut world = test_world();
        world.login_player("gate", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("gate", tx);
        // 0 QP: Sir Amik refuses Black Knights' Fortress
        assert!(talk_at(&mut world, "gate", 608));
        world.dialogue_choice("gate", 0); // What kind of weapon?
        world.dialogue_choice("gate", 0); // I'll do it (Accept) — blocked
        assert_eq!(
            world
                .players
                .get("gate")
                .unwrap()
                .quests
                .get(&crate::quests::quest_id::BLACK_KNIGHTS_FORTRESS)
                .copied()
                .unwrap_or(0),
            0,
            "12 QP gate holds at 0 QP"
        );
        // with 12 QP the same option accepts
        world.players.get_mut("gate").unwrap().quest_points = 12;
        assert!(talk_at(&mut world, "gate", 608));
        world.dialogue_choice("gate", 0);
        world.dialogue_choice("gate", 0);
        assert_eq!(
            world
                .players
                .get("gate")
                .unwrap()
                .quests
                .get(&crate::quests::quest_id::BLACK_KNIGHTS_FORTRESS)
                .copied()
                .unwrap_or(0),
            1,
            "12 QP gate admits at 12 QP"
        );
        // Oziach holds Dragon Slayer below 33 QP (the Champions' Guild)
        world.players.get_mut("gate").unwrap().quest_points = 32;
        assert!(talk_at(&mut world, "gate", 747));
        world.dialogue_choice("gate", 0); // I am ready for the test
        world.dialogue_choice("gate", 0); // I'll slay the dragon (Accept) — blocked
        assert!(world
            .players
            .get("gate")
            .unwrap()
            .quests
            .get(&crate::quests::quest_id::DRAGON_SLAYER)
            .is_none());
        // The Knight's Sword needs 10 Mining (the blurite)
        assert!(talk_at(&mut world, "gate", 606));
        world.dialogue_choice("gate", 0);
        world.dialogue_choice("gate", 0);
        assert!(world
            .players
            .get("gate")
            .unwrap()
            .quests
            .get(&crate::quests::quest_id::THE_KNIGHTS_SWORD)
            .is_none());
    }

    #[test]
    fn advance_consumes_the_real_items() {
        let mut world = test_world();
        world.login_player("witch", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("witch", tx);
        // accept BKF with the gate satisfied
        world.players.get_mut("witch").unwrap().quest_points = 12;
        assert!(talk_at(&mut world, "witch", 608));
        world.dialogue_choice("witch", 0);
        world.dialogue_choice("witch", 0); // accept
                                           // the witch's sabotage needs a cabbage
        assert!(talk_at(&mut world, "witch", 611));
        world.dialogue_choice("witch", 0); // drop a cabbage — none in pack
        assert_eq!(
            world
                .players
                .get("witch")
                .unwrap()
                .quests
                .get(&crate::quests::quest_id::BLACK_KNIGHTS_FORTRESS)
                .copied()
                .unwrap_or(0),
            1,
            "no cabbage, no sabotage"
        );
        // with the cabbage the sabotage advances and consumes it
        world
            .players
            .get_mut("witch")
            .unwrap()
            .add_item(ITEM_CABBAGE, 1);
        assert!(talk_at(&mut world, "witch", 611));
        world.dialogue_choice("witch", 0);
        let player = world.players.get("witch").unwrap();
        assert_eq!(
            player
                .quests
                .get(&crate::quests::quest_id::BLACK_KNIGHTS_FORTRESS),
            Some(&2)
        );
        assert_eq!(player.count_item(ITEM_CABBAGE), 0, "the cabbage is used");
    }

    #[test]
    fn dragon_slayer_full_chain_e2e() {
        let mut world = test_world();
        world.login_player("dragonslayer", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("dragonslayer", tx);
        let q = crate::quests::quest_id::DRAGON_SLAYER;
        let stage = |w: &WorldState| {
            w.players
                .get("dragonslayer")
                .unwrap()
                .quests
                .get(&q)
                .copied()
                .unwrap_or(0)
        };
        // enough QP for the Champions' Guild
        world.players.get_mut("dragonslayer").unwrap().quest_points = 33;
        // Oziach accepts
        assert!(talk_at(&mut world, "dragonslayer", 747));
        world.dialogue_choice("dragonslayer", 0); // I am ready
        world.dialogue_choice("dragonslayer", 0); // I'll slay the dragon
        assert_eq!(stage(&world), 1);
        // the Duke hands the anti-dragon shield
        assert!(talk_at(&mut world, "dragonslayer", 741));
        world.dialogue_choice("dragonslayer", 0); // Thank you, Duke
        assert_eq!(stage(&world), 2);
        assert_eq!(
            world
                .players
                .get("dragonslayer")
                .unwrap()
                .count_item(ITEM_ANTI_DRAGON_SHIELD),
            1
        );
        // the Oracle's riddle items gate the map door
        assert!(talk_at(&mut world, "dragonslayer", 746));
        world.dialogue_choice("dragonslayer", 0); // Here they are — missing
        assert_eq!(stage(&world), 2, "riddle items gate the door");
        {
            let p = world.players.get_mut("dragonslayer").unwrap();
            p.add_item(ITEM_UNFIRED_BOWL, 1);
            p.add_item(ITEM_MIND_BOMB, 1);
            p.add_item(ITEM_LOBSTER_POT, 1);
            p.add_item(ITEM_SILK, 1);
        }
        assert!(talk_at(&mut world, "dragonslayer", 746));
        world.dialogue_choice("dragonslayer", 0);
        assert_eq!(stage(&world), 3, "the Oracle's map part is granted");
        assert_eq!(
            world.players.get("dragonslayer").unwrap().count_item(1536),
            1
        );
        // Melzar the Mad drops the second map part (kill hook); a hero
        // strong enough to survive the quest bosses
        max_out_hero(&mut world, "dragonslayer");
        let melzar = npc_index(&world, 753).expect("Melzar spawned");
        {
            let pos = world
                .npcs
                .iter()
                .find(|n| n.index == melzar)
                .unwrap()
                .position;
            world.players.get_mut("dragonslayer").unwrap().position = pos;
        }
        {
            let p = world.players.get_mut("dragonslayer").unwrap();
            p.current_hp = p.max_hp();
        }
        assert!(world.attack_npc("dragonslayer", melzar));
        for _ in 0..2000 {
            world.step_tick();
            if stage(&world) >= 4 {
                break;
            }
        }
        assert_eq!(stage(&world), 4, "Melzar's death advances the journal");
        assert_eq!(
            world.players.get("dragonslayer").unwrap().count_item(1535),
            1
        );
        // Wormbrain sells the third piece for 10,000 coins
        assert!(talk_at(&mut world, "dragonslayer", 745));
        world.dialogue_choice("dragonslayer", 0); // Here's 10,000 coins — none
        assert_eq!(stage(&world), 4, "no fee, no map");
        world
            .players
            .get_mut("dragonslayer")
            .unwrap()
            .add_item(995, 10_000);
        assert!(talk_at(&mut world, "dragonslayer", 745));
        world.dialogue_choice("dragonslayer", 0);
        assert_eq!(stage(&world), 5);
        assert_eq!(
            world.players.get("dragonslayer").unwrap().count_item(1537),
            1
        );
        // Klarense needs the ship supplies + the three map parts
        assert!(talk_at(&mut world, "dragonslayer", 744));
        world.dialogue_choice("dragonslayer", 0); // Here's everything — missing
        assert_eq!(stage(&world), 5, "supplies gate the ship");
        {
            let p = world.players.get_mut("dragonslayer").unwrap();
            p.add_item(995, 2000);
            p.add_item(ITEM_PLANK, 3);
            p.add_item(ITEM_STEEL_NAILS, 90);
        }
        assert!(talk_at(&mut world, "dragonslayer", 744));
        world.dialogue_choice("dragonslayer", 0);
        assert_eq!(stage(&world), 6);
        // set sail: the teleport lands on Crandor
        assert!(talk_at(&mut world, "dragonslayer", 744));
        world.dialogue_choice("dragonslayer", 0); // Set sail for Crandor!
        assert_eq!(stage(&world), 7);
        let pos = world.players.get("dragonslayer").unwrap().position;
        assert_eq!((pos.x, pos.y), (2855, 3275), "sailing lands on Crandor");
        // Elvarg refuses combat without the anti-dragon shield equipped
        let elvarg = npc_index(&world, 742).expect("Elvarg spawned");
        {
            let p = world.players.get_mut("dragonslayer").unwrap();
            p.current_hp = p.max_hp();
        }
        assert!(world.attack_npc("dragonslayer", elvarg));
        assert!(
            world
                .players
                .get("dragonslayer")
                .unwrap()
                .combat_target
                .is_none(),
            "dragonfire gate holds without the shield"
        );
        // equip the shield and slay her
        {
            let p = world.players.get_mut("dragonslayer").unwrap();
            let slot = p
                .inventory
                .iter()
                .position(|s| s.id == ITEM_ANTI_DRAGON_SHIELD)
                .expect("shield carried") as u8;
            drop(p);
            assert!(world.item_action("dragonslayer", slot, packets::item_action::EQUIP));
        }
        {
            let pos = world
                .npcs
                .iter()
                .find(|n| n.index == elvarg)
                .unwrap()
                .position;
            world.players.get_mut("dragonslayer").unwrap().position = pos;
        }
        assert!(world.attack_npc("dragonslayer", elvarg));
        for _ in 0..2000 {
            world.step_tick();
            if stage(&world) >= 8 {
                break;
            }
        }
        assert_eq!(stage(&world), 8, "Elvarg falls");
        // the ship ride home lands on the Port Sarim docks
        let pos = world.players.get("dragonslayer").unwrap().position;
        assert_eq!(
            (pos.x, pos.y),
            (3033, 3214),
            "Elvarg's death sails you home"
        );
        // Oziach completes the quest: 2 QP + 18650 Str + 18650 Def
        assert!(talk_at(&mut world, "dragonslayer", 747));
        world.dialogue_choice("dragonslayer", 0); // Elvarg is slain
        let p = world.players.get("dragonslayer").unwrap();
        assert_eq!(p.quests.get(&q), Some(&100));
        assert_eq!(p.quest_points, 35, "33 start + 2 from the quest");
        assert!(p.skills.xp[packets::skill_id::STRENGTH] >= 18650);
        assert!(p.skills.xp[packets::skill_id::DEFENCE] >= 18650);
    }

    #[test]
    fn vampire_and_demon_slayer_chains() {
        let mut world = test_world();
        world.login_player("hunter", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("hunter", tx);
        // Vampire Slayer: Morgan -> Harlow (beer -> stake) -> Count Draynor
        assert!(talk_at(&mut world, "hunter", 755));
        world.dialogue_choice("hunter", 0); // What can I do?
        world.dialogue_choice("hunter", 0); // I'll find him (Accept)
        assert!(talk_at(&mut world, "hunter", 756));
        world.dialogue_choice("hunter", 0); // Here's a beer — none yet
        {
            let q = crate::quests::quest_id::VAMPIRE_SLAYER;
            assert_eq!(
                world.players.get("hunter").unwrap().quests.get(&q),
                Some(&1),
                "no beer, no stake"
            );
        }
        world
            .players
            .get_mut("hunter")
            .unwrap()
            .add_item(ITEM_BEER, 1);
        assert!(talk_at(&mut world, "hunter", 756));
        world.dialogue_choice("hunter", 0);
        {
            let p = world.players.get("hunter").unwrap();
            let q = crate::quests::quest_id::VAMPIRE_SLAYER;
            assert_eq!(p.quests.get(&q), Some(&2));
            assert_eq!(p.count_item(ITEM_STAKE), 1, "Harlow hands the stake");
            assert_eq!(p.count_item(ITEM_BEER), 0, "the beer is drunk");
        }
        // Count Draynor refuses combat without the stake; the hunter is
        // strong enough to face the vampire
        max_out_hero(&mut world, "hunter");
        let draynor = npc_index(&world, 757).expect("Count Draynor spawned");
        {
            let p = world.players.get_mut("hunter").unwrap();
            let slot = p
                .inventory
                .iter()
                .position(|s| s.id == ITEM_STAKE)
                .expect("stake carried") as u8;
            drop(p);
            world.drop_item("hunter", slot);
        }
        {
            let p = world.players.get_mut("hunter").unwrap();
            p.current_hp = p.max_hp();
        }
        assert!(world.attack_npc("hunter", draynor));
        assert!(
            world.players.get("hunter").unwrap().combat_target.is_none(),
            "the vampire needs the stake"
        );
        world
            .players
            .get_mut("hunter")
            .unwrap()
            .add_item(ITEM_STAKE, 1);
        {
            let pos = world
                .npcs
                .iter()
                .find(|n| n.index == draynor)
                .unwrap()
                .position;
            world.players.get_mut("hunter").unwrap().position = pos;
        }
        assert!(world.attack_npc("hunter", draynor));
        for _ in 0..2000 {
            world.step_tick();
            if world
                .players
                .get("hunter")
                .unwrap()
                .quests
                .get(&crate::quests::quest_id::VAMPIRE_SLAYER)
                .copied()
                .unwrap_or(0)
                >= 3
            {
                break;
            }
        }
        {
            let q = crate::quests::quest_id::VAMPIRE_SLAYER;
            assert_eq!(
                world.players.get("hunter").unwrap().quests.get(&q),
                Some(&3),
                "the Count is destroyed"
            );
        }
        // Morgan completes: 3 QP + 4825 Attack XP
        assert!(talk_at(&mut world, "hunter", 755));
        world.dialogue_choice("hunter", 0);
        let p = world.players.get("hunter").unwrap();
        let q = crate::quests::quest_id::VAMPIRE_SLAYER;
        assert_eq!(p.quests.get(&q), Some(&100));
        assert_eq!(p.quest_points, 3);
        assert!(p.skills.xp[packets::skill_id::ATTACK] >= 4825);

        // Demon Slayer: Aris -> Traiborn (25 bones) -> Rovin -> Prysin
        // (Silverlight) -> Delrith
        let ds = crate::quests::quest_id::DEMON_SLAYER;
        assert!(talk_at(&mut world, "hunter", 882));
        world.dialogue_choice("hunter", 0); // How can he be stopped?
        world.dialogue_choice("hunter", 0); // I'll find the keys (Accept)
        assert!(talk_at(&mut world, "hunter", 881));
        world.dialogue_choice("hunter", 0); // Here are 25 bones — none
        assert_eq!(
            world.players.get("hunter").unwrap().quests.get(&ds),
            Some(&1),
            "Traiborn keeps the key without his bones"
        );
        world.players.get_mut("hunter").unwrap().add_item(526, 25);
        assert!(talk_at(&mut world, "hunter", 881));
        world.dialogue_choice("hunter", 0);
        assert_eq!(
            world.players.get("hunter").unwrap().quests.get(&ds),
            Some(&2)
        );
        assert!(talk_at(&mut world, "hunter", 884));
        world.dialogue_choice("hunter", 0); // Captain Rovin's key
        assert_eq!(
            world.players.get("hunter").unwrap().quests.get(&ds),
            Some(&3)
        );
        assert!(talk_at(&mut world, "hunter", 883));
        world.dialogue_choice("hunter", 0); // Silverlight assembled
        {
            let p = world.players.get("hunter").unwrap();
            assert_eq!(p.quests.get(&ds), Some(&4));
            assert_eq!(p.count_item(ITEM_SILVERLIGHT), 1);
        }
        // Delrith is immune without Silverlight; drop it and try
        {
            let p = world.players.get_mut("hunter").unwrap();
            let slot = p
                .inventory
                .iter()
                .position(|s| s.id == ITEM_SILVERLIGHT)
                .expect("silverlight") as u8;
            drop(p);
            world.drop_item("hunter", slot);
        }
        let delrith = npc_index(&world, 879).expect("Delrith spawned");
        assert!(world.attack_npc("hunter", delrith));
        assert!(
            world.players.get("hunter").unwrap().combat_target.is_none(),
            "Delrith is immune without Silverlight"
        );
        max_out_hero(&mut world, "hunter");
        // with Silverlight carried, he falls and Aris completes
        world
            .players
            .get_mut("hunter")
            .unwrap()
            .add_item(ITEM_SILVERLIGHT, 1);
        {
            let pos = world
                .npcs
                .iter()
                .find(|n| n.index == delrith)
                .unwrap()
                .position;
            let p = world.players.get_mut("hunter").unwrap();
            p.position = pos;
            p.current_hp = p.max_hp();
        }
        assert!(world.attack_npc("hunter", delrith));
        for _ in 0..2000 {
            world.step_tick();
            if world
                .players
                .get("hunter")
                .unwrap()
                .quests
                .get(&ds)
                .copied()
                .unwrap_or(0)
                >= 5
            {
                break;
            }
        }
        assert_eq!(
            world.players.get("hunter").unwrap().quests.get(&ds),
            Some(&5)
        );
        assert!(talk_at(&mut world, "hunter", 882));
        world.dialogue_choice("hunter", 0); // The stars don't lie (Complete)
        let p = world.players.get("hunter").unwrap();
        assert_eq!(p.quests.get(&ds), Some(&100));
        assert_eq!(p.quest_points, 6, "3 + 3");
    }

    /// Slots a lamp and rubs it, returning its inventory slot.
    fn rub_lamp(world: &mut WorldState, username: &str, item: u16) -> u8 {
        world.players.get_mut(username).unwrap().add_item(item, 1);
        let slot = world
            .players
            .get(username)
            .unwrap()
            .inventory
            .iter()
            .position(|s| s.id == item)
            .expect("lamp in the pack") as u8;
        assert!(world.item_action(username, slot, packets::item_action::RUB));
        slot
    }

    #[test]
    fn lamp_skill_picker_awards_the_exact_upstream_xp() {
        let mut world = test_world();
        world.props.default_xp_rate = 1.0;
        world.login_player("lampy", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("lampy", tx);
        // 4447 = the 10,000 XP antique lamp (level 30 gate)
        world.add_player_xp("lampy", packets::skill_id::ATTACK, 13_034_431.0);
        let slot = rub_lamp(&mut world, "lampy", 4447);
        // first menu: the skill groups; group 0 is Combat
        assert_eq!(
            world.players.get("lampy").unwrap().pending_lamp,
            Some((slot, None))
        );
        world.dialogue_choice("lampy", 0);
        assert_eq!(
            world.players.get("lampy").unwrap().pending_lamp,
            Some((slot, Some(0)))
        );
        // second menu: Attack is the first Combat skill
        let before = world.players.get("lampy").unwrap().skills.xp[packets::skill_id::ATTACK];
        world.dialogue_choice("lampy", 0);
        let p = world.players.get("lampy").unwrap();
        assert_eq!(
            p.skills.xp[packets::skill_id::ATTACK] - before,
            10_000,
            "the 4447 lamp awards exactly its 10,000 XP"
        );
        assert_eq!(p.count_item(4447), 0, "the lamp is spent");
        assert!(p.pending_lamp.is_none(), "the picker is done");
    }

    #[test]
    fn lamp_level_gate_keeps_the_lamp() {
        let mut world = test_world();
        world.props.default_xp_rate = 1.0;
        world.login_player("lampy", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("lampy", tx);
        // 13227 = the 10,000 XP mysterious lamp, needs level 30
        let slot = rub_lamp(&mut world, "lampy", 13227);
        world.dialogue_choice("lampy", 0); // Combat
        world.dialogue_choice("lampy", 0); // Attack (level 1)
        let p = world.players.get("lampy").unwrap();
        assert_eq!(p.skills.xp[packets::skill_id::ATTACK], 0, "no XP");
        assert_eq!(p.count_item(13227), 1, "the lamp is not spent");
        assert!(p.pending_lamp.is_none());
        let _ = slot;
    }

    #[test]
    fn genie_lamp_awards_ten_xp_per_level() {
        let mut world = test_world();
        world.props.default_xp_rate = 1.0;
        world.login_player("lampy", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("lampy", tx);
        // Hitpoints starts at level 10: 10 XP per level = 100 XP
        rub_lamp(&mut world, "lampy", crate::lamps::GENIE_LAMP);
        world.dialogue_choice("lampy", 0); // Combat
        world.dialogue_choice("lampy", 3); // Hitpoints
        let p = world.players.get("lampy").unwrap();
        assert_eq!(p.skills.xp[packets::skill_id::HITPOINTS], 1154 + 100);
        assert_eq!(p.count_item(crate::lamps::GENIE_LAMP), 0);
    }

    /// Slots a jewellery piece and rubs it, returning its inventory slot.
    fn rub_jewellery(world: &mut WorldState, username: &str, item: u16) -> u8 {
        world.players.get_mut(username).unwrap().add_item(item, 1);
        let slot = world
            .players
            .get(username)
            .unwrap()
            .inventory
            .iter()
            .position(|s| s.id == item)
            .expect("jewellery in the pack") as u8;
        assert!(world.item_action(username, slot, packets::item_action::RUB));
        slot
    }

    #[test]
    fn games_necklace_menu_teleports_and_drains_a_charge() {
        let mut world = test_world();
        world.login_player("ruby", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("ruby", tx);
        // 3853 = games necklace(8); the menu is family index 4
        let slot = rub_jewellery(&mut world, "ruby", 3853);
        assert_eq!(
            world.players.get("ruby").unwrap().pending_jewellery,
            Some((slot, 4))
        );
        world.dialogue_choice("ruby", 0); // Burthorpe Games Room
        let p = world.players.get("ruby").unwrap();
        assert_eq!(
            (p.position.x, p.position.y, p.position.plane),
            (2899, 3563, 0)
        );
        assert!(p.pending_jewellery.is_none());
        assert_eq!(p.inventory[slot as usize].id, 3855, "one charge drained");
        // the remaining charges walk the id down; the 8th rub removes it
        for _ in 0..7 {
            assert!(world.item_action("ruby", slot, packets::item_action::RUB));
            world.dialogue_choice("ruby", 0);
        }
        let p = world.players.get("ruby").unwrap();
        assert!(
            p.inventory.iter().all(|s| !(3853..=3867).contains(&s.id)),
            "the last charge crumbles to dust"
        );
    }

    #[test]
    fn games_necklace_corporeal_beast_sits_on_plane_two() {
        let mut world = test_world();
        world.login_player("ruby", "pw").unwrap();
        rub_jewellery(&mut world, "ruby", 3853);
        world.dialogue_choice("ruby", 4); // Corporeal Beast
        let p = world.players.get("ruby").unwrap();
        assert_eq!(
            (p.position.x, p.position.y, p.position.plane),
            (2885, 4372, 2)
        );
    }

    #[test]
    fn jewellery_nowhere_option_keeps_the_item() {
        let mut world = test_world();
        world.login_player("ruby", "pw").unwrap();
        // 2552 = ring of dueling(8); option 3 is "Nowhere."
        let slot = rub_jewellery(&mut world, "ruby", 2552);
        let before = world.players.get("ruby").unwrap().position;
        world.dialogue_choice("ruby", 3);
        let p = world.players.get("ruby").unwrap();
        assert_eq!(p.position, before, "Nowhere does not teleport");
        assert_eq!(p.inventory[slot as usize].id, 2552, "and drains no charge");
    }

    #[test]
    fn digsite_pendant_rubs_straight_to_the_digsite() {
        let mut world = test_world();
        world.login_player("ruby", "pw").unwrap();
        // 11194 = digsite pendant(5): no menu, teleports off the rub
        let slot = rub_jewellery(&mut world, "ruby", 11194);
        let p = world.players.get("ruby").unwrap();
        assert!(p.pending_jewellery.is_none(), "no menu is opened");
        assert_eq!(
            (p.position.x, p.position.y, p.position.plane),
            (3342, 3445, 0)
        );
        assert_eq!(p.inventory[slot as usize].id, 11193, "one charge drained");
    }

    #[test]
    fn amulet_of_glory_last_charge_does_not_crumble() {
        let mut world = test_world();
        world.login_player("ruby", "pw").unwrap();
        // 1704 = the uncharged amulet of glory: unlike the crumbling pieces
        // it teleports and stays in the pack (upstream is not crumble)
        let slot = rub_jewellery(&mut world, "ruby", 1704);
        world.dialogue_choice("ruby", 0); // Edgeville
        let p = world.players.get("ruby").unwrap();
        assert_eq!((p.position.x, p.position.y), (3087, 3495));
        assert_eq!(p.inventory[slot as usize].id, 1704, "the glory is kept");
    }

    #[test]
    fn ring_of_slaying_last_charge_leaves_the_enchanted_gem() {
        let mut world = test_world();
        world.login_player("ruby", "pw").unwrap();
        // 13288 = ring of slaying(1), the last charge
        let slot = rub_jewellery(&mut world, "ruby", 13288);
        world.dialogue_choice("ruby", 0); // Sumona in Pollnivneach
        let p = world.players.get("ruby").unwrap();
        assert_eq!((p.position.x, p.position.y), (3361, 2994));
        assert_eq!(
            p.inventory[slot as usize].id,
            crate::jewellery::ENCHANTED_GEM,
            "the ring reverts to its enchanted gem"
        );
    }

    #[test]
    fn runecrafting_ruin_altar_portal_flow() {
        use crate::runecrafting::{self, ITEM_RUNE_ESSENCE};
        let mut world = test_world();
        world.login_player("runey", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("runey", tx);
        {
            let p = world.players.get_mut("runey").unwrap();
            p.add_item(1438, 1); // air talisman
            p.add_item(ITEM_RUNE_ESSENCE, 4);
        }
        // without a talisman the ruins refuse entry
        {
            let p = world.players.get_mut("runey").unwrap();
            remove_items(p, 1438, 1);
        }
        assert!(world.object_action("runey", 2984, 3291));
        assert_eq!(
            world.players.get("runey").unwrap().position,
            rs2009_db::saves::Position {
                x: 3222,
                y: 3218,
                plane: 0
            },
            "no talisman: no teleport"
        );
        // with the talisman: through the ruins to the air rift
        world.players.get_mut("runey").unwrap().add_item(1438, 1);
        assert!(world.object_action("runey", 2984, 3291));
        let pos = world.players.get("runey").unwrap().position;
        assert_eq!((pos.x, pos.y), runecrafting::F2P_ALTARS[0].interior_pos);

        // craft at the air altar: 4 essence -> 4 runes + XP at level 1
        assert!(world.object_action("runey", 2843, 4833));
        let p = world.players.get("runey").unwrap();
        assert_eq!(p.count_item(556), 29, "25 starter air runes + 4 crafted");
        assert_eq!(p.count_item(ITEM_RUNE_ESSENCE), 0, "essence spent");
        assert!(
            p.skills.xp[skill_id::RUNECRAFTING] > 0,
            "runecrafting XP paid"
        );

        // the exit portal drops back at the surface ruins
        let portal = runecrafting::F2P_ALTARS[0].portal_pos;
        assert!(world.object_action("runey", portal.0, portal.1));
        let pos = world.players.get("runey").unwrap().position;
        assert_eq!((pos.x, pos.y), runecrafting::F2P_ALTARS[0].exit_pos);

        // the talisman points at the ruins
        let slot = world
            .players
            .get("runey")
            .unwrap()
            .inventory
            .iter()
            .position(|s| s.id == 1438)
            .expect("talisman") as u8;
        assert!(world.item_action("runey", slot, packets::item_action::LOCATE));
    }

    #[test]
    fn runecrafting_essence_mine_flow() {
        use crate::runecrafting::{self, ITEM_RUNE_ESSENCE};
        let mut world = test_world();
        world.login_player("miner", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("miner", tx);
        // no pickaxe: no essence (the starter pack carries one — drop it first)
        let pick_slot = world
            .players
            .get("miner")
            .unwrap()
            .inventory
            .iter()
            .position(|s| s.id == crate::skilling::TOOL_PICKAXE)
            .expect("starter pickaxe") as u8;
        let _ = world.item_action("miner", pick_slot, packets::item_action::DROP);
        assert!(world.object_action("miner", 2891, 4847));
        assert_eq!(
            world
                .players
                .get("miner")
                .unwrap()
                .count_item(ITEM_RUNE_ESSENCE),
            0
        );
        // with a pickaxe: essence chunks (and no mining XP, as in 2009)
        world
            .players
            .get_mut("miner")
            .unwrap()
            .add_item(crate::skilling::TOOL_PICKAXE, 1);
        assert!(world.object_action("miner", 2891, 4847));
        assert_eq!(
            world
                .players
                .get("miner")
                .unwrap()
                .count_item(ITEM_RUNE_ESSENCE),
            1
        );
        assert_eq!(
            world.players.get("miner").unwrap().skills.xp[skill_id::MINING],
            0,
            "essence mining pays no mining XP"
        );
        // the mine portal returns to Sedridor's camp
        assert!(world.object_action("miner", 2885, 4850));
        let pos = world.players.get("miner").unwrap().position;
        assert_eq!((pos.x, pos.y), runecrafting::SEDRIDOR_BASEMENT);
        // and Sedridor sends a completed Rune Mysteries player back in
        {
            let p = world.players.get_mut("miner").unwrap();
            p.quests
                .insert(crate::quests::quest_id::RUNE_MYSTERIES, 100);
        }
        assert!(talk_at(&mut world, "miner", 300));
        world.dialogue_choice("miner", 0); // "Yes — send me to the Rune Essence mine."
        let pos = world.players.get("miner").unwrap().position;
        assert!(
            runecrafting::ESSENCE_MINE_LANDINGS.contains(&(pos.x, pos.y)),
            "landed in the essence mine, got {pos:?}"
        );
    }

    #[test]
    fn cooks_assistant_gather_and_complete() {
        let mut world = test_world();
        world.login_player("cook", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("cook", tx);
        world.players.get_mut("cook").unwrap().position = p(3209, 3218);
        let cook = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 278)
            .map(|n| n.index)
            .expect("cook spawned");
        // accept: intro -> accept hands out bucket + pot
        assert!(world.talk_to("cook", cook));
        world.dialogue_choice("cook", 0); // What's wrong?
        world.dialogue_choice("cook", 0); // I'll get them
        world.dialogue_choice("cook", 0); // I'm on my way (Accept)
        let player = world.players.get("cook").unwrap();
        assert_eq!(player.quests.get(&0).copied(), Some(1));
        assert!(player.count_item(1925) >= 1, "the cook hands a bucket");
        assert!(player.count_item(1931) >= 1, "the cook hands a pot");
        // gather: egg from the pen, milk from a cow, flour from the mill
        world.players.get_mut("cook").unwrap().position = p(3226, 3226);
        assert!(world.pickup_item("cook", 3226, 3225, 1944), "egg picked up");
        let cow = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 81)
            .map(|n| n.index)
            .expect("cow spawned");
        world.players.get_mut("cook").unwrap().position = p(3240, 3229);
        assert!(world.talk_to("cook", cow), "milking needs no attack");
        assert!(world.players.get("cook").unwrap().count_item(1927) == 1);
        // wheat + hopper
        world.object_action("cook", 3215, 3236);
        world.object_action("cook", 3218, 3239);
        assert!(world.players.get("cook").unwrap().count_item(1933) == 1);
        // turn in: cook completes, 300 cooking XP + 1 QP
        world.players.get_mut("cook").unwrap().position = p(3209, 3218);
        assert!(world.talk_to("cook", cook));
        world.dialogue_choice("cook", 0); // Here you go
        let player = world.players.get("cook").unwrap();
        assert_eq!(player.quests.get(&0).copied(), Some(100));
        assert_eq!(player.quest_points, 1);
        assert!(player.skills.xp[skill_id::COOKING] >= 300);
    }

    #[test]
    fn witchs_potion_full_chain() {
        let mut world = test_world();
        world.login_player("hetty", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("hetty", tx);
        // Hetty spawns in the swamp
        let hetty = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 307)
            .map(|n| n.index)
            .expect("Hetty spawned");
        world.players.get_mut("hetty").unwrap().position = p(3238, 3157);
        assert!(world.talk_to("hetty", hetty));
        world.dialogue_choice("hetty", 0); // Yes! What's in it?
        world.dialogue_choice("hetty", 0); // I'll bring them (Accept)
        assert_eq!(
            world.players.get("hetty").unwrap().quests.get(&8).copied(),
            Some(1)
        );
        // gather the four ingredients (onions grow at the farm)
        let pl = world.players.get_mut("hetty").unwrap();
        pl.add_item(ITEM_ONION, 1);
        pl.add_item(ITEM_RATS_TAIL, 1);
        pl.add_item(ITEM_EYE_OF_NEWT, 1);
        pl.add_item(ITEM_BURNT_MEAT, 1);
        // hand them in
        world.players.get_mut("hetty").unwrap().position = p(3238, 3157);
        assert!(world.talk_to("hetty", hetty));
        world.dialogue_choice("hetty", 0); // Here they are
        let player = world.players.get("hetty").unwrap();
        assert_eq!(player.quests.get(&8).copied(), Some(100));
        assert_eq!(player.quest_points, 1);
        assert!(player.skills.xp[skill_id::MAGIC] >= 325);
    }

    #[test]
    fn goblin_diplomacy_dye_and_complete() {
        let mut world = test_world();
        world.login_player("gob", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("gob", tx);
        let wartface = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 3391)
            .map(|n| n.index)
            .expect("Wartface spawned");
        // accept from either general
        world.players.get_mut("gob").unwrap().position = p(3245, 3224);
        assert!(world.talk_to("gob", wartface));
        world.dialogue_choice("gob", 0); // What is this argument?
        world.dialogue_choice("gob", 0); // I'll sort out your armour (Accept)
        assert_eq!(
            world.players.get("gob").unwrap().quests.get(&7).copied(),
            Some(1)
        );
        // loot goblin mail, buy dyes from Aggie, dye three mails
        {
            let p = world.players.get_mut("gob").unwrap();
            p.add_item(ITEM_GOBLIN_MAIL, 3);
            p.add_item(1763, 1); // red dye
            p.add_item(1767, 1); // blue dye
            p.add_item(1769, 1); // orange dye
        }
        // dye each mail: slots shift as items are consumed, so look the
        // dye up fresh every time
        for dye in [1763u16, 1767, 1769] {
            let slot = world
                .players
                .get("gob")
                .unwrap()
                .inventory
                .iter()
                .position(|s| s.id == dye)
                .expect("dye in pack") as u8;
            assert!(world.item_action("gob", slot, packets::item_action::DYE));
        }
        {
            let p = world.players.get("gob").unwrap();
            assert_eq!(p.count_item(9054), 1, "red goblin mail");
            assert_eq!(p.count_item(287), 1, "blue goblin mail");
            assert_eq!(p.count_item(286), 1, "orange goblin mail");
        }
        // hand in to the other general
        let bentnoze = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 3392)
            .map(|n| n.index)
            .expect("Bentnoze spawned");
        world.players.get_mut("gob").unwrap().position = p(3248, 3222);
        assert!(world.talk_to("gob", bentnoze));
        world.dialogue_choice("gob", 0); // Here, choose your colour!
        let player = world.players.get("gob").unwrap();
        assert_eq!(player.quests.get(&7).copied(), Some(100));
        assert_eq!(player.quest_points, 5);
        assert!(player.skills.xp[skill_id::CRAFTING] >= 200);
        assert_eq!(player.count_item(2357), 1, "gold bar reward");
    }

    #[test]
    fn rune_mysteries_research_relay() {
        let mut world = test_world();
        world.login_player("wiz", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("wiz", tx);
        // the Duke hands out the air talisman on accept
        let duke = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 741)
            .map(|n| n.index)
            .expect("Duke spawned");
        world.players.get_mut("wiz").unwrap().position = p(3213, 3221);
        assert!(world.talk_to("wiz", duke));
        world.dialogue_choice("wiz", 0); // What is it?
        world.dialogue_choice("wiz", 0); // I'll take it to him (Accept)
        {
            let p = world.players.get("wiz").unwrap();
            assert_eq!(p.quests.get(&5).copied(), Some(1));
            assert_eq!(p.count_item(1438), 1, "air talisman granted");
        }
        // Sedridor relays to Aubury (stage 2 grants the package)
        let sedridor = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 300)
            .map(|n| n.index)
            .expect("Sedridor spawned");
        world.players.get_mut("wiz").unwrap().position = p(3209, 3162);
        assert!(world.talk_to("wiz", sedridor));
        world.dialogue_choice("wiz", 0); // Give him the package
        world.dialogue_choice("wiz", 0); // On my way (Advance 2)
        assert_eq!(
            world.players.get("wiz").unwrap().quests.get(&5).copied(),
            Some(2)
        );
        assert_eq!(world.players.get("wiz").unwrap().count_item(290), 1);
        // Aubury sends the notes back (stage 3)
        let aubury = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 553)
            .map(|n| n.index)
            .expect("Aubury spawned");
        world.players.get_mut("wiz").unwrap().position = p(3215, 3161);
        assert!(world.talk_to("wiz", aubury));
        world.dialogue_choice("wiz", 0); // I'll take the notes (Advance 3)
        {
            let p = world.players.get("wiz").unwrap();
            assert_eq!(p.quests.get(&5).copied(), Some(3));
            assert_eq!(p.count_item(291), 1, "research notes granted");
        }
        // Sedridor completes: 1 QP, package + notes consumed
        world.players.get_mut("wiz").unwrap().position = p(3209, 3162);
        assert!(world.talk_to("wiz", sedridor));
        world.dialogue_choice("wiz", 0); // Here they are
        let p = world.players.get("wiz").unwrap();
        assert_eq!(p.quests.get(&5).copied(), Some(100));
        assert_eq!(p.quest_points, 1);
        assert_eq!(p.count_item(290), 0, "package consumed");
        assert_eq!(p.count_item(291), 0, "notes consumed");
    }

    #[test]
    fn ernest_parts_and_pirates_rum() {
        let mut world = test_world();
        world.login_player("sir", "pw").unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        world.attach_session("sir", tx);
        // Ernest's machine parts are quest ground items in the swamp
        world.players.get_mut("sir").unwrap().position = p(3238, 3163);
        assert!(world.pickup_item("sir", 3238, 3163, ITEM_RUBBER_TUBE));
        world.players.get_mut("sir").unwrap().position = p(3242, 3168);
        assert!(world.pickup_item("sir", 3242, 3168, ITEM_PRESSURE_GAUGE));
        world.players.get_mut("sir").unwrap().position = p(3219, 3171);
        assert!(world.pickup_item("sir", 3219, 3171, ITEM_OIL_CAN));
        let veronica = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 285)
            .map(|n| n.index)
            .expect("Veronica spawned");
        world.players.get_mut("sir").unwrap().position = p(3225, 3208);
        assert!(world.talk_to("sir", veronica));
        world.dialogue_choice("sir", 0); // I'll look for him
        world.dialogue_choice("sir", 0); // Consider it done (Accept)
        let oddenstein = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 286)
            .map(|n| n.index)
            .expect("Oddenstein spawned");
        world.players.get_mut("sir").unwrap().position = p(3222, 3205);
        assert!(world.talk_to("sir", oddenstein));
        world.dialogue_choice("sir", 0); // How do I fix it?
        world.dialogue_choice("sir", 1); // I have the parts (Complete)
        {
            let p = world.players.get("sir").unwrap();
            assert_eq!(p.quests.get(&9).copied(), Some(100));
            assert_eq!(p.quest_points, 4);
            // 25 starting coins + the 300-coin reward
            assert_eq!(p.count_item(995), 325, "Ernest pays 300 coins");
        }
        // Pirate's Treasure: Frank hands a spade + map, wants rum
        let frank = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 375)
            .map(|n| n.index)
            .expect("Frank spawned");
        world.players.get_mut("sir").unwrap().position = p(3253, 3226);
        assert!(world.talk_to("sir", frank));
        world.dialogue_choice("sir", 0); // Where do I get rum?
        world.dialogue_choice("sir", 0); // I'll get your rum (Accept)
        {
            let p = world.players.get("sir").unwrap();
            assert_eq!(p.count_item(952), 1, "spade granted");
            assert_eq!(p.count_item(4277), 1, "treasure map granted");
        }
        world
            .players
            .get_mut("sir")
            .unwrap()
            .add_item(ITEM_KARAMJAN_RUM, 1);
        world.players.get_mut("sir").unwrap().position = p(3253, 3226);
        assert!(world.talk_to("sir", frank));
        world.dialogue_choice("sir", 0); // Here's your bottle
        let p = world.players.get("sir").unwrap();
        assert_eq!(p.quests.get(&10).copied(), Some(100));
        assert_eq!(p.count_item(995), 775, "25 + 300 + 450 coins");
    }

    #[test]
    fn killing_a_boss_counts_it_and_sends_the_upstream_message() {
        let mut world = test_world();
        world.login_player("bosser", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        assert!(world.attach_session("bosser", tx));
        let pos = world.players.get("bosser").unwrap().position;
        // a King Black Dragon (id 50) standing on the player's tile
        world.npcs.push(LiveNpc {
            index: 60_000,
            npc_id: 50,
            spawn: pos,
            position: pos,
            wander_radius: 0,
            hp: 1, // a deterministic queued impact kills a living NPC
            respawn_at: None,
            wander_cooldown: 0,
            target: None,
            poison_severity: 0,
            poison_ticks: 0,
            poison_owner: None,
        });
        for expected in 1..=2u32 {
            {
                let npc = world.npcs.iter_mut().find(|n| n.index == 60_000).unwrap();
                npc.respawn_at = None;
                npc.hp = 1;
                npc.target = None;
            }
            {
                let player = world.players.get_mut("bosser").unwrap();
                player.position = pos;
                player.combat_target = None;
                player.combat_cooldown = 0;
            }
            assert!(world.attack_npc("bosser", 60_000));
            world.spell_hits.push(magic::PendingHit {
                caster: "bosser".into(),
                caster_uid: world.players["bosser"].uid,
                target: 60_000,
                generation: world.npc_generations.get(&60_000).copied().unwrap_or(0),
                spell: rs2009_protocol::magic::SPELLS
                    .iter()
                    .copied()
                    .find(|s| s.name == "Wind Strike")
                    .unwrap(),
                damage: 1,
                at: world.tick_count + 1,
            });
            world.step_tick();
            assert!(!world
                .npcs
                .iter()
                .find(|n| n.index == 60_000)
                .unwrap()
                .alive());
            assert_eq!(
                world.players.get("bosser").unwrap().boss_kills[0],
                expected,
                "King Black Dragon kill {expected}"
            );
            let msg =
                format!("Your King Black Dragon killcount is now: <col=ff0000>{expected}</col>.");
            let mut sent = false;
            while let Ok(frame) = rx.try_recv() {
                if frame.windows(msg.len()).any(|w| w == msg.as_bytes()) {
                    sent = true;
                }
            }
            assert!(sent, "kill message for count {expected} sent");
        }
        // other bosses keep their own counter
        assert_eq!(world.players.get("bosser").unwrap().boss_kills[14], 0);
    }

    #[test]
    fn boss_kills_survive_a_logout_and_login() {
        let mut world = test_world();
        world.login_player("persist", "pw").unwrap();
        world.players.get_mut("persist").unwrap().boss_kills[13] = 7;
        assert!(world.logout_player("persist").unwrap());
        world.login_player("persist", "pw").unwrap();
        let player = world.players.get("persist").unwrap();
        assert_eq!(player.boss_kills[13], 7, "Corporeal Beast count kept");
        assert_eq!(player.boss_kills[0], 0);
    }

    #[test]
    fn a_non_boss_kill_leaves_the_boss_counters_alone() {
        let mut world = test_world();
        world.login_player("mankiller", "pw").unwrap();
        let pos = world.players.get("mankiller").unwrap().position;
        world.npcs.push(LiveNpc {
            index: 60_001,
            npc_id: 2, // a man
            spawn: pos,
            position: pos,
            wander_radius: 0,
            hp: 1,
            respawn_at: None,
            wander_cooldown: 0,
            target: None,
            poison_severity: 0,
            poison_ticks: 0,
            poison_owner: None,
        });
        assert!(world.attack_npc("mankiller", 60_001));
        world.spell_hits.push(magic::PendingHit {
            caster: "mankiller".into(),
            caster_uid: world.players["mankiller"].uid,
            target: 60_001,
            generation: world.npc_generations.get(&60_001).copied().unwrap_or(0),
            spell: rs2009_protocol::magic::SPELLS
                .iter()
                .copied()
                .find(|s| s.name == "Wind Strike")
                .unwrap(),
            damage: 1,
            at: world.tick_count + 1,
        });
        world.step_tick();
        assert!(!world
            .npcs
            .iter()
            .find(|n| n.index == 60_001)
            .unwrap()
            .alive());
        let player = world.players.get("mankiller").unwrap();
        assert!(
            player.boss_kills.iter().all(|k| *k == 0),
            "no boss counter moved"
        );
    }

    #[test]
    fn aggie_brews_dyes_from_the_real_ingredients() {
        let mut world = test_world();
        world.login_player("dyer", "pw").unwrap();
        let (aggie, aggie_pos) = world
            .npcs
            .iter()
            .find(|n| n.npc_id == 922)
            .map(|n| (n.index, n.position))
            .expect("Aggie spawned");
        world.players.get_mut("dyer").unwrap().position = aggie_pos;
        let (coins0, berries0) = {
            let p = world.players.get_mut("dyer").unwrap();
            let coins = p.count_item(995);
            let berries = p.count_item(1951);
            p.add_item(995, 15);
            p.add_item(1951, 3);
            p.add_item(1957, 2);
            p.add_item(1793, 2);
            (coins + 15, berries + 3)
        };
        // red: menu -> "Can you make dyes for me please?" -> red recipe -> make
        assert!(world.talk_to("dyer", aggie));
        world.dialogue_choice("dyer", 3);
        world.dialogue_choice("dyer", 0);
        world.dialogue_choice("dyer", 0);
        {
            let p = world.players.get("dyer").unwrap();
            assert_eq!(p.count_item(1763), 1, "red dye");
            assert_eq!(p.count_item(1951), berries0 - 3, "3 redberries used");
            assert_eq!(p.count_item(995), coins0 - 5, "5 coins paid");
        }
        // yellow: 2 onions + 5 coins
        assert!(world.talk_to("dyer", aggie));
        world.dialogue_choice("dyer", 3);
        world.dialogue_choice("dyer", 1);
        world.dialogue_choice("dyer", 0);
        {
            let p = world.players.get("dyer").unwrap();
            assert_eq!(p.count_item(1765), 1, "yellow dye");
            assert_eq!(p.count_item(1957), 0, "2 onions used");
            assert_eq!(p.count_item(995), coins0 - 10);
        }
        // blue without 5 coins: no dye, woad leaves stay in the pack
        {
            let p = world.players.get_mut("dyer").unwrap();
            let coins = p.count_item(995);
            remove_items(p, 995, coins);
        }
        assert!(world.talk_to("dyer", aggie));
        world.dialogue_choice("dyer", 3);
        world.dialogue_choice("dyer", 2);
        world.dialogue_choice("dyer", 0);
        {
            let p = world.players.get("dyer").unwrap();
            assert_eq!(p.count_item(1767), 0, "no blue dye without coins");
            assert_eq!(p.count_item(1793), 2, "woad leaves kept");
        }
    }

    #[test]
    fn dyes_mix_and_dye_capes_and_goblin_mail() {
        let mut world = test_world();
        world.login_player("mixer", "pw").unwrap();
        {
            let p = world.players.get_mut("mixer").unwrap();
            p.inventory.clear();
            p.add_item(crate::dyes::RED, 1);
            p.add_item(crate::dyes::YELLOW, 1);
        }
        assert!(world.use_item_on_item("mixer", 0, 1));
        {
            let p = world.players.get("mixer").unwrap();
            assert_eq!(p.count_item(crate::dyes::ORANGE), 1, "red + yellow");
            assert_eq!(p.count_item(crate::dyes::RED), 0);
            assert_eq!(p.count_item(crate::dyes::YELLOW), 0);
        }
        // orange + blue does not mix: both dyes stay
        {
            let p = world.players.get_mut("mixer").unwrap();
            p.add_item(crate::dyes::BLUE, 1);
        }
        assert!(world.use_item_on_item("mixer", 0, 1));
        {
            let p = world.players.get("mixer").unwrap();
            assert_eq!(p.count_item(crate::dyes::ORANGE), 1, "kept");
            assert_eq!(p.count_item(crate::dyes::BLUE), 1, "kept");
        }
        // cape + red dye = red cape + empty vial
        {
            let p = world.players.get_mut("mixer").unwrap();
            p.inventory.clear();
            p.add_item(1019, 1);
            p.add_item(crate::dyes::RED, 1);
        }
        assert!(world.use_item_on_item("mixer", 0, 1));
        {
            let p = world.players.get("mixer").unwrap();
            assert_eq!(p.count_item(1007), 1, "red cape");
            assert_eq!(p.count_item(crate::dyes::VIAL), 1, "vial returned");
            assert_eq!(p.count_item(1019), 0);
        }
        // goblin mail + blue dye = blue goblin mail
        {
            let p = world.players.get_mut("mixer").unwrap();
            p.inventory.clear();
            p.add_item(ITEM_GOBLIN_MAIL, 1);
            p.add_item(crate::dyes::BLUE, 1);
        }
        assert!(world.use_item_on_item("mixer", 0, 1));
        {
            let p = world.players.get("mixer").unwrap();
            assert_eq!(p.count_item(287), 1, "blue goblin mail");
            assert_eq!(p.count_item(ITEM_GOBLIN_MAIL), 0);
        }
    }

    /// Splits raw outbound frames into chat texts and overlay ids (#110).
    fn light_frames(rx: &mut mpsc::UnboundedReceiver<Vec<u8>>) -> (Vec<String>, Vec<u8>) {
        let mut texts = Vec::new();
        let mut overlays = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            match frame[0] {
                packets::OPCODE_MESSAGE => {
                    let mut r = rs2009_protocol::buffer::PacketReader::new(&frame[1..]);
                    if let Ok(text) = r.read_jagstr10() {
                        texts.push(text);
                    }
                }
                packets::OPCODE_OVERLAY => {
                    if let Ok(id) = packets::decode_overlay(&frame[1..]) {
                        overlays.push(id);
                    }
                }
                _ => {}
            }
        }
        (texts, overlays)
    }

    #[test]
    fn light_sources_light_extinguish_and_update_the_darkness_overlay() {
        let mut world = test_world();
        world.login_player("lamper", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("lamper", tx);
        // stand in the upstream DarkZone border box 1728,5120..1791,5247
        {
            let pl = world.players.get_mut("lamper").unwrap();
            pl.position = p(1750, 5200);
            pl.inventory.clear();
            pl.add_item(ITEM_TINDERBOX, 1);
            pl.add_item(36, 1); // unlit candle
        }
        world.update_darkness("lamper");
        let (_, overlays) = light_frames(&mut rx);
        assert_eq!(overlays, vec![crate::lights::DARKNESS]);

        // tinderbox on candle: unlit 36 -> lit 33, medium light 98
        assert!(world.use_item_on_item("lamper", 0, 1));
        assert_eq!(world.players["lamper"].count_item(33), 1);
        assert_eq!(world.players["lamper"].count_item(36), 0);
        let (_, overlays) = light_frames(&mut rx);
        assert_eq!(overlays, vec![crate::lights::DARKNESS_MEDIUM]);

        // leave the dark zone: the overlay clears
        world.players.get_mut("lamper").unwrap().position = SPAWN;
        world.update_darkness("lamper");
        let (_, overlays) = light_frames(&mut rx);
        assert_eq!(overlays, vec![0]);

        // extinguish in daylight: back to the unlit candle
        assert!(world.item_action("lamper", 1, packets::item_action::EXTINGUISH));
        assert_eq!(world.players["lamper"].count_item(36), 1);
        assert_eq!(world.players["lamper"].count_item(33), 0);

        // back into the dark zone without a light: darkness again
        world.players.get_mut("lamper").unwrap().position = p(1750, 5200);
        world.update_darkness("lamper");
        let (_, overlays) = light_frames(&mut rx);
        assert_eq!(overlays, vec![crate::lights::DARKNESS]);

        // Firemaking gate: bullseye lantern needs level 49
        {
            let pl = world.players.get_mut("lamper").unwrap();
            pl.inventory.clear();
            pl.add_item(ITEM_TINDERBOX, 1);
            pl.add_item(4548, 1);
        }
        assert!(world.use_item_on_item("lamper", 0, 1));
        assert_eq!(world.players["lamper"].count_item(4548), 1);
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "You need a Firemaking level of at least 49 to light this."),
            "got {texts:?}"
        );
        // with the level the lantern lights and clears the darkness
        world.players.get_mut("lamper").unwrap().skills.add_xp(
            skill_id::FIREMAKING,
            100_000.0,
            1.0,
        );
        assert!(world.use_item_on_item("lamper", 0, 1));
        assert_eq!(world.players["lamper"].count_item(4550), 1);
        let (_, overlays) = light_frames(&mut rx);
        assert_eq!(overlays, vec![0]);

        // lit candle in the dark: dropping or extinguishing it is refused
        {
            let pl = world.players.get_mut("lamper").unwrap();
            pl.inventory.clear();
            pl.add_item(33, 1);
        }
        world.update_darkness("lamper");
        let _ = light_frames(&mut rx);
        assert!(world.item_action("lamper", 0, packets::item_action::DROP));
        assert_eq!(world.players["lamper"].count_item(33), 1, "not dropped");
        assert!(!world.ground_items.iter().any(|g| g.item_id == 33));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "Dropping the candle would leave you without a light source."),
            "got {texts:?}"
        );
        assert!(world.item_action("lamper", 0, packets::item_action::EXTINGUISH));
        assert_eq!(world.players["lamper"].count_item(33), 1, "still lit");
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| {
                t == "Extinguishing the candle would leave you without a light source."
            }),
            "got {texts:?}"
        );

        // back in daylight the overlay clears
        world.players.get_mut("lamper").unwrap().position = SPAWN;
        world.update_darkness("lamper");
        let (_, overlays) = light_frames(&mut rx);
        assert_eq!(overlays, vec![0]);
    }

    #[test]
    fn moving_into_a_dark_zone_sends_the_overlay_and_a_dropped_helmet_goes_out() {
        let mut world = test_world();
        world.login_player("walker", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("walker", tx);
        // a tick while standing in the dark zone pushes the darkness overlay
        {
            let pl = world.players.get_mut("walker").unwrap();
            pl.position = p(3220, 9560); // region 12949
            pl.dark_overlay = 0;
        }
        world.step_tick();
        let (_, overlays) = light_frames(&mut rx);
        assert_eq!(overlays, vec![crate::lights::DARKNESS]);

        // dropping a lit mining helmet turns it into the unlit one
        {
            let pl = world.players.get_mut("walker").unwrap();
            pl.position = SPAWN;
            pl.inventory.clear();
            pl.add_item(5013, 1);
        }
        assert!(world.item_action("walker", 0, packets::item_action::DROP));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "The helmet goes out as you drop it."),
            "got {texts:?}"
        );
        assert!(world
            .ground_items
            .iter()
            .any(|g| g.item_id == 5014 && g.position == SPAWN));
    }

    #[test]
    fn god_book_pages_fill_the_book_check_and_preach() {
        let mut world = test_world();
        world.login_player("reader", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("reader", tx);
        {
            let player = world.players.get_mut("reader").unwrap();
            player.inventory.clear();
            player.add_item(3839, 1); // damaged Holy Book of Saradomin
        }
        // insert the four pages; the book stays in slot 0, the page in slot 1
        for (n, page) in [3827u16, 3828, 3829, 3830].into_iter().enumerate() {
            world.players.get_mut("reader").unwrap().add_item(page, 1);
            assert!(world.use_item_on_item("reader", 0, 1));
            if n == 0 {
                // check reports the first page present, the second missing
                assert!(world.item_action("reader", 0, packets::item_action::CHECK));
                let (texts, _) = light_frames(&mut rx);
                assert!(
                    texts.iter().any(|t| t == "The first page is in the book."),
                    "got {texts:?}"
                );
                assert!(
                    texts.iter().any(|t| t == "The second page is missing."),
                    "got {texts:?}"
                );
                // the same page again is refused
                world.players.get_mut("reader").unwrap().add_item(page, 1);
                assert!(world.use_item_on_item("reader", 0, 1));
                let (texts, _) = light_frames(&mut rx);
                assert!(
                    texts.iter().any(|t| t == "The book already has that page."),
                    "got {texts:?}"
                );
                assert_eq!(world.players["reader"].count_item(page), 1, "page kept");
                world
                    .players
                    .get_mut("reader")
                    .unwrap()
                    .inventory
                    .retain(|s| s.id != page);
            }
        }
        let (texts, _) = light_frames(&mut rx);
        assert!(texts.iter().any(|t| t == "You add the page to the book..."));
        assert!(texts.iter().any(|t| t == "The book is now complete!"));
        assert!(
            texts
                .iter()
                .any(|t| t == "You can now use it to bless holy symbols!"),
            "got {texts:?}"
        );
        assert_eq!(world.players["reader"].count_item(3840), 1);
        assert_eq!(world.players["reader"].count_item(3839), 0);

        // preach opens the sermon menu; Weddings says the Saradomin line
        assert!(world.item_action("reader", 0, packets::item_action::PREACH));
        assert_eq!(world.players["reader"].pending_book, Some(0));
        let _ = light_frames(&mut rx);
        world.dialogue_choice("reader", 0);
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| t == crate::godbooks::BOOKS[0].wedding),
            "got {texts:?}"
        );
        assert!(world.players["reader"].pending_book.is_none());
        // Preaching ends with the real Amen line
        assert!(world.item_action("reader", 0, packets::item_action::PREACH));
        let _ = light_frames(&mut rx);
        world.dialogue_choice("reader", 3);
        let (texts, _) = light_frames(&mut rx);
        let book = &crate::godbooks::BOOKS[0];
        assert!(
            texts.iter().any(|t| book.preachings.contains(&t.as_str())),
            "got {texts:?}"
        );
        assert!(texts.iter().any(|t| t == book.amen), "got {texts:?}");
    }

    #[test]
    fn god_books_bless_symbols_and_jossik_sells_damaged_books() {
        let mut world = test_world();
        world.login_player("priest", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        world.attach_session("priest", tx);
        {
            let player = world.players.get_mut("priest").unwrap();
            player.inventory.clear();
            player.add_item(3840, 1); // filled Holy Book
            player.add_item(1716, 1); // unblessed symbol
        }
        // Prayer 1: refused
        assert!(world.use_item_on_item("priest", 1, 0));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| { t == "You need a Prayer level of at least 50 in order to do this." }),
            "got {texts:?}"
        );
        assert_eq!(world.players["priest"].count_item(1716), 1);
        // level 50 with enough prayer points blesses it for 4 points
        {
            let player = world.players.get_mut("priest").unwrap();
            player.skills.add_xp(skill_id::PRAYER, 200_000.0, 1.0);
            player.prayer_points = 20;
        }
        assert!(world.use_item_on_item("priest", 1, 0));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| t == "You bless the unblessed symbol."),
            "got {texts:?}"
        );
        let player = world.players.get("priest").unwrap();
        assert_eq!(player.count_item(1718), 1, "holy symbol");
        assert_eq!(player.count_item(1716), 0);
        assert_eq!(player.prayer_points, 16);

        // Unholy Book blesses an unpowered symbol; needs 4 prayer points
        {
            let player = world.players.get_mut("priest").unwrap();
            player.inventory.clear();
            player.add_item(3842, 1); // filled Unholy Book
            player.add_item(1722, 1); // unpowered symbol
            player.prayer_points = 2;
        }
        assert!(world.use_item_on_item("priest", 1, 0));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "You need at least 4 prayer points in order to do this."),
            "got {texts:?}"
        );
        assert_eq!(world.players["priest"].count_item(1722), 1);
        world.players.get_mut("priest").unwrap().prayer_points = 10;
        assert!(world.use_item_on_item("priest", 1, 0));
        let player = world.players.get("priest").unwrap();
        assert_eq!(player.count_item(1724), 1, "unholy symbol");
        assert_eq!(player.prayer_points, 6);

        // Jossik sells damaged books for 5000 coins
        let idx = 60_000;
        world.npcs.push(LiveNpc {
            index: idx,
            npc_id: crate::godbooks::JOSSIK,
            spawn: p(3222, 3220),
            position: p(3222, 3220),
            wander_radius: 0,
            hp: 10,
            respawn_at: None,
            wander_cooldown: 0,
            target: None,
            poison_severity: 0,
            poison_ticks: 0,
            poison_owner: None,
        });
        {
            let player = world.players.get_mut("priest").unwrap();
            player.position = p(3222, 3221);
            player.inventory.clear();
            player.add_item(995, 7500);
        }
        let _ = light_frames(&mut rx);
        assert!(world.talk_to("priest", idx));
        assert!(world.players["priest"].pending_jossik);
        world.dialogue_choice("priest", 1); // Guthix's Book of Balance
        let (texts, _) = light_frames(&mut rx);
        assert!(texts.iter().any(|t| t == "Here you go!"), "got {texts:?}");
        let player = world.players.get("priest").unwrap();
        assert_eq!(player.count_item(3843), 1, "damaged Guthix book");
        assert_eq!(player.count_item(995), 2500);
        // only 2500 coins left: the next book is refused
        assert!(world.talk_to("priest", idx));
        world.dialogue_choice("priest", 0); // Holy Book of Saradomin
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| { t == "Sorry, I don't seem to have enough coins." }),
            "got {texts:?}"
        );
        assert_eq!(world.players["priest"].count_item(3839), 0);
    }

    fn attach_thief(world: &mut WorldState, name: &str) -> mpsc::UnboundedReceiver<Vec<u8>> {
        // pin the XP rate so the test can assert the exact upstream values
        world.props.default_xp_rate = 1.0;
        world.login_player(name, "pw").unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        assert!(world.attach_session(name, tx));
        rx
    }

    fn spawn_man(world: &mut WorldState, index: u16, npc_id: u16, pos: Position) {
        world.npcs.push(LiveNpc {
            index,
            npc_id,
            spawn: pos,
            position: pos,
            wander_radius: 0,
            hp: 10,
            respawn_at: None,
            wander_cooldown: 0,
            target: None,
            poison_severity: 0,
            poison_ticks: 0,
            poison_owner: None,
        });
    }

    #[test]
    fn pickpocket_man_gives_coins_and_8_thieving_xp() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "thief");
        spawn_man(&mut world, 61_001, 1, p(3223, 3218));
        {
            let pl = world.players.get_mut("thief").unwrap();
            pl.position = p(3222, 3218);
            pl.inventory.clear();
        }
        let _ = light_frames(&mut rx);
        // Man is 70.7% at level 1; try until one success lands
        for _ in 0..80 {
            world.players.get_mut("thief").unwrap().stunned_until = 0;
            assert!(world.pickpocket("thief", 61_001));
            if world.players["thief"].count_item(995) > 0 {
                break;
            }
        }
        let pl = world.players.get("thief").unwrap();
        assert_eq!(pl.count_item(995), 3, "Man drops 3 coins");
        assert_eq!(pl.skills.xp[skill_id::THIEVING], 8, "8 Thieving XP");
    }

    #[test]
    fn pickpocket_level_gate_and_combat_block() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "lowbie");
        // Farmer (id 7) needs Thieving 10
        spawn_man(&mut world, 61_002, 7, p(3223, 3218));
        {
            let pl = world.players.get_mut("lowbie").unwrap();
            pl.position = p(3222, 3218);
            pl.inventory.clear();
        }
        let _ = light_frames(&mut rx);
        assert!(world.pickpocket("lowbie", 61_002));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "You need a Thieving level of 10 to do that."),
            "got {texts:?}"
        );
        assert_eq!(world.players["lowbie"].count_item(995), 0);
        assert_eq!(world.players["lowbie"].skills.xp[skill_id::THIEVING], 0);
        // in combat: Man is refused outright
        spawn_man(&mut world, 61_003, 1, p(3223, 3218));
        world.players.get_mut("lowbie").unwrap().combat_target = Some(61_003);
        assert!(world.pickpocket("lowbie", 61_003));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "You can't pickpocket while in combat."),
            "got {texts:?}"
        );
        assert_eq!(world.players["lowbie"].count_item(995), 0);
    }

    #[test]
    fn failed_pickpocket_stuns_and_hurts_the_player() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "clumsy");
        spawn_man(&mut world, 61_004, 1, p(3223, 3218));
        {
            let pl = world.players.get_mut("clumsy").unwrap();
            pl.position = p(3222, 3218);
            pl.inventory.clear();
            pl.current_hp = 100;
        }
        let _ = light_frames(&mut rx);
        let mut stunned = false;
        for _ in 0..200 {
            {
                let pl = world.players.get_mut("clumsy").unwrap();
                pl.stunned_until = 0;
                pl.current_hp = 100;
            }
            assert!(world.pickpocket("clumsy", 61_004));
            let pl = world.players.get("clumsy").unwrap();
            if pl.stunned_until > world.tick_count {
                assert_eq!(pl.stunned_until, world.tick_count + 5, "5-tick stun");
                assert!(pl.current_hp < 100, "failed pickpocket deals damage");
                stunned = true;
                break;
            }
        }
        assert!(stunned, "never failed a Man pickpocket in 200 tries");
        // a stunned player cannot start a walk
        assert!(!world.set_walk_target("clumsy", 3225, 3218, false));
        let tick = world.tick_count;
        // tick past the stun: walking works again
        for _ in 0..6 {
            world.step_tick();
        }
        assert!(world.tick_count > tick);
        assert!(world.set_walk_target("clumsy", 3225, 3218, false));
    }

    #[test]
    fn stall_can_be_robbed_and_restocks_after_its_delay() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "robber");
        {
            let pl = world.players.get_mut("robber").unwrap();
            pl.position = p(3080, 3251);
            pl.inventory.clear();
            pl.skills.add_xp(skill_id::THIEVING, 5_000.0, 1.0);
        }
        let _ = light_frames(&mut rx);
        let before_xp = world.players["robber"].skills.xp[skill_id::THIEVING];
        // vegetable stall at (3081, 3251)
        assert!(world.object_action("robber", 3081, 3251));
        let pl = world.players.get("robber").unwrap();
        assert_eq!(pl.inventory.len(), 1, "one stolen item");
        let stolen = pl.inventory[0].id;
        assert!(
            [1957, 1965, 1942, 1982, 1550].contains(&stolen),
            "unexpected vegetable stall loot {stolen}"
        );
        assert_eq!(pl.skills.xp[skill_id::THIEVING], before_xp + 10);
        {
            let obj = world
                .objects
                .iter()
                .find(|o| o.position == p(3081, 3251))
                .unwrap();
            assert_eq!(obj.obj_id, 634, "stall shows its empty form");
            assert!(!obj.ready(), "stall is depleted");
        }
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t.starts_with("You steal ") && t.contains("vegetable stall")),
            "got {texts:?}"
        );
        // clicking the empty stall gives the empty message
        assert!(world.object_action("robber", 3081, 3251));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| t == "The stall is empty."),
            "got {texts:?}"
        );
        // 4 ticks later it refills
        for _ in 0..4 {
            world.step_tick();
        }
        let obj = world
            .objects
            .iter()
            .find(|o| o.position == p(3081, 3251))
            .unwrap();
        assert_eq!(obj.obj_id, 4706, "stall restored");
        assert!(obj.ready());
    }

    #[test]
    fn stall_level_gate_refuses_low_level_thieves() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "newbie");
        {
            let pl = world.players.get_mut("newbie").unwrap();
            pl.position = p(3080, 3251);
            pl.inventory.clear();
        }
        let _ = light_frames(&mut rx);
        assert!(world.object_action("newbie", 3081, 3251));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "You need to be level 2 to steal from the vegetable stall."),
            "got {texts:?}"
        );
        assert!(world.players["newbie"].inventory.is_empty());
        assert_eq!(world.players["newbie"].skills.xp[skill_id::THIEVING], 0);
        let obj = world
            .objects
            .iter()
            .find(|o| o.position == p(3081, 3251))
            .unwrap();
        assert_eq!(obj.obj_id, 4706, "stall stays stocked");
    }

    #[test]
    fn chest_search_takes_loot_and_respawns() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "searcher");
        {
            let pl = world.players.get_mut("searcher").unwrap();
            pl.position = p(3101, 3249);
            pl.inventory.clear();
            pl.skills.add_xp(skill_id::THIEVING, 5_000.0, 1.0);
        }
        let _ = light_frames(&mut rx);
        let before_xp = world.players["searcher"].skills.xp[skill_id::THIEVING];
        // 10 coin chest at (3102, 3249)
        assert!(world.object_action("searcher", 3102, 3249));
        let pl = world.players.get("searcher").unwrap();
        assert_eq!(pl.count_item(995), 10);
        // 7.8 XP rounds to 8 in the integer XP store
        assert_eq!(pl.skills.xp[skill_id::THIEVING], before_xp + 8);
        {
            let obj = world
                .objects
                .iter()
                .find(|o| o.position == p(3102, 3249))
                .unwrap();
            assert_eq!(obj.obj_id, crate::thieving::OPEN_CHEST_ID);
            assert!(!obj.ready());
        }
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| t == "You find treasure inside!"),
            "got {texts:?}"
        );
        // looted chest says so while it respawns
        assert!(world.object_action("searcher", 3102, 3249));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "It looks like this chest has already been looted."),
            "got {texts:?}"
        );
        for _ in 0..7 {
            world.step_tick();
        }
        let obj = world
            .objects
            .iter()
            .find(|o| o.position == p(3102, 3249))
            .unwrap();
        assert_eq!(obj.obj_id, 2566);
        assert!(obj.ready());
    }

    #[test]
    fn chest_level_gate_finds_nothing() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "novice");
        {
            let pl = world.players.get_mut("novice").unwrap();
            pl.position = p(3101, 3251);
            pl.inventory.clear();
        }
        let _ = light_frames(&mut rx);
        // nature rune chest at (3102, 3251) needs Thieving 28
        assert!(world.object_action("novice", 3102, 3251));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| t == "You search the chest for traps."),
            "got {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "You find nothing."),
            "got {texts:?}"
        );
        assert!(world.players["novice"].inventory.is_empty());
        assert_eq!(world.players["novice"].skills.xp[skill_id::THIEVING], 0);
    }

    fn p3(x: u16, y: u16, plane: u8) -> Position {
        Position { x, y, plane }
    }

    #[test]
    fn gnome_course_obstacles_grant_xp_and_lap_bonus() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "runner");
        {
            let pl = world.players.get_mut("runner").unwrap();
            pl.position = p3(2474, 3436, 0);
            pl.inventory.clear();
        }
        let _ = light_frames(&mut rx);
        let xp_before = world.players["runner"].skills.xp[skill_id::AGILITY];
        assert_eq!(xp_before, 0);
        // 1. slippery log (7.5 XP, rounds to 8)
        assert!(world.object_action("runner", 2474, 3432));
        assert_eq!(world.players["runner"].position, p3(2474, 3429, 0));
        assert_eq!(world.players["runner"].skills.xp[skill_id::AGILITY], 8);
        // 2. first obstacle net -> plane 1 (7.5 XP)
        assert!(world.object_action("runner", 2474, 3425));
        assert_eq!(world.players["runner"].position, p3(2474, 3424, 1));
        assert_eq!(world.players["runner"].skills.xp[skill_id::AGILITY], 16);
        // 3. tree branch up -> plane 2 (5 XP)
        assert!(world.object_action("runner", 2473, 3421));
        assert_eq!(world.players["runner"].position, p3(2473, 3420, 2));
        assert_eq!(world.players["runner"].skills.xp[skill_id::AGILITY], 21);
        // 4. balancing rope (7.5 XP)
        assert!(world.object_action("runner", 2480, 3420));
        assert_eq!(world.players["runner"].position, p3(2483, 3420, 2));
        assert_eq!(world.players["runner"].skills.xp[skill_id::AGILITY], 29);
        // 5. tree branch down -> plane 0 (5 XP)
        assert!(world.object_action("runner", 2485, 3420));
        assert_eq!(world.players["runner"].position, p3(2487, 3420, 0));
        assert_eq!(world.players["runner"].skills.xp[skill_id::AGILITY], 34);
        // 6. second obstacle net (7.5 XP)
        assert!(world.object_action("runner", 2485, 3426));
        assert_eq!(world.players["runner"].position, p3(2487, 3427, 0));
        assert_eq!(world.players["runner"].skills.xp[skill_id::AGILITY], 42);
        assert_eq!(
            world.players["runner"].agility_laps, 0,
            "lap not complete yet"
        );
        // 7. obstacle pipe (7.5 XP + 39 XP lap bonus)
        assert!(world.object_action("runner", 2487, 3432));
        assert_eq!(world.players["runner"].position, p3(2487, 3437, 0));
        assert_eq!(
            world.players["runner"].skills.xp[skill_id::AGILITY],
            42 + 8 + 39
        );
        assert_eq!(world.players["runner"].agility_laps, 1);
        assert_eq!(world.players["runner"].course_flags, 0);
        // course messages are the upstream lines
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "You walk carefully across the slippery log..."),
            "got {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t == "...You make it safely to the other side."),
            "got {texts:?}"
        );
        // lap count persists across logout/login
        assert!(world.logout_player("runner").unwrap());
        world.login_player("runner", "pw").unwrap();
        assert_eq!(world.players["runner"].agility_laps, 1);
    }

    #[test]
    fn agility_shortcut_level_gate_refuses_and_high_level_crosses() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "jumper");
        {
            let pl = world.players.get_mut("jumper").unwrap();
            pl.position = p3(2598, 3477, 0);
            pl.inventory.clear();
        }
        let _ = light_frames(&mut rx);
        // log balance 2296 needs Agility 20
        assert!(world.object_action("jumper", 2601, 3477));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| {
                t == "You need an Agility level of at least 20 to negotiate this obstacle."
            }),
            "got {texts:?}"
        );
        assert_eq!(world.players["jumper"].position, p3(2598, 3477, 0));
        assert_eq!(world.players["jumper"].skills.xp[skill_id::AGILITY], 0);
        // train to level 20+, then cross west -> east and get 5 XP
        world
            .players
            .get_mut("jumper")
            .unwrap()
            .skills
            .add_xp(skill_id::AGILITY, 10_000.0, 1.0);
        let before = world.players["jumper"].skills.xp[skill_id::AGILITY];
        assert!(world.object_action("jumper", 2601, 3477));
        assert_eq!(world.players["jumper"].position, p3(2603, 3477, 0));
        assert_eq!(
            world.players["jumper"].skills.xp[skill_id::AGILITY],
            before + 5
        );
        // crossing back returns to the west end
        assert!(world.object_action("jumper", 2601, 3477));
        assert_eq!(world.players["jumper"].position, p3(2598, 3477, 0));
    }

    #[test]
    fn agility_wall_fence_and_stile_shortcuts_cross() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "climber");
        {
            let pl = world.players.get_mut("climber").unwrap();
            pl.position = p3(2936, 3355, 0);
            pl.inventory.clear();
        }
        let _ = light_frames(&mut rx);
        // Draynor crumbling wall 11844 needs 5; level 1 refused
        assert!(world.object_action("climber", 2935, 3355));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| {
                t == "You need an Agility level of at least 5 to negotiate this obstacle."
            }),
            "got {texts:?}"
        );
        assert_eq!(world.players["climber"].position, p3(2936, 3355, 0));
        // level up to 15 to use the wall and the level-13 fence
        world
            .players
            .get_mut("climber")
            .unwrap()
            .skills
            .add_xp(skill_id::AGILITY, 10_000.0, 1.0);
        assert!(world.object_action("climber", 2935, 3355));
        assert_eq!(world.players["climber"].position, p3(2934, 3355, 0));
        // Varrock fence 9300 from south to north
        world.players.get_mut("climber").unwrap().position = p3(3240, 3331, 0);
        assert!(world.object_action("climber", 3240, 3334));
        assert_eq!(world.players["climber"].position, p3(3240, 3338, 0));
        // a stile (id 993) added to the world: two tiles past the stile tile
        world.objects.push(LiveObject {
            obj_id: 993,
            position: p3(3225, 3221, 0),
            respawn_at: None,
            restore_id: None,
        });
        world.players.get_mut("climber").unwrap().position = p3(3224, 3221, 0);
        assert!(world.object_action("climber", 3225, 3221));
        assert_eq!(world.players["climber"].position, p3(3226, 3221, 0));
    }

    // ---- combat conditions (#75) tests ------------------------------------

    #[test]
    fn poison_ticks_damage_and_antipoison_cures_it() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "victim");
        {
            let pl = world.players.get_mut("victim").unwrap();
            pl.current_hp = 10;
            pl.inventory.clear();
            let _ = pl.add_item(175, 1); // Antipoison(3)
        }
        let _ = light_frames(&mut rx);
        assert!(world.apply_poison("victim", 20));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| t == "You have been poisoned."),
            "got {texts:?}"
        );
        assert_eq!(world.players["victim"].poison_severity, 20);
        // 29 ticks: no hit yet (timer fires every 30 ticks)
        for _ in 0..29 {
            world.step_tick();
        }
        assert_eq!(world.players["victim"].current_hp, 10);
        // 30th tick: floor((20 + 4) / 5) = 4 damage, severity drops to 19
        world.step_tick();
        assert_eq!(world.players["victim"].current_hp, 6);
        assert_eq!(world.players["victim"].poison_severity, 19);
        assert_eq!(world.players["victim"].poison_ticks, 30);
        // drink the antipoison: poison cleared, 90 s immunity
        assert!(world.item_action("victim", 0, packets::item_action::EAT));
        let pl = world.players.get("victim").unwrap();
        assert_eq!(pl.poison_severity, 0);
        assert_eq!(pl.poison_ticks, 0);
        assert_eq!(pl.poison_immunity_ticks, 150);
        assert_eq!(pl.count_item(175), 0);
        // immunity blocks new poison
        assert!(!world.apply_poison("victim", 40));
        // immunity expires after 150 ticks with the upstream message
        let _ = light_frames(&mut rx);
        for _ in 0..150 {
            world.step_tick();
        }
        assert_eq!(world.players["victim"].poison_immunity_ticks, 0);
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "Your poison immunity has expired."),
            "got {texts:?}"
        );
        // poison wears off after its severity reaches 0
        assert!(world.apply_poison("victim", 1));
        {
            let pl = world.players.get_mut("victim").unwrap();
            pl.current_hp = 10;
        }
        for _ in 0..30 {
            world.step_tick();
        }
        let pl = world.players.get("victim").unwrap();
        assert_eq!(pl.poison_severity, 0);
        assert_eq!(pl.current_hp, 9);
    }

    #[test]
    fn poison_death_drops_to_a_gravestone_and_keeps_three_items() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "doomed");
        // give four items explicit values so the 3-item keep rule is clear
        for (id, price) in [(1205u16, 10u32), (1277, 20), (1351, 30), (1265, 40)] {
            world.item_defs.insert(crate::items::ItemDef {
                id,
                name: format!("Item {id}"),
                examine: String::new(),
                equipable: false,
                equipment_slot: crate::items::SLOT_NONE,
                melee_strength: 0,
                shop_price: price,
                two_handed: false,
                requirements: Vec::new(),
            });
        }
        {
            let pl = world.players.get_mut("doomed").unwrap();
            pl.position = p3(3222, 3218, 0);
            pl.inventory.clear();
            for id in [1205u16, 1277, 1351, 1265] {
                let _ = pl.add_item(id, 1);
            }
            pl.current_hp = 1;
        }
        let _ = light_frames(&mut rx);
        assert!(world.apply_poison("doomed", 20));
        for _ in 0..30 {
            world.step_tick();
        }
        let pl = world.players.get("doomed").unwrap();
        assert_eq!(pl.position, SPAWN, "respawned at Lumbridge");
        assert_eq!(pl.current_hp, pl.max_hp());
        assert_eq!(pl.poison_severity, 0);
        // the cheapest item (bronze dagger 1205, value 10) dropped; the
        // other three stayed in the pack
        assert_eq!(pl.count_item(1205), 0);
        assert_eq!(pl.count_item(1277), 1);
        assert_eq!(pl.count_item(1351), 1);
        assert_eq!(pl.count_item(1265), 1);
        let grave: Vec<&GroundItem> = world
            .ground_items
            .iter()
            .filter(|g| g.item_id == 1205 && g.position == p3(3222, 3218, 0))
            .collect();
        assert_eq!(grave.len(), 1, "dropped item lies at the death tile");
        assert_eq!(
            grave[0].despawn_at,
            world.tick_count + crate::conditions::GRAVESTONE_TICKS
        );
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| t == "Oh dear, you are dead!"),
            "got {texts:?}"
        );
        assert!(
            texts.iter().any(|t| {
                t == "Because of your current gravestone, you have 2 minutes to get your items back."
            }),
            "got {texts:?}"
        );
        // the gravestone item decays after its 200-tick lifetime
        for _ in 0..199 {
            world.step_tick();
        }
        assert!(world
            .ground_items
            .iter()
            .any(|g| g.item_id == 1205 && g.position == p3(3222, 3218, 0)));
        world.step_tick();
        assert!(!world
            .ground_items
            .iter()
            .any(|g| g.item_id == 1205 && g.position == p3(3222, 3218, 0)));
    }

    #[test]
    fn disease_ticks_drain_skills_and_relicym_cures_it() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "sick");
        {
            let pl = world.players.get_mut("sick").unwrap();
            pl.current_hp = 10;
            // give every skill a level above 1 so the drain is observable
            for skill in 0..24usize {
                pl.skills.add_xp(skill, 500.0, 1.0);
            }
            pl.inventory.clear();
            let _ = pl.add_item(4842, 1); // Relicym's balm(4)
        }
        let total_before: u32 = world.players["sick"].skills.total_level();
        let _ = light_frames(&mut rx);
        // Offset the first hit from passive healing on tick 30. A one-point
        // disease roll would otherwise be healed in the same tick.
        world.tick_count = 1;
        assert!(world.apply_disease("sick"));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| t == "You have become diseased."),
            "got {texts:?}"
        );
        for _ in 0..29 {
            world.step_tick();
        }
        let before = world.players["sick"].current_hp;
        world.step_tick();
        let pl = world.players.get("sick").unwrap();
        assert_eq!(pl.disease_hits, 24);
        assert!((1..=4).contains(&(before - pl.current_hp)));
        assert!(
            pl.skills.total_level() < total_before,
            "disease drains a random skill"
        );
        // Relicym's balm eases 9 hits; at 9 remaining it cures completely
        world.players.get_mut("sick").unwrap().disease_hits = 9;
        let _ = light_frames(&mut rx);
        assert!(world.item_action("sick", 0, packets::item_action::EAT));
        let pl = world.players.get("sick").unwrap();
        assert_eq!(pl.disease_hits, 0);
        assert_eq!(pl.disease_ticks, 0);
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| {
                t.starts_with("You drink the") && t.contains("The disease has been cured.")
            }),
            "got {texts:?}"
        );
    }

    #[test]
    fn teleblock_blocks_teleports_and_bind_locks_movement() {
        let mut world = test_world();
        let mut rx = attach_thief(&mut world, "bound");
        {
            let pl = world.players.get_mut("bound").unwrap();
            pl.position = p3(3225, 3218, 0);
        }
        assert!(world.apply_teleblock("bound", 10));
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts.iter().any(|t| t == "You have been teleblocked."),
            "got {texts:?}"
        );
        world.chat("bound", "::home");
        assert_eq!(
            world.players["bound"].position,
            p3(3225, 3218, 0),
            "teleblock stops ::home"
        );
        let (texts, _) = light_frames(&mut rx);
        assert!(
            texts
                .iter()
                .any(|t| t == "A magical force prevents you from teleporting."),
            "got {texts:?}"
        );
        for _ in 0..10 {
            world.step_tick();
        }
        assert_eq!(world.players["bound"].teleblock_ticks, 0);
        world.chat("bound", "::home");
        assert_eq!(world.players["bound"].position, SPAWN);

        // bind: 9 ticks of no movement, matching BindSpell
        {
            let pl = world.players.get_mut("bound").unwrap();
            pl.position = p3(3225, 3218, 0);
        }
        assert!(world.apply_bind("bound", 9));
        assert!(world.set_walk_target("bound", 3230, 3218, false));
        for _ in 0..9 {
            world.step_tick();
        }
        assert_eq!(
            world.players["bound"].position,
            p3(3225, 3218, 0),
            "bound player cannot move"
        );
        assert_eq!(world.players["bound"].freeze_ticks, 0);
        assert!(world.set_walk_target("bound", 3230, 3218, false));
        for _ in 0..3 {
            world.step_tick();
        }
        assert_ne!(world.players["bound"].position, p3(3225, 3218, 0));
    }

    #[test]
    fn single_way_combat_rejects_a_second_attacker() {
        let mut world = test_world();
        for name in ["first", "second"] {
            world.login_player(name, "pw").unwrap();
        }
        let npc_idx = 61_500;
        world.npcs.push(LiveNpc {
            index: npc_idx,
            npc_id: 2, // a man; high hp so the test fight lasts
            spawn: p3(3222, 3219, 0),
            position: p3(3222, 3219, 0),
            wander_radius: 0,
            hp: 500,
            respawn_at: None,
            wander_cooldown: 0,
            target: None,
            poison_severity: 0,
            poison_ticks: 0,
            poison_owner: None,
        });
        for name in ["first", "second"] {
            let pl = world.players.get_mut(name).unwrap();
            pl.position = p3(3222, 3218, 0);
            pl.current_hp = 10;
            pl.combat_target = Some(npc_idx);
            pl.combat_cooldown = 0;
        }
        world.step_tick();
        let still_fighting = ["first", "second"]
            .iter()
            .filter(|n| world.players[**n].combat_target == Some(npc_idx))
            .count();
        assert_eq!(
            still_fighting, 1,
            "only one player may fight in single-way combat"
        );
        let rejected = ["first", "second"]
            .iter()
            .find(|n| world.players[**n].combat_target.is_none());
        assert!(rejected.is_some());
    }

    #[test]
    fn poison_spider_spawns_are_seeded_from_the_upstream_list() {
        let spawns = world_npc_spawns();
        assert!(spawns.iter().any(|s| {
            s.npc_id == crate::conditions::POISON_SPIDER_ID && s.position == p3(2869, 9799, 0)
        }));
        assert!(world_npc_spawns().iter().any(|s| {
            s.npc_id == crate::conditions::POISON_SPIDER_ID && s.position == p3(3088, 9945, 0)
        }));
    }

    #[test]
    fn jaraah_has_the_normal_talk_action_and_original_spawn() {
        assert!(is_talkable(962));
        assert_eq!(npc_def(962).name, "Jaraah");
        assert!(world_npc_spawns()
            .iter()
            .any(|spawn| spawn.npc_id == 962 && spawn.position == p3(3362, 3276, 0)));
    }
}
