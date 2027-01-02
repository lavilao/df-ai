//! Game packet opcodes (rev 530 family) and small frame builders.
//!
//! Opcodes follow the documented 508 line (530 descends from it). A frame is
//! `[opcode][payload]` — the ISAAC-obfuscated opcode is applied by the net
//! layer (`rs2009-server::net`), not here, so builders can be unit-tested
//! without ciphers.

/// Server → client: chat message to display.
pub const OPCODE_MESSAGE: u8 = 218;
/// Server → client: log the player out.
pub const OPCODE_LOGOUT: u8 = 104;
/// Server → client: full skill update (level + xp).
pub const OPCODE_SKILLS: u8 = 217;
/// Server → client: run energy percentage.
pub const OPCODE_RUN_ENERGY: u8 = 99;
/// Server → client: system update countdown.
pub const OPCODE_SYSTEM_UPDATE: u8 = 8;

// --- Rust-native session protocol extension ---------------------------------
//
// The original singleplayer edition drove `client.jar` (Java) over this wire;
// the native Rust client replaces it, and since both ends are now ours the
// gameplay opcodes below extend the documented 508-family set with fresh,
// non-colliding numbers. Each one is small, explicit and round-trip tested.

/// Client → server: walk to a tile. Payload `[x u16][y u16][run u8]`.
pub const OPCODE_WALK: u8 = 57;
/// Client → server: public chat. Payload `[jagstr10]`.
pub const OPCODE_CHAT: u8 = 60;
/// Client → server: attack an NPC by its world index. Payload `[index u16]`.
pub const OPCODE_ATTACK_NPC: u8 = 41;
/// Server → client: initial region + player position.
pub const OPCODE_REGION: u8 = 71;
/// Server → client: player moved. Payload `[x u16][y u16][plane u8]`.
pub const OPCODE_PLAYER_POS: u8 = 72;
/// Server → client: full NPC snapshot. Payload `[count u16]` then per NPC
/// `[index u16][npc_id u16][x u16][y u16][plane u8][hp u8][max_hp u8]`
/// (hp scaled to 0..100).
pub const OPCODE_NPC_LIST: u8 = 73;
/// Server → client: one NPC moved/changed. Same per-NPC layout.
pub const OPCODE_NPC_UPDATE: u8 = 74;
/// Server → client: one NPC despawned. Payload `[index u16]`.
pub const OPCODE_NPC_REMOVE: u8 = 75;

/// Server → client: full ground-item snapshot. Payload `[count u16]` then per
/// item `[x u16][y u16][plane u8][item_id u16][amount u32]`.
pub const OPCODE_GROUND_ITEM_LIST: u8 = 76;
/// Server → client: one item appeared on a tile. Same per-item layout.
pub const OPCODE_GROUND_ITEM_SPAWN: u8 = 77;
/// Server → client: one item vanished (picked up or despawned). Payload
/// `[x u16][y u16][item_id u16]`.
pub const OPCODE_GROUND_ITEM_REMOVE: u8 = 78;
/// Client → server: pick up the item at a tile. Payload
/// `[x u16][y u16][item_id u16]`.
pub const OPCODE_PICKUP: u8 = 79;

/// Server → client: full inventory snapshot (28 slots max). Payload
/// `[count u8]` then per item `[slot u8][item_id u16][amount u32][name jagstr10]`.
pub const OPCODE_INVENTORY: u8 = 80;
/// Server → client: full equipment snapshot. Same per-item layout.
pub const OPCODE_EQUIPMENT: u8 = 81;
/// Client → server: act on an inventory/equipment slot. Payload
/// `[slot u8][action u8]`.
pub const OPCODE_ITEM_ACTION: u8 = 82;
/// Client → server: use one inventory item on another (Herblore, #67).
/// Payload `[used_slot u8][target_slot u8]`.
pub const OPCODE_USE_ITEM_ON_ITEM: u8 = 58;

/// Server → client: full interactive-object snapshot. Payload `[count u16]`
/// then per object `[x u16][y u16][plane u8][obj_id u16][depleted u8]`.
pub const OPCODE_OBJECTS: u8 = 83;
/// Server → client: one object changed (depleted / regrown). Same layout
/// minus the count.
pub const OPCODE_OBJECT_UPDATE: u8 = 84;
/// Client → server: interact with the object on a tile. Payload
/// `[x u16][y u16]`.
pub const OPCODE_OBJECT_ACTION: u8 = 85;

/// Item actions for [`OPCODE_ITEM_ACTION`].
pub mod item_action {
    /// Wear an inventory item (weapon/cape/...).
    pub const EQUIP: u8 = 0;
    /// Take an equipped item off.
    pub const UNEQUIP: u8 = 1;
    /// Drop an inventory item onto the current tile.
    pub const DROP: u8 = 2;
    /// Eat a food item (heals hitpoints; cooking skill food).
    pub const EAT: u8 = 3;
    /// Bury bones (prayer XP).
    pub const BURY: u8 = 4;
    /// Light logs with a tinderbox (firemaking).
    pub const LIGHT: u8 = 5;
    /// Cook a raw food item on the nearest fire/range.
    pub const COOK: u8 = 6;
    /// Smelt ores in the inventory on a furnace.
    pub const SMELT: u8 = 7;
    /// Smith a bar in the inventory on an anvil.
    pub const SMITH: u8 = 8;
    /// Rub a dye on a goblin mail (Goblin Diplomacy).
    pub const DYE: u8 = 9;
    /// Rub an antique lamp (Myths of the White Lands' 500-XP lamp).
    pub const RUB: u8 = 10;
    /// Locate an altar with a talisman (Runecrafting #59).
    pub const LOCATE: u8 = 11;
    /// Clean a grimy herb (Herblore #67).
    pub const CLEAN: u8 = 12;
    /// Extinguish a lit light source (#110).
    pub const EXTINGUISH: u8 = 13;
    /// Check the pages of a damaged god book (#108).
    pub const CHECK: u8 = 14;
    /// Preach from a filled god book (#108).
    pub const PREACH: u8 = 15;
    pub const LAY_TRAP: u8 = 16;
    pub const RELEASE: u8 = 17;
    pub const SUMMON: u8 = 18;
    pub const TRAIL: u8 = 19;
    /// Read an Ardougne teleport scroll.
    pub const READ: u8 = 20;
}

/// Server → client: darkness overlay in a dark zone (#110). Payload
/// `[overlay u8]`: 0 = clear, 96 = darkness, 97 = dim, 98 = medium.
pub const OPCODE_OVERLAY: u8 = 108;

/// Server → client: full bank snapshot. Same per-item layout as the
/// inventory frame (`[count u8]` + records); slot = bank slot.
pub const OPCODE_BANK: u8 = 86;
/// Client → server: act on the bank / backpack. Payload
/// `[slot u8][action u8]`.
pub const OPCODE_BANK_ACTION: u8 = 87;
/// Bank slots (upstream singleplayer default bank capacity).
pub const BANK_CAPACITY: usize = 250;

/// Open the bank widget after a player uses a booth (snapshots alone do not open it).
pub const OPCODE_OPEN_BANK: u8 = 106;

/// Bank actions for [`OPCODE_BANK_ACTION`].
pub mod bank_action {
    /// Move one item from the backpack slot into the bank.
    pub const DEPOSIT_ONE: u8 = 0;
    /// Take one item from the bank slot into the backpack.
    pub const WITHDRAW_ONE: u8 = 1;
    /// Move the whole backpack stack into the bank.
    pub const DEPOSIT_ALL: u8 = 2;
    /// Take the whole bank stack into the backpack.
    pub const WITHDRAW_ALL: u8 = 3;
}

/// Server → client: NPC dialogue (a quest/NPC conversation): `[npc_index u16]
/// [name jagstr10][line jagstr10][options u8][option jagstr10]*`.
pub const OPCODE_DIALOGUE: u8 = 88;
/// Server → client: shop snapshot. `[npc_index u16][count u8]` then per entry
/// `[item_id u16][amount u32][price u32][name jagstr10]`.
pub const OPCODE_SHOP: u8 = 89;
/// Client → server: buy/sell from the open shop. `[npc_index u16][item u16]
/// [amount u32][buy u8]`.
pub const OPCODE_SHOP_ACTION: u8 = 90;
/// Server → client: quest list + states. `[count u8]` then per quest
/// `[quest u8][stage u8][name jagstr10]`.
pub const OPCODE_QUEST_LIST: u8 = 91;
/// Client → server: pick a dialogue option. `[option u8]`.
pub const OPCODE_DIALOGUE_CHOICE: u8 = 92;
/// Client → server: talk to an NPC (left-click on a talkable NPC).
/// Payload `[index u16]`.
pub const OPCODE_NPC_TALK: u8 = 93;

/// Builds the npc-talk frame: `[opcode][index u16]`.
pub fn encode_npc_talk(index: u16) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_NPC_TALK);
    w.write_u16(index);
    w.into_bytes()
}

/// Decodes an npc-talk payload.
pub fn decode_npc_talk(payload: &[u8]) -> Result<u16, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    r.read_u16().map_err(|_| "index")
}

/// Client -> server: pickpocket an NPC (#70). Payload `[index u16]`.
pub const OPCODE_PICKPOCKET: u8 = 109;

/// Builds the pickpocket frame: `[opcode][index u16]`.
pub fn encode_pickpocket(index: u16) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_PICKPOCKET);
    w.write_u16(index);
    w.into_bytes()
}

/// Decodes a pickpocket payload.
pub fn decode_pickpocket(payload: &[u8]) -> Result<u16, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    r.read_u16().map_err(|_| "index")
}

#[cfg(test)]
mod pickpocket_tests {
    use super::*;

    #[test]
    fn pickpocket_frame_round_trips() {
        let frame = encode_pickpocket(7);
        assert_eq!(frame[0], OPCODE_PICKPOCKET);
        assert_eq!(decode_pickpocket(&frame[1..]), Ok(7));
        assert!(decode_pickpocket(&[0]).is_err());
    }
}

/// Native character setup and persistent Tutorial Island state.
pub const OPCODE_CHARACTER_DESIGN: u8 = 102;
pub const OPCODE_INTRO: u8 = 103;

/// Native snapshots replace the previous set, including on last departure.
pub const OPCODE_NEARBY: u8 = 110;
pub const OPCODE_SPEECH: u8 = 111;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearbyPlayer {
    pub name: String,
    pub x: u16,
    pub y: u16,
    pub plane: u8,
    pub design: CharacterDesign,
}

pub fn encode_nearby(players: &[NearbyPlayer]) -> Vec<u8> {
    let mut w = crate::buffer::PacketWriter::new();
    w.write_u8(OPCODE_NEARBY);
    let n = players.len().min(255);
    w.write_u8(n as u8);
    for player in &players[..n] {
        w.write_jagstr10(&player.name);
        w.write_u16(player.x);
        w.write_u16(player.y);
        w.write_u8(player.plane);
        w.write_u8(player.design.gender);
        w.write_bytes(&player.design.styles);
        w.write_bytes(&player.design.colors);
    }
    w.into_bytes()
}

pub fn decode_nearby(data: &[u8]) -> Option<Vec<NearbyPlayer>> {
    let mut r = crate::buffer::PacketReader::new(data);
    let count = r.read_u8().ok()?;
    let mut players = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let name = r.read_jagstr10().ok()?;
        let x = r.read_u16().ok()?;
        let y = r.read_u16().ok()?;
        let plane = r.read_u8().ok()?;
        let design = CharacterDesign {
            one_button: false,
            gender: r.read_u8().ok()?,
            styles: r.read_bytes(7).ok()?.try_into().ok()?,
            colors: r.read_bytes(5).ok()?.try_into().ok()?,
        };
        if name.is_empty() || plane > 3 || !design.valid() {
            return None;
        }
        players.push(NearbyPlayer {
            name,
            x,
            y,
            plane,
            design,
        });
    }
    (r.remaining() == 0).then_some(players)
}

/// Empty speaker means the local actor, regardless of login capitalization.
pub fn encode_speech(speaker: &str, text: &str) -> Vec<u8> {
    let mut w = crate::buffer::PacketWriter::new();
    w.write_u8(OPCODE_SPEECH);
    w.write_jagstr10(speaker);
    w.write_jagstr10(text);
    w.into_bytes()
}

pub fn decode_speech(data: &[u8]) -> Option<(String, String)> {
    let mut r = crate::buffer::PacketReader::new(data);
    let name = r.read_jagstr10().ok()?;
    let text = r.read_jagstr10().ok()?;
    (r.remaining() == 0 && !text.is_empty() && text.chars().count() <= 80).then_some((name, text))
}

pub use crate::appearance::CharacterDesign;

fn append_design(frame: &mut Vec<u8>, design: CharacterDesign) {
    frame.extend([u8::from(design.one_button), design.gender]);
    frame.extend(design.styles);
    frame.extend(design.colors);
}

pub fn encode_character_design(design: CharacterDesign) -> Vec<u8> {
    let mut frame = vec![OPCODE_CHARACTER_DESIGN];
    append_design(&mut frame, design);
    frame
}

pub fn decode_character_design(payload: &[u8]) -> Result<CharacterDesign, &'static str> {
    let [mouse, gender, styles @ ..] = payload else {
        return Err("invalid appearance length");
    };
    if styles.len() != 12 || *mouse > 1 {
        return Err("invalid appearance length or mouse mode");
    }
    let design = CharacterDesign {
        one_button: *mouse == 1,
        gender: *gender,
        styles: styles[..7].try_into().unwrap(),
        colors: styles[7..].try_into().unwrap(),
    };
    if !design.valid() {
        return Err("invalid appearance");
    }
    Ok(design)
}

/// `None` means the character is not on the island. Step 0 opens the designer.
pub fn encode_intro(step: Option<u8>, design: Option<CharacterDesign>) -> Vec<u8> {
    let mut frame = vec![OPCODE_INTRO, step.unwrap_or(255)];
    if let Some(design) = design {
        append_design(&mut frame, design);
    }
    frame
}

pub fn decode_intro(payload: &[u8]) -> Result<(Option<u8>, Option<CharacterDesign>), &'static str> {
    let (&step, appearance) = payload.split_first().ok_or("missing tutorial step")?;
    if step != 255 && step > crate::tutorial::FINAL_STAGE {
        return Err("unknown tutorial step");
    }
    let design = if appearance.is_empty() {
        None
    } else {
        Some(decode_character_design(appearance)?)
    };
    Ok(((step != 255).then_some(step), design))
}

pub const OPCODE_TUTORIAL_INPUT: u8 = 107;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TutorialInput {
    Tab(u8),
    Run,
    Emote,
}

pub fn encode_tutorial_input(action: TutorialInput) -> Vec<u8> {
    match action {
        TutorialInput::Tab(tab) => vec![OPCODE_TUTORIAL_INPUT, 0, tab],
        TutorialInput::Run => vec![OPCODE_TUTORIAL_INPUT, 1],
        TutorialInput::Emote => vec![OPCODE_TUTORIAL_INPUT, 2],
    }
}

pub fn decode_tutorial_input(payload: &[u8]) -> Result<TutorialInput, &'static str> {
    match payload {
        [0, id @ 41..=54] => Ok(TutorialInput::Tab(*id)),
        [1] => Ok(TutorialInput::Run),
        [2] => Ok(TutorialInput::Emote),
        _ => Err("invalid tutorial input"),
    }
}

#[cfg(test)]
#[test]
fn tutorial_controls_do_not_share_the_logout_opcode() {
    let action = TutorialInput::Tab(crate::tutorial::tab::OPTIONS);
    let frame = encode_tutorial_input(action);
    assert_ne!(frame[0], OPCODE_LOGOUT);
    assert_eq!(decode_tutorial_input(&frame[1..]), Ok(action));
}

/// Native combat panel. The server owns energy, activation and stance.
pub const OPCODE_COMBAT_SETTINGS: u8 = 113;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stance {
    #[default]
    Accurate,
    Rapid,
    LongRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatSettings {
    pub energy: u8,
    pub armed: bool,
    pub stance: Stance,
}

impl Default for CombatSettings {
    fn default() -> Self {
        Self {
            energy: 100,
            armed: false,
            stance: Stance::Accurate,
        }
    }
}

impl CombatSettings {
    pub fn frame(self) -> [u8; 4] {
        [
            OPCODE_COMBAT_SETTINGS,
            self.energy,
            self.armed as u8,
            self.stance as u8,
        ]
    }

    pub fn decode(payload: &[u8]) -> Option<Self> {
        let &[energy @ 0..=100, armed @ 0..=1, stance] = payload else {
            return None;
        };
        let stance = match stance {
            0 => Stance::Accurate,
            1 => Stance::Rapid,
            2 => Stance::LongRange,
            _ => return None,
        };
        Some(Self {
            energy,
            armed: armed == 1,
            stance,
        })
    }
}

#[test]
fn ranged_combat_settings_round_trip() {
    for stance in [Stance::Accurate, Stance::Rapid, Stance::LongRange] {
        let view = CombatSettings {
            energy: 45,
            armed: true,
            stance,
        };
        assert_eq!(CombatSettings::decode(&view.frame()[1..]), Some(view));
    }
    for bad in [&[45, 1][..], &[101, 1, 0], &[0, 2, 0], &[0, 0, 3]] {
        assert_eq!(CombatSettings::decode(bad), None);
    }
}

/// Local player sequence played when the server performs an action.
pub const OPCODE_PLAYER_SEQUENCE: u8 = 105;

pub fn encode_player_sequence(sequence: u16) -> Vec<u8> {
    let [hi, lo] = sequence.to_be_bytes();
    vec![OPCODE_PLAYER_SEQUENCE, hi, lo]
}

pub fn decode_player_sequence(payload: &[u8]) -> Result<u16, &'static str> {
    Ok(u16::from_be_bytes(
        payload.try_into().map_err(|_| "invalid sequence length")?,
    ))
}

/// Native spell action with server-selected non-musical index-4 effects.
/// Delays are 20 ms client cycles, counted from receipt of this action.
/// The ordinary player-sequence packet remains unchanged.
pub const OPCODE_SPELL_SEQUENCE: u8 = 130;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpellSequence {
    pub sequence: u16,
    pub cast_sound: u16,
    pub impact_sound: u16,
    pub cast_delay: u16,
    pub impact_delay: u16,
    pub repeats: u8,
}
impl SpellSequence {
    pub fn frame(self) -> Vec<u8> {
        let mut frame = vec![OPCODE_SPELL_SEQUENCE];
        for value in [
            self.sequence,
            self.cast_sound,
            self.impact_sound,
            self.cast_delay,
            self.impact_delay,
        ] {
            frame.extend(value.to_be_bytes());
        }
        frame.push(self.repeats);
        frame
    }

    pub fn decode(payload: &[u8]) -> Option<Self> {
        let [a, b, c, d, e, f, g, h, i, j, repeats] = *payload else {
            return None;
        };
        if repeats == 0 {
            return None;
        }
        Some(Self {
            sequence: u16::from_be_bytes([a, b]),
            cast_sound: u16::from_be_bytes([c, d]),
            impact_sound: u16::from_be_bytes([e, f]),
            cast_delay: u16::from_be_bytes([g, h]),
            impact_delay: u16::from_be_bytes([i, j]),
            repeats,
        })
    }
}

#[test]
fn spell_sequence_round_trip_keeps_effects_repeats_and_long_delays() {
    let action = SpellSequence {
        sequence: 711,
        cast_sound: 220,
        impact_sound: 221,
        cast_delay: 20,
        impact_delay: 320,
        repeats: 1,
    };
    assert_eq!(action.frame()[0], OPCODE_SPELL_SEQUENCE);
    assert_eq!(SpellSequence::decode(&action.frame()[1..]), Some(action));
    let repeated = SpellSequence {
        repeats: 3,
        ..action
    };
    assert_eq!(
        SpellSequence::decode(&repeated.frame()[1..]),
        Some(repeated)
    );
    for len in 0..11 {
        assert_eq!(SpellSequence::decode(&action.frame()[1..1 + len]), None);
    }
    assert_eq!(SpellSequence::decode(&[0; 11]), None);
    assert_eq!(SpellSequence::decode(&[0; 12]), None);
    assert_eq!(
        decode_player_sequence(&encode_player_sequence(711)[1..]),
        Ok(711)
    );
}

/// Native positional index-4 effect. Source is a fixed tile; delays are 20 ms
/// cycles from receipt. Radius/repeats use the original zone-audio wire ranges.
pub const OPCODE_POSITIONAL_EFFECT: u8 = 131;
/// Native spell animation only. Explicit positional effects supply its audio.
pub const OPCODE_SPELL_ANIMATION: u8 = 132;

pub fn encode_spell_animation(sequence: u16) -> Vec<u8> {
    let [hi, lo] = sequence.to_be_bytes();
    vec![OPCODE_SPELL_ANIMATION, hi, lo]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PositionalEffect {
    pub sound: u16,
    pub x: u16,
    pub y: u16,
    pub plane: u8,
    pub radius: u8,
    pub repeats: u8,
    pub delay: u16,
}
impl PositionalEffect {
    pub fn frame(self) -> Vec<u8> {
        let mut frame = vec![OPCODE_POSITIONAL_EFFECT];
        for value in [self.sound, self.x, self.y] {
            frame.extend(value.to_be_bytes());
        }
        frame.extend([self.plane, self.radius, self.repeats]);
        frame.extend(self.delay.to_be_bytes());
        frame
    }

    pub fn decode(payload: &[u8]) -> Option<Self> {
        let [a, b, c, d, e, f, plane, radius, repeats, g, h] = *payload else {
            return None;
        };
        let sound = u16::from_be_bytes([a, b]);
        if sound == u16::MAX
            || plane > 3
            || !(1..=15).contains(&radius)
            || !(1..=7).contains(&repeats)
        {
            return None;
        }
        Some(Self {
            sound,
            x: u16::from_be_bytes([c, d]),
            y: u16::from_be_bytes([e, f]),
            plane,
            radius,
            repeats,
            delay: u16::from_be_bytes([g, h]),
        })
    }
}

#[test]
fn positional_effect_round_trip_and_strict_validation() {
    let effect = PositionalEffect {
        sound: 227,
        x: 3200,
        y: 3201,
        plane: 3,
        radius: 8,
        repeats: 1,
        delay: 320,
    };
    let frame = effect.frame();
    assert_eq!(frame[0], OPCODE_POSITIONAL_EFFECT);
    assert_eq!(PositionalEffect::decode(&frame[1..]), Some(effect));
    for len in 0..11 {
        assert_eq!(PositionalEffect::decode(&frame[1..1 + len]), None);
    }
    let mut trailing = frame[1..].to_vec();
    trailing.push(0);
    assert_eq!(PositionalEffect::decode(&trailing), None);
    for invalid in [
        PositionalEffect {
            sound: u16::MAX,
            ..effect
        },
        PositionalEffect { plane: 4, ..effect },
        PositionalEffect {
            radius: 0,
            ..effect
        },
        PositionalEffect {
            radius: 16,
            ..effect
        },
        PositionalEffect {
            repeats: 0,
            ..effect
        },
        PositionalEffect {
            repeats: 8,
            ..effect
        },
    ] {
        assert_eq!(PositionalEffect::decode(&invalid.frame()[1..]), None);
    }
    let boundary = PositionalEffect {
        sound: 0,
        x: u16::MAX,
        y: 0,
        plane: 0,
        radius: 15,
        repeats: 7,
        delay: u16::MAX,
    };
    assert_eq!(
        PositionalEffect::decode(&boundary.frame()[1..]),
        Some(boundary)
    );
    assert_eq!(
        decode_player_sequence(&encode_spell_animation(711)[1..]),
        Ok(711)
    );
}

/// Skill id constants for [`encode_skill_update`].
pub mod skill_id {
    pub const ATTACK: usize = 0;
    pub const DEFENCE: usize = 1;
    pub const STRENGTH: usize = 2;
    pub const HITPOINTS: usize = 3;
    pub const RANGED: usize = 4;
    pub const PRAYER: usize = 5;
    pub const MAGIC: usize = 6;
    pub const COOKING: usize = 7;
    pub const WOODCUTTING: usize = 8;
    pub const FLETCHING: usize = 9;
    pub const FISHING: usize = 10;
    pub const FIREMAKING: usize = 11;
    pub const CRAFTING: usize = 12;
    pub const SMITHING: usize = 13;
    pub const MINING: usize = 14;
    pub const HERBLORE: usize = 15;
    pub const AGILITY: usize = 16;
    pub const THIEVING: usize = 17;
    pub const SLAYER: usize = 18;
    pub const FARMING: usize = 19;
    pub const RUNECRAFTING: usize = 20;
    pub const CONSTRUCTION: usize = 21;
    pub const HUNTER: usize = 22;
    pub const SUMMONING: usize = 23;
    /// 24 skills total (rev 530, including Summoning).
    pub const COUNT: usize = 24;
}

/// Builds a chat message frame: `[opcode][jagstr10]`.
/// The frame's payload length is carried by the frame wrapper
/// (`rs2009-server::net::send_frame`), not repeated inside the payload.
pub fn encode_message(text: &str) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_MESSAGE);
    w.write_jagstr10(text);
    w.into_bytes()
}

/// Builds the logout frame: `[opcode]` (no payload).
pub fn encode_logout() -> Vec<u8> {
    vec![OPCODE_LOGOUT]
}

/// Builds a full skill update frame: `[opcode][skill u8][level u8][xp i32]`.
pub fn encode_skill_update(skill: usize, level: u8, xp: i32) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_SKILLS);
    w.write_u8(skill as u8);
    w.write_u8(level);
    w.write_i32(xp);
    w.into_bytes()
}

/// Builds the run-energy frame: `[opcode][energy u8]` (0..100).
pub fn encode_run_energy(energy: u8) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_RUN_ENERGY);
    w.write_u8(energy);
    w.into_bytes()
}

/// Builds the darkness-input frame: `[opcode][overlay u8]` (#110).
pub fn encode_overlay(overlay: u8) -> Vec<u8> {
    vec![OPCODE_OVERLAY, overlay]
}

/// Decodes a darkness-input payload: the overlay id.
pub fn decode_overlay(payload: &[u8]) -> Result<u8, &'static str> {
    if payload.len() != 1 {
        return Err("overlay payload must be 1 byte");
    }
    Ok(payload[0])
}

/// Builds the system-update frame: `[opcode][u16 seconds]`.
pub fn encode_system_update(seconds: u16) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_SYSTEM_UPDATE);
    w.write_u16(seconds);
    w.into_bytes()
}

/// Builds the walk frame: `[opcode][x u16][y u16][run u8]`.
pub fn encode_walk(x: u16, y: u16, run: bool) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_WALK);
    w.write_u16(x);
    w.write_u16(y);
    w.write_u8(u8::from(run));
    w.into_bytes()
}

/// Decodes a walk payload (`[x u16][y u16][run u8]`).
pub fn decode_walk(payload: &[u8]) -> Result<(u16, u16, bool), &'static str> {
    if payload.len() != 5 {
        return Err("walk payload must be 5 bytes");
    }
    let mut r = super::buffer::PacketReader::new(payload);
    let x = r.read_u16().map_err(|_| "x")?;
    let y = r.read_u16().map_err(|_| "y")?;
    let run = r.read_u8().map_err(|_| "run")? != 0;
    Ok((x, y, run))
}

/// Builds the chat frame: `[opcode][jagstr10]`.
pub fn encode_chat(text: &str) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_CHAT);
    w.write_jagstr10(text);
    w.into_bytes()
}

/// Decodes a chat payload (jagstr10).
pub fn decode_chat(payload: &[u8]) -> Result<String, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    r.read_jagstr10().map_err(|_| "jagstr")
}

/// Builds the attack-NPC frame: `[opcode][index u16]`.
pub fn encode_attack_npc(index: u16) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_ATTACK_NPC);
    w.write_u16(index);
    w.into_bytes()
}

/// Decodes an attack-NPC payload.
pub fn decode_attack_npc(payload: &[u8]) -> Result<u16, &'static str> {
    if payload.len() != 2 {
        return Err("attack payload must be 2 bytes");
    }
    Ok(u16::from_be_bytes([payload[0], payload[1]]))
}

/// Builds the region frame: `[opcode][x u16][y u16][plane u8]`.
pub fn encode_region(x: u16, y: u16, plane: u8) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_REGION);
    w.write_u16(x);
    w.write_u16(y);
    w.write_u8(plane);
    w.into_bytes()
}

/// Builds the player-position frame: `[opcode][x u16][y u16][plane u8]`.
pub fn encode_player_pos(x: u16, y: u16, plane: u8) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_PLAYER_POS);
    w.write_u16(x);
    w.write_u16(y);
    w.write_u8(plane);
    w.into_bytes()
}

/// Authoritative generation-bound NPC hits. Opcodes 136/137 are reserved for quests.
pub const OPCODE_NPC_HIT: u8 = 138;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcHit {
    pub index: u16,
    pub npc_id: u16,
    pub generation: u64,
    pub serial: u64,
    pub x: u16,
    pub y: u16,
    pub plane: u8,
    pub primary: (u8, u8),
    pub secondary: Option<(u8, u8)>,
    pub health: u8,
}
impl NpcHit {
    pub fn frame(self) -> Vec<u8> {
        let mut b = vec![OPCODE_NPC_HIT];
        b.extend(self.index.to_be_bytes());
        b.extend(self.npc_id.to_be_bytes());
        b.extend(self.generation.to_be_bytes());
        b.extend(self.serial.to_be_bytes());
        b.extend(self.x.to_be_bytes());
        b.extend(self.y.to_be_bytes());
        b.extend([
            self.plane,
            self.primary.0,
            self.primary.1,
            self.health,
            u8::from(self.secondary.is_some()),
        ]);
        if let Some((damage, kind)) = self.secondary {
            b.extend([damage, kind]);
        }
        b
    }
    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() < 29
            || b[24] > 3
            || b[26] > 2
            || b[28] > 1
            || b.len() != 29 + usize::from(b[28]) * 2
        {
            return None;
        }
        let hit = Self {
            index: u16::from_be_bytes(b[0..2].try_into().ok()?),
            npc_id: u16::from_be_bytes(b[2..4].try_into().ok()?),
            generation: u64::from_be_bytes(b[4..12].try_into().ok()?),
            serial: u64::from_be_bytes(b[12..20].try_into().ok()?),
            x: u16::from_be_bytes(b[20..22].try_into().ok()?),
            y: u16::from_be_bytes(b[22..24].try_into().ok()?),
            plane: b[24],
            primary: (b[25], b[26]),
            health: b[27],
            secondary: if b[28] == 1 {
                Some((b[29], b[30]))
            } else {
                None
            },
        };
        if hit.secondary.is_some_and(|(_, kind)| kind > 2) {
            return None;
        }
        Some(hit)
    }
}

/// Internal world-to-RT4-session notification, never a revision-530 opcode.
pub const OPCODE_NPC_SPEECH: u8 = 144;

/// An explicit forced-chat request bound to one NPC life and source location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcSpeech {
    pub index: u16,
    pub npc_id: u16,
    pub generation: u64,
    pub x: u16,
    pub y: u16,
    pub plane: u8,
    pub text: String,
}
impl NpcSpeech {
    pub fn valid(&self) -> bool {
        self.index < 32767
            && self.npc_id < 16384
            && self.plane <= 3
            && self.text.chars().count() <= 80
            && !self.text.chars().any(char::is_control)
    }

    pub fn frame(&self) -> Vec<u8> {
        let mut b = vec![OPCODE_NPC_SPEECH];
        b.extend(self.index.to_be_bytes());
        b.extend(self.npc_id.to_be_bytes());
        b.extend(self.generation.to_be_bytes());
        b.extend(self.x.to_be_bytes());
        b.extend(self.y.to_be_bytes());
        b.push(self.plane);
        b.extend(self.text.as_bytes());
        b
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        if !(17..=337).contains(&b.len()) {
            return None;
        }
        let speech = Self {
            index: u16::from_be_bytes(b[0..2].try_into().ok()?),
            npc_id: u16::from_be_bytes(b[2..4].try_into().ok()?),
            generation: u64::from_be_bytes(b[4..12].try_into().ok()?),
            x: u16::from_be_bytes(b[12..14].try_into().ok()?),
            y: u16::from_be_bytes(b[14..16].try_into().ok()?),
            plane: b[16],
            text: std::str::from_utf8(&b[17..]).ok()?.into(),
        };
        speech.valid().then_some(speech)
    }
}

/// Explicit native NPC action packet.
pub const OPCODE_NPC_SEQUENCE: u8 = 133;

/// Explicit NPC action; generation identifies the life before a death transition.
/// Delay is measured in 20 ms client cycles; 65535 clears the action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcSequence {
    pub index: u16,
    pub npc_id: u16,
    pub generation: u64,
    pub sequence: u16,
    pub delay: u8,
    pub x: u16,
    pub y: u16,
    pub plane: u8,
    pub death: bool,
}
impl NpcSequence {
    pub fn frame(self) -> Vec<u8> {
        let mut frame = vec![OPCODE_NPC_SEQUENCE];
        frame.extend(self.index.to_be_bytes());
        frame.extend(self.npc_id.to_be_bytes());
        frame.extend(self.generation.to_be_bytes());
        frame.extend(self.sequence.to_be_bytes());
        frame.push(self.delay);
        frame.extend(self.x.to_be_bytes());
        frame.extend(self.y.to_be_bytes());
        frame.extend([self.plane, u8::from(self.death)]);
        frame
    }

    pub fn decode(payload: &[u8]) -> Option<Self> {
        let bytes: &[u8; 21] = payload.try_into().ok()?;
        if bytes[19] > 3 || bytes[20] > 1 {
            return None;
        }
        Some(Self {
            index: u16::from_be_bytes(bytes[0..2].try_into().ok()?),
            npc_id: u16::from_be_bytes(bytes[2..4].try_into().ok()?),
            generation: u64::from_be_bytes(bytes[4..12].try_into().ok()?),
            sequence: u16::from_be_bytes(bytes[12..14].try_into().ok()?),
            delay: bytes[14],
            x: u16::from_be_bytes(bytes[15..17].try_into().ok()?),
            y: u16::from_be_bytes(bytes[17..19].try_into().ok()?),
            plane: bytes[19],
            death: bytes[20] == 1,
        })
    }
}

#[test]
fn npc_sequence_round_trip_and_strict_validation() {
    let action = NpcSequence {
        index: 65534,
        npc_id: 7133,
        generation: u64::MAX - 1,
        sequence: 8756,
        delay: 255,
        x: 32768,
        y: 65535,
        plane: 3,
        death: true,
    };
    let frame = action.frame();
    assert_eq!(frame[0], OPCODE_NPC_SEQUENCE);
    assert_eq!(frame.len(), 22);
    assert_eq!(NpcSequence::decode(&frame[1..]), Some(action));
    for length in 0..21 {
        assert_eq!(NpcSequence::decode(&frame[1..=length]), None);
    }
    let mut extended = frame[1..].to_vec();
    extended.push(0);
    assert_eq!(NpcSequence::decode(&extended), None);
    for (offset, value) in [(19, 4), (19, 255), (20, 2), (20, 255)] {
        let mut invalid = frame[1..].to_vec();
        invalid[offset] = value;
        assert_eq!(NpcSequence::decode(&invalid), None);
    }
    let clear = NpcSequence {
        sequence: u16::MAX,
        death: false,
        ..action
    };
    assert_eq!(NpcSequence::decode(&clear.frame()[1..]), Some(clear));
}

/// One NPC as seen on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcView {
    pub index: u16,
    pub npc_id: u16,
    pub x: u16,
    pub y: u16,
    pub plane: u8,
    /// HP scaled to 0..100 (rounded up, min 1 while alive).
    pub hp_pct: u8,
    /// 1 when left-click opens a conversation / shop instead of attacking.
    pub talkable: u8,
}

fn encode_npc_into(w: &mut super::buffer::PacketWriter, npc: &NpcView) {
    w.write_u16(npc.index);
    w.write_u16(npc.npc_id);
    w.write_u16(npc.x);
    w.write_u16(npc.y);
    w.write_u8(npc.plane);
    w.write_u8(npc.hp_pct);
    w.write_u8(npc.talkable);
}

fn decode_npc_view(r: &mut super::buffer::PacketReader) -> Result<NpcView, &'static str> {
    Ok(NpcView {
        index: r.read_u16().map_err(|_| "index")?,
        npc_id: r.read_u16().map_err(|_| "npc_id")?,
        x: r.read_u16().map_err(|_| "x")?,
        y: r.read_u16().map_err(|_| "y")?,
        plane: r.read_u8().map_err(|_| "plane")?,
        hp_pct: r.read_u8().map_err(|_| "hp")?,
        talkable: r.read_u8().unwrap_or(0),
    })
}

/// Builds the NPC list frame: `[opcode][count u16]` + per NPC records.
pub fn encode_npc_list(npcs: &[NpcView]) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_NPC_LIST);
    w.write_u16(npcs.len() as u16);
    for npc in npcs {
        encode_npc_into(&mut w, npc);
    }
    w.into_bytes()
}

/// Decodes an NPC list payload (after the opcode byte).
pub fn decode_npc_list(payload: &[u8]) -> Result<Vec<NpcView>, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let count = r.read_u16().map_err(|_| "count")? as usize;
    let mut npcs = Vec::with_capacity(count);
    for _ in 0..count {
        npcs.push(decode_npc_view(&mut r)?);
    }
    Ok(npcs)
}

/// Builds the single-NPC update frame: `[opcode][index u16][npc_id u16]
/// [x u16][y u16][plane u8][hp u8]`.
pub fn encode_npc_update(npc: &NpcView) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_NPC_UPDATE);
    encode_npc_into(&mut w, npc);
    w.into_bytes()
}

/// Decodes an NPC update payload.
pub fn decode_npc_update(payload: &[u8]) -> Result<NpcView, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    decode_npc_view(&mut r)
}

/// Builds the NPC remove frame: `[opcode][index u16]`.
pub fn encode_npc_remove(index: u16) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_NPC_REMOVE);
    w.write_u16(index);
    w.into_bytes()
}

/// Decodes an NPC remove payload.
pub fn decode_npc_remove(payload: &[u8]) -> Result<u16, &'static str> {
    if payload.len() != 2 {
        return Err("remove payload must be 2 bytes");
    }
    Ok(u16::from_be_bytes([payload[0], payload[1]]))
}

/// One ground item as seen on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroundItemView {
    pub x: u16,
    pub y: u16,
    pub plane: u8,
    pub item_id: u16,
    pub amount: u32,
}

fn encode_ground_item_into(w: &mut super::buffer::PacketWriter, item: &GroundItemView) {
    w.write_u16(item.x);
    w.write_u16(item.y);
    w.write_u8(item.plane);
    w.write_u16(item.item_id);
    w.write_u32(item.amount);
}

fn decode_ground_item_view(
    r: &mut super::buffer::PacketReader,
) -> Result<GroundItemView, &'static str> {
    Ok(GroundItemView {
        x: r.read_u16().map_err(|_| "x")?,
        y: r.read_u16().map_err(|_| "y")?,
        plane: r.read_u8().map_err(|_| "plane")?,
        item_id: r.read_u16().map_err(|_| "item_id")?,
        amount: r.read_u32().map_err(|_| "amount")?,
    })
}

/// Builds the ground-item list frame: `[opcode][count u16]` + per-item records.
pub fn encode_ground_item_list(items: &[GroundItemView]) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_GROUND_ITEM_LIST);
    w.write_u16(items.len() as u16);
    for item in items {
        encode_ground_item_into(&mut w, item);
    }
    w.into_bytes()
}

/// Decodes a ground-item list payload (after the opcode byte).
pub fn decode_ground_item_list(payload: &[u8]) -> Result<Vec<GroundItemView>, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let count = r.read_u16().map_err(|_| "count")? as usize;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(decode_ground_item_view(&mut r)?);
    }
    Ok(items)
}

/// Builds the single ground-item spawn frame: `[opcode][x u16][y u16]
/// [plane u8][item_id u16][amount u32]`.
pub fn encode_ground_item_spawn(item: &GroundItemView) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_GROUND_ITEM_SPAWN);
    encode_ground_item_into(&mut w, item);
    w.into_bytes()
}

/// Decodes a ground-item spawn payload.
pub fn decode_ground_item_spawn(payload: &[u8]) -> Result<GroundItemView, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    decode_ground_item_view(&mut r)
}

/// Builds the ground-item remove frame: `[opcode][x u16][y u16][item_id u16]`.
pub fn encode_ground_item_remove(x: u16, y: u16, item_id: u16) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_GROUND_ITEM_REMOVE);
    w.write_u16(x);
    w.write_u16(y);
    w.write_u16(item_id);
    w.into_bytes()
}

/// Decodes a ground-item remove payload: `(x, y, item_id)`.
pub fn decode_ground_item_remove(payload: &[u8]) -> Result<(u16, u16, u16), &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let x = r.read_u16().map_err(|_| "x")?;
    let y = r.read_u16().map_err(|_| "y")?;
    let item_id = r.read_u16().map_err(|_| "item_id")?;
    Ok((x, y, item_id))
}

/// Builds the pickup frame: `[opcode][x u16][y u16][item_id u16]`.
pub fn encode_pickup(x: u16, y: u16, item_id: u16) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_PICKUP);
    w.write_u16(x);
    w.write_u16(y);
    w.write_u16(item_id);
    w.into_bytes()
}

/// Decodes a pickup payload: `(x, y, item_id)`.
pub fn decode_pickup(payload: &[u8]) -> Result<(u16, u16, u16), &'static str> {
    decode_ground_item_remove(payload)
}

/// One inventory/equipment slot as seen on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvItemView {
    pub slot: u8,
    pub item_id: u16,
    pub amount: u32,
    pub name: String,
}

fn encode_inv_item_into(w: &mut super::buffer::PacketWriter, item: &InvItemView) {
    w.write_u8(item.slot);
    w.write_u16(item.item_id);
    w.write_u32(item.amount);
    w.write_jagstr10(&item.name);
}

fn decode_inv_item(r: &mut super::buffer::PacketReader) -> Result<InvItemView, &'static str> {
    Ok(InvItemView {
        slot: r.read_u8().map_err(|_| "slot")?,
        item_id: r.read_u16().map_err(|_| "item_id")?,
        amount: r.read_u32().map_err(|_| "amount")?,
        name: r.read_jagstr10().map_err(|_| "name")?,
    })
}

fn encode_inv_list(opcode: u8, items: &[InvItemView]) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(opcode);
    w.write_u8(items.len() as u8);
    for item in items {
        encode_inv_item_into(&mut w, item);
    }
    w.into_bytes()
}

fn decode_inv_list(payload: &[u8]) -> Result<Vec<InvItemView>, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let count = r.read_u8().map_err(|_| "count")? as usize;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(decode_inv_item(&mut r)?);
    }
    Ok(items)
}

/// Builds the inventory frame (`[opcode][count u8]` + records).
pub fn encode_inventory(items: &[InvItemView]) -> Vec<u8> {
    encode_inv_list(OPCODE_INVENTORY, items)
}

/// Decodes an inventory payload (after the opcode byte).
pub fn decode_inventory(payload: &[u8]) -> Result<Vec<InvItemView>, &'static str> {
    decode_inv_list(payload)
}

/// Builds the equipment frame (same layout as the inventory frame).
pub fn encode_equipment(items: &[InvItemView]) -> Vec<u8> {
    encode_inv_list(OPCODE_EQUIPMENT, items)
}

/// Decodes an equipment payload.
pub fn decode_equipment(payload: &[u8]) -> Result<Vec<InvItemView>, &'static str> {
    decode_inv_list(payload)
}

/// Builds the item-action frame: `[opcode][slot u8][action u8]`.
pub fn encode_item_action(slot: u8, action: u8) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_ITEM_ACTION);
    w.write_u8(slot);
    w.write_u8(action);
    w.into_bytes()
}

/// Decodes an item-action payload: `(slot, action)`.
pub fn decode_item_action(payload: &[u8]) -> Result<(u8, u8), &'static str> {
    if payload.len() != 2 {
        return Err("item action payload must be 2 bytes");
    }
    Ok((payload[0], payload[1]))
}

/// Builds an item-on-item frame: `[opcode][used u8][target u8]`.
pub fn encode_use_item_on_item(used: u8, target: u8) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_USE_ITEM_ON_ITEM);
    w.write_u8(used);
    w.write_u8(target);
    w.into_bytes()
}

/// Decodes an item-on-item payload: `(used, target)`.
pub fn decode_use_item_on_item(payload: &[u8]) -> Result<(u8, u8), &'static str> {
    if payload.len() != 2 {
        return Err("item-on-item payload must be 2 bytes");
    }
    Ok((payload[0], payload[1]))
}

// ---- bank ------------------------------------------------------------------

/// Builds the bank frame (same per-item layout as the inventory frame).
pub fn encode_bank(items: &[InvItemView]) -> Vec<u8> {
    encode_inv_list(OPCODE_BANK, items)
}

/// Decodes a bank payload.
pub fn decode_bank(payload: &[u8]) -> Result<Vec<InvItemView>, &'static str> {
    decode_inv_list(payload)
}

/// Builds the bank-action frame: `[opcode][slot u8][action u8]`.
pub fn encode_bank_action(slot: u8, action: u8) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_BANK_ACTION);
    w.write_u8(slot);
    w.write_u8(action);
    w.into_bytes()
}

/// Decodes a bank-action payload: `(slot, action)`.
pub fn decode_bank_action(payload: &[u8]) -> Result<(u8, u8), &'static str> {
    if payload.len() != 2 {
        return Err("bank action payload must be 2 bytes");
    }
    Ok((payload[0], payload[1]))
}

// ---- dialogue ----------------------------------------------------------------

/// One NPC dialogue frame as seen by the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogueView {
    /// The NPC speaking (0 = the player narrates).
    pub npc_index: u16,
    pub name: String,
    pub line: String,
    /// Up to 4 clickable answers (empty when the line is a plain message;
    /// the client closes the box on any click).
    pub options: Vec<String>,
}

impl DialogueView {
    /// A plain one-line NPC speech with no options.
    pub fn npc(npc_index: u16, name: &str, line: &str) -> Self {
        Self {
            npc_index,
            name: name.to_string(),
            line: line.to_string(),
            options: Vec::new(),
        }
    }
}

/// Builds the dialogue frame:
/// `[opcode][npc_index u16][name jagstr10][line jagstr10][options u8][jagstr10]*`.
pub fn encode_dialogue(view: &DialogueView) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_DIALOGUE);
    w.write_u16(view.npc_index);
    w.write_jagstr10(&view.name);
    w.write_jagstr10(&view.line);
    w.write_u8(view.options.len() as u8);
    for option in &view.options {
        w.write_jagstr10(option);
    }
    w.into_bytes()
}

/// Decodes a dialogue payload.
pub fn decode_dialogue(payload: &[u8]) -> Result<DialogueView, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let npc_index = r.read_u16().map_err(|_| "npc_index")?;
    let name = r.read_jagstr10().map_err(|_| "name")?;
    let line = r.read_jagstr10().map_err(|_| "line")?;
    let count = r.read_u8().map_err(|_| "count")? as usize;
    let mut options = Vec::with_capacity(count.min(8));
    for _ in 0..count {
        options.push(r.read_jagstr10().map_err(|_| "option")?);
    }
    Ok(DialogueView {
        npc_index,
        name,
        line,
        options,
    })
}

/// Builds the dialogue-choice frame: `[opcode][option u8]`.
pub fn encode_dialogue_choice(option: u8) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_DIALOGUE_CHOICE);
    w.write_u8(option);
    w.into_bytes()
}

/// Decodes a dialogue-choice payload.
pub fn decode_dialogue_choice(payload: &[u8]) -> Result<u8, &'static str> {
    match payload.first() {
        Some(option) => Ok(*option),
        None => Err("empty dialogue choice"),
    }
}

// ---- shops -------------------------------------------------------------------

/// One shop entry as seen on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopEntryView {
    pub item_id: u16,
    pub amount: u32,
    /// Price in coins for one unit.
    pub price: u32,
    pub name: String,
}

/// Builds the shop frame:
/// `[opcode][npc_index u16][count u8]` + per entry
/// `[item u16][amount u32][price u32][name jagstr10]`.
pub fn encode_shop(npc_index: u16, entries: &[ShopEntryView]) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_SHOP);
    w.write_u16(npc_index);
    w.write_u8(entries.len() as u8);
    for entry in entries {
        w.write_u16(entry.item_id);
        w.write_u32(entry.amount);
        w.write_u32(entry.price);
        w.write_jagstr10(&entry.name);
    }
    w.into_bytes()
}

/// Decodes a shop payload: `(npc_index, entries)`.
pub fn decode_shop(payload: &[u8]) -> Result<(u16, Vec<ShopEntryView>), &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let npc_index = r.read_u16().map_err(|_| "npc_index")?;
    let count = r.read_u8().map_err(|_| "count")? as usize;
    let mut entries = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        entries.push(ShopEntryView {
            item_id: r.read_u16().map_err(|_| "item_id")?,
            amount: r.read_u32().map_err(|_| "amount")?,
            price: r.read_u32().map_err(|_| "price")?,
            name: r.read_jagstr10().map_err(|_| "name")?,
        });
    }
    Ok((npc_index, entries))
}

/// Builds the shop-action frame: `[opcode][npc u16][item u16][amount u32][buy u8]`.
pub fn encode_shop_action(npc_index: u16, item: u16, amount: u32, buy: bool) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_SHOP_ACTION);
    w.write_u16(npc_index);
    w.write_u16(item);
    w.write_u32(amount);
    w.write_u8(u8::from(buy));
    w.into_bytes()
}

/// Decodes a shop-action payload: `(npc_index, item, amount, buy)`.
pub fn decode_shop_action(payload: &[u8]) -> Result<(u16, u16, u32, bool), &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let npc_index = r.read_u16().map_err(|_| "npc_index")?;
    let item = r.read_u16().map_err(|_| "item")?;
    let amount = r.read_u32().map_err(|_| "amount")?;
    let buy = r.read_u8().map_err(|_| "buy")? != 0;
    Ok((npc_index, item, amount, buy))
}

// ---- player trade ------------------------------------------------------------

/// Client → server: request a trade with another player. Payload `[name jagstr10]`.
pub const OPCODE_TRADE_REQUEST: u8 = 94;
/// Client → server: trade action. Payload `[action u8][index u8][amount u32]`.
pub const OPCODE_TRADE_ACTION: u8 = 95;
/// Server → client: incoming trade request. Payload `[from jagstr10]`.
pub const OPCODE_TRADE_REQUEST_IN: u8 = 96;
/// Server → client: full trade state.
pub const OPCODE_TRADE_UPDATE: u8 = 97;
/// Server → client: the trade ended (completed or cancelled).
pub const OPCODE_TRADE_CLOSE: u8 = 98;

/// Trade actions for [`OPCODE_TRADE_ACTION`].
#[allow(dead_code)]
pub mod trade_action {
    /// Offer an inventory slot: `index` = slot, `amount` = units.
    pub const OFFER: u8 = 0;
    /// Remove one offer row: `index` = offer row.
    pub const REMOVE: u8 = 1;
    /// Accept on the first screen.
    pub const ACCEPT: u8 = 2;
    /// Confirm on the second screen.
    pub const CONFIRM: u8 = 3;
    /// Cancel the trade.
    pub const DECLINE: u8 = 4;
    /// Accept the pending request from the partner.
    pub const ACCEPT_REQUEST: u8 = 5;
    /// Decline the pending request.
    pub const DECLINE_REQUEST: u8 = 6;
}

/// One item row in a trade offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeItemView {
    pub item_id: u16,
    pub amount: u32,
    pub name: String,
}

/// The trade screen state for one player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeView {
    /// 0 = offer screen, 1 = confirm screen.
    pub stage: u8,
    pub partner: String,
    pub my_offers: Vec<TradeItemView>,
    pub their_offers: Vec<TradeItemView>,
    pub my_accepted: bool,
    pub their_accepted: bool,
}

/// Builds a trade-request frame: `[opcode][name jagstr10]`.
pub fn encode_trade_request(name: &str) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_TRADE_REQUEST);
    w.write_jagstr10(name);
    w.into_bytes()
}

/// Decodes a trade-request name.
pub fn decode_trade_request(payload: &[u8]) -> Result<String, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    r.read_jagstr10().map_err(|_| "name")
}

/// Builds a trade-action frame: `[opcode][action u8][index u8][amount u32]`.
pub fn encode_trade_action(action: u8, index: u8, amount: u32) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_TRADE_ACTION);
    w.write_u8(action);
    w.write_u8(index);
    w.write_u32(amount);
    w.into_bytes()
}

/// Decodes a trade action: `(action, index, amount)`.
pub fn decode_trade_action(payload: &[u8]) -> Result<(u8, u8, u32), &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let action = r.read_u8().map_err(|_| "action")?;
    let index = r.read_u8().map_err(|_| "index")?;
    let amount = r.read_u32().map_err(|_| "amount")?;
    Ok((action, index, amount))
}

/// Builds an incoming-request frame: `[opcode][from jagstr10]`.
pub fn encode_trade_request_in(from: &str) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_TRADE_REQUEST_IN);
    w.write_jagstr10(from);
    w.into_bytes()
}

/// Decodes an incoming-request name.
pub fn decode_trade_request_in(payload: &[u8]) -> Result<String, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    r.read_jagstr10().map_err(|_| "from")
}

fn write_trade_items(w: &mut super::buffer::PacketWriter, items: &[TradeItemView]) {
    w.write_u8(items.len().min(255) as u8);
    for item in items.iter().take(255) {
        w.write_u16(item.item_id);
        w.write_u32(item.amount);
        w.write_jagstr10(&item.name);
    }
}

/// Builds a trade-state frame:
/// `[opcode][stage][partner jagstr][my items][their items][my accept][their accept]`.
pub fn encode_trade_update(view: &TradeView) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_TRADE_UPDATE);
    w.write_u8(view.stage);
    w.write_jagstr10(&view.partner);
    write_trade_items(&mut w, &view.my_offers);
    write_trade_items(&mut w, &view.their_offers);
    w.write_u8(u8::from(view.my_accepted));
    w.write_u8(u8::from(view.their_accepted));
    w.into_bytes()
}

fn read_trade_items(
    r: &mut super::buffer::PacketReader<'_>,
) -> Result<Vec<TradeItemView>, &'static str> {
    let count = r.read_u8().map_err(|_| "count")? as usize;
    let mut items = Vec::with_capacity(count.min(255));
    for _ in 0..count {
        items.push(TradeItemView {
            item_id: r.read_u16().map_err(|_| "item_id")?,
            amount: r.read_u32().map_err(|_| "amount")?,
            name: r.read_jagstr10().map_err(|_| "name")?,
        });
    }
    Ok(items)
}

/// Decodes a trade-state frame.
pub fn decode_trade_update(payload: &[u8]) -> Result<TradeView, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let stage = r.read_u8().map_err(|_| "stage")?;
    let partner = r.read_jagstr10().map_err(|_| "partner")?;
    let my_offers = read_trade_items(&mut r)?;
    let their_offers = read_trade_items(&mut r)?;
    let my_accepted = r.read_u8().map_err(|_| "my_accepted")? != 0;
    let their_accepted = r.read_u8().map_err(|_| "their_accepted")? != 0;
    Ok(TradeView {
        stage,
        partner,
        my_offers,
        their_offers,
        my_accepted,
        their_accepted,
    })
}

/// Builds the trade-close frame: `[opcode]`.
pub fn encode_trade_close() -> Vec<u8> {
    vec![OPCODE_TRADE_CLOSE]
}

// ---- quests ------------------------------------------------------------------

/// One quest row as seen on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestView {
    pub quest: u8,
    /// 0 = not started, 1..=99 = progress stage, 100 = complete.
    pub stage: u8,
    pub name: String,
}

/// Builds the quest list frame:
/// `[opcode][count u8]` + per quest `[quest u8][stage u8][name jagstr10]`.
pub fn encode_quest_list(quests: &[QuestView]) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_QUEST_LIST);
    w.write_u8(quests.len() as u8);
    for quest in quests {
        w.write_u8(quest.quest);
        w.write_u8(quest.stage);
        w.write_jagstr10(&quest.name);
    }
    w.into_bytes()
}

/// Decodes a quest list payload.
pub fn decode_quest_list(payload: &[u8]) -> Result<Vec<QuestView>, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let count = r.read_u8().map_err(|_| "count")? as usize;
    let mut quests = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        quests.push(QuestView {
            quest: r.read_u8().map_err(|_| "quest")?,
            stage: r.read_u8().map_err(|_| "stage")?,
            name: r.read_jagstr10().map_err(|_| "name")?,
        });
    }
    Ok(quests)
}

/// One interactive world object as seen on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectView {
    pub x: u16,
    pub y: u16,
    pub plane: u8,
    pub obj_id: u16,
    /// 1 while the object is depleted (stump / empty rock).
    pub depleted: u8,
}

fn encode_object_into(w: &mut super::buffer::PacketWriter, obj: &ObjectView) {
    w.write_u16(obj.x);
    w.write_u16(obj.y);
    w.write_u8(obj.plane);
    w.write_u16(obj.obj_id);
    w.write_u8(obj.depleted);
}

fn decode_object_view(r: &mut super::buffer::PacketReader) -> Result<ObjectView, &'static str> {
    Ok(ObjectView {
        x: r.read_u16().map_err(|_| "x")?,
        y: r.read_u16().map_err(|_| "y")?,
        plane: r.read_u8().map_err(|_| "plane")?,
        obj_id: r.read_u16().map_err(|_| "obj_id")?,
        depleted: r.read_u8().map_err(|_| "depleted")?,
    })
}

/// Builds the object list frame: `[opcode][count u16]` + per-object records.
pub fn encode_object_list(objects: &[ObjectView]) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_OBJECTS);
    w.write_u16(objects.len() as u16);
    for obj in objects {
        encode_object_into(&mut w, obj);
    }
    w.into_bytes()
}

/// Decodes an object list payload (after the opcode byte).
pub fn decode_object_list(payload: &[u8]) -> Result<Vec<ObjectView>, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    let count = r.read_u16().map_err(|_| "count")? as usize;
    let mut objects = Vec::with_capacity(count);
    for _ in 0..count {
        objects.push(decode_object_view(&mut r)?);
    }
    Ok(objects)
}

/// Builds the single-object update frame.
pub fn encode_object_update(obj: &ObjectView) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_OBJECT_UPDATE);
    encode_object_into(&mut w, obj);
    w.into_bytes()
}

/// Decodes an object update payload.
pub fn decode_object_update(payload: &[u8]) -> Result<ObjectView, &'static str> {
    let mut r = super::buffer::PacketReader::new(payload);
    decode_object_view(&mut r)
}

/// Builds the object-action frame: `[opcode][x u16][y u16]`.
pub fn encode_object_action(x: u16, y: u16) -> Vec<u8> {
    let mut w = super::buffer::PacketWriter::new();
    w.write_u8(OPCODE_OBJECT_ACTION);
    w.write_u16(x);
    w.write_u16(y);
    w.into_bytes()
}

/// Decodes an object-action payload: `(x, y)`.
pub fn decode_object_action(payload: &[u8]) -> Result<(u16, u16), &'static str> {
    if payload.len() != 4 {
        return Err("object action payload must be 4 bytes");
    }
    let mut r = super::buffer::PacketReader::new(payload);
    let x = r.read_u16().map_err(|_| "x")?;
    let y = r.read_u16().map_err(|_| "y")?;
    Ok((x, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::PacketReader;

    #[test]
    fn message_frame_layout() {
        let bytes = encode_message("hi");
        assert_eq!(bytes, vec![OPCODE_MESSAGE, b'h', b'i', 10]);
    }

    #[test]
    fn skill_frame_round_trip() {
        let bytes = encode_skill_update(skill_id::STRENGTH, 99, 13_034_431);
        let mut r = PacketReader::new(&bytes);
        assert_eq!(r.read_u8().unwrap(), OPCODE_SKILLS);
        assert_eq!(r.read_u8().unwrap(), skill_id::STRENGTH as u8);
        assert_eq!(r.read_u8().unwrap(), 99);
        assert_eq!(r.read_i32().unwrap(), 13_034_431);
    }

    #[test]
    fn small_frames() {
        assert_eq!(encode_logout(), vec![OPCODE_LOGOUT]);
        let energy = encode_run_energy(100);
        assert_eq!(energy, vec![OPCODE_RUN_ENERGY, 100]);
        let sysupd = encode_system_update(600);
        assert_eq!(sysupd, vec![OPCODE_SYSTEM_UPDATE, 0x02, 0x58]);
    }

    #[test]
    fn skill_count_matches_530() {
        // 24 skills in rev 530 (Summoning present)
        assert_eq!(skill_id::COUNT, 24);
        assert_eq!(skill_id::SUMMONING, 23);
    }

    #[test]
    fn walk_round_trip() {
        let frame = encode_walk(3222, 3218, true);
        assert_eq!(frame[0], OPCODE_WALK);
        let (x, y, run) = decode_walk(&frame[1..]).unwrap();
        assert_eq!((x, y, run), (3222, 3218, true));
        assert!(decode_walk(&[1, 2, 3]).is_err());
    }

    #[test]
    fn nearby_excludes_controls_and_rejects_bad_frames() {
        let mut player = NearbyPlayer {
            name: "guide".into(),
            x: 123,
            y: 456,
            plane: 2,
            design: CharacterDesign {
                one_button: true,
                gender: 1,
                ..Default::default()
            },
        };
        let mut frame = encode_nearby(std::slice::from_ref(&player));
        player.design.one_button = false;
        assert_eq!(decode_nearby(&frame[1..]), Some(vec![player]));
        assert!(decode_nearby(&frame[1..frame.len() - 1]).is_none());
        *frame.last_mut().unwrap() = 255;
        assert!(decode_nearby(&frame[1..]).is_none());
        assert!(decode_speech(b"a\nhello\nextra").is_none());
    }

    #[test]
    fn chat_round_trip() {
        let frame = encode_chat("hello world");
        assert_eq!(frame[0], OPCODE_CHAT);
        assert_eq!(decode_chat(&frame[1..]).unwrap(), "hello world");
    }

    #[test]
    fn attack_npc_round_trip() {
        let frame = encode_attack_npc(9);
        assert_eq!(decode_attack_npc(&frame[1..]).unwrap(), 9);
    }

    #[test]
    fn trade_frames_round_trip() {
        let request = encode_trade_request("alice");
        assert_eq!(request[0], OPCODE_TRADE_REQUEST);
        assert_eq!(decode_trade_request(&request[1..]).unwrap(), "alice");

        let action = encode_trade_action(trade_action::OFFER, 3, 250);
        assert_eq!(action[0], OPCODE_TRADE_ACTION);
        assert_eq!(
            decode_trade_action(&action[1..]).unwrap(),
            (trade_action::OFFER, 3, 250)
        );

        let incoming = encode_trade_request_in("bob");
        assert_eq!(decode_trade_request_in(&incoming[1..]).unwrap(), "bob");

        let view = TradeView {
            stage: 1,
            partner: "bob".into(),
            my_offers: vec![TradeItemView {
                item_id: 995,
                amount: 100,
                name: "Coins".into(),
            }],
            their_offers: vec![TradeItemView {
                item_id: 1277,
                amount: 1,
                name: "Bronze sword".into(),
            }],
            my_accepted: true,
            their_accepted: false,
        };
        let frame = encode_trade_update(&view);
        assert_eq!(frame[0], OPCODE_TRADE_UPDATE);
        assert_eq!(decode_trade_update(&frame[1..]).unwrap(), view);
        assert_eq!(encode_trade_close(), vec![OPCODE_TRADE_CLOSE]);
    }

    #[test]
    fn region_and_pos_layout() {
        let region = encode_region(3222, 3218, 0);
        assert_eq!(region[0], OPCODE_REGION);
        let pos = encode_player_pos(3230, 3225, 2);
        assert_eq!(pos[0], OPCODE_PLAYER_POS);
        assert_eq!(pos, vec![OPCODE_PLAYER_POS, 0x0C, 0x9E, 0x0C, 0x99, 2]);
    }

    #[test]
    fn npc_list_round_trip() {
        let npcs = vec![
            NpcView {
                index: 1,
                npc_id: 1,
                x: 3218,
                y: 3242,
                plane: 0,
                hp_pct: 100,
                talkable: 0,
            },
            NpcView {
                index: 2,
                npc_id: 5,
                x: 3231,
                y: 3206,
                plane: 0,
                hp_pct: 43,
                talkable: 0,
            },
        ];
        let list = encode_npc_list(&npcs);
        assert_eq!(list[0], OPCODE_NPC_LIST);
        let decoded = decode_npc_list(&list[1..]).unwrap();
        assert_eq!(decoded, npcs);

        let update = encode_npc_update(&npcs[1]);
        assert_eq!(update[0], OPCODE_NPC_UPDATE);
        assert_eq!(decode_npc_update(&update[1..]).unwrap(), npcs[1]);

        let remove = encode_npc_remove(2);
        assert_eq!(remove[0], OPCODE_NPC_REMOVE);
        assert_eq!(decode_npc_remove(&remove[1..]).unwrap(), 2);
    }

    #[test]
    fn ground_item_frames_round_trip() {
        let items = vec![
            GroundItemView {
                x: 3222,
                y: 3218,
                plane: 0,
                item_id: 526,
                amount: 1,
            },
            GroundItemView {
                x: 3225,
                y: 3220,
                plane: 1,
                item_id: 995,
                amount: 42,
            },
        ];
        let list = encode_ground_item_list(&items);
        assert_eq!(list[0], OPCODE_GROUND_ITEM_LIST);
        assert_eq!(decode_ground_item_list(&list[1..]).unwrap(), items);

        let spawn = encode_ground_item_spawn(&items[1]);
        assert_eq!(spawn[0], OPCODE_GROUND_ITEM_SPAWN);
        assert_eq!(decode_ground_item_spawn(&spawn[1..]).unwrap(), items[1]);

        let remove = encode_ground_item_remove(3222, 3218, 526);
        assert_eq!(remove[0], OPCODE_GROUND_ITEM_REMOVE);
        assert_eq!(
            decode_ground_item_remove(&remove[1..]).unwrap(),
            (3222, 3218, 526)
        );

        let pickup = encode_pickup(3222, 3218, 526);
        assert_eq!(pickup[0], OPCODE_PICKUP);
        assert_eq!(decode_pickup(&pickup[1..]).unwrap(), (3222, 3218, 526));
        assert!(decode_pickup(&[1, 2, 3]).is_err());
    }

    #[test]
    fn inventory_frames_round_trip() {
        let items = vec![
            InvItemView {
                slot: 0,
                item_id: 1351,
                amount: 1,
                name: "Bronze axe".to_string(),
            },
            InvItemView {
                slot: 4,
                item_id: 995,
                amount: 250,
                name: "Coins".to_string(),
            },
        ];
        let inv = encode_inventory(&items);
        assert_eq!(inv[0], OPCODE_INVENTORY);
        assert_eq!(decode_inventory(&inv[1..]).unwrap(), items);

        let equip = encode_equipment(&items);
        assert_eq!(equip[0], OPCODE_EQUIPMENT);
        assert_eq!(decode_equipment(&equip[1..]).unwrap(), items);

        let action = encode_item_action(5, item_action::EQUIP);
        assert_eq!(action[0], OPCODE_ITEM_ACTION);
        assert_eq!(
            decode_item_action(&action[1..]).unwrap(),
            (5, item_action::EQUIP)
        );
        assert!(decode_item_action(&[0]).is_err());

        let use_on = encode_use_item_on_item(3, 7);
        assert_eq!(use_on[0], OPCODE_USE_ITEM_ON_ITEM);
        assert_eq!(decode_use_item_on_item(&use_on[1..]).unwrap(), (3, 7));
        assert!(decode_use_item_on_item(&[1]).is_err());
        assert_eq!(item_action::CLEAN, 12);
        assert_eq!(item_action::EXTINGUISH, 13);
        assert_eq!(item_action::CHECK, 14);
        assert_eq!(item_action::PREACH, 15);

        let overlay = encode_overlay(96);
        assert_eq!(overlay[0], OPCODE_OVERLAY);
        assert_eq!(decode_overlay(&overlay[1..]).unwrap(), 96);
        assert!(decode_overlay(&[]).is_err());
    }

    #[test]
    fn object_frames_round_trip() {
        let objects = vec![
            ObjectView {
                x: 3223,
                y: 3217,
                plane: 0,
                obj_id: 1276,
                depleted: 0,
            },
            ObjectView {
                x: 3210,
                y: 3230,
                plane: 0,
                obj_id: 316,
                depleted: 1,
            },
        ];
        let list = encode_object_list(&objects);
        assert_eq!(list[0], OPCODE_OBJECTS);
        assert_eq!(decode_object_list(&list[1..]).unwrap(), objects);

        let update = encode_object_update(&objects[1]);
        assert_eq!(update[0], OPCODE_OBJECT_UPDATE);
        assert_eq!(decode_object_update(&update[1..]).unwrap(), objects[1]);

        let action = encode_object_action(3223, 3217);
        assert_eq!(action[0], OPCODE_OBJECT_ACTION);
        assert_eq!(decode_object_action(&action[1..]).unwrap(), (3223, 3217));
        assert!(decode_object_action(&[1, 2]).is_err());
    }
}

/// Native Tears of Guthix scoreboard. Stream values are empty, blue, green.
pub const OPCODE_TEARS_VIEW: u8 = 134;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TearsView {
    pub active: bool,
    pub ticks: u16,
    pub tears: u16,
    pub streams: [u8; 9],
}
impl TearsView {
    pub fn frame(self) -> Vec<u8> {
        let mut out = vec![OPCODE_TEARS_VIEW, u8::from(self.active)];
        out.extend(self.ticks.to_be_bytes());
        out.extend(self.tears.to_be_bytes());
        out.extend(self.streams);
        out
    }
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() != 14 || data[0] > 1 || data[5..].iter().any(|&s| s > 2) {
            return None;
        }
        Some(Self {
            active: data[0] != 0,
            ticks: u16::from_be_bytes([data[1], data[2]]),
            tears: u16::from_be_bytes([data[3], data[4]]),
            streams: data[5..].try_into().ok()?,
        })
    }
}
#[cfg(test)]
mod tears_view_tests {
    use super::*;
    #[test]
    fn tears_view_exact_and_strict() {
        let view = TearsView {
            active: true,
            ticks: 58,
            tears: 12,
            streams: [0, 1, 2, 0, 1, 2, 0, 1, 2],
        };
        let frame = view.frame();
        assert_eq!(frame.len(), 15);
        assert_eq!(TearsView::decode(&frame[1..]), Some(view));
        assert!(TearsView::decode(&frame[1..14]).is_none());
        let mut bad = frame[1..].to_vec();
        bad.push(0);
        assert!(TearsView::decode(&bad).is_none());
        bad = frame[1..].to_vec();
        bad[0] = 2;
        assert!(TearsView::decode(&bad).is_none());
        bad = frame[1..].to_vec();
        bad[8] = 3;
        assert!(TearsView::decode(&bad).is_none());
    }
}

/// Private quest journal snapshot, independent of source client varbits.
pub const OPCODE_GOLEM_VIEW: u8 = 135;
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GolemView {
    pub clay_used: u8,
    /// Letter, notes, placed, initialized, door, demon, gems, in that order.
    pub flags: u8,
    pub rotations: [u8; 4],
}
impl GolemView {
    pub fn encode(self) -> Vec<u8> {
        let rotations = self
            .rotations
            .iter()
            .enumerate()
            .fold(0, |v, (i, r)| v | ((r & 1) << i));
        vec![
            OPCODE_GOLEM_VIEW,
            self.clay_used.min(4),
            self.flags & 127,
            rotations,
        ]
    }
    pub fn decode(payload: &[u8]) -> Option<Self> {
        if payload.len() != 3 || payload[0] > 4 || payload[1] > 127 || payload[2] > 15 {
            return None;
        }
        Some(Self {
            clay_used: payload[0],
            flags: payload[1],
            rotations: std::array::from_fn(|i| (payload[2] >> i) & 1),
        })
    }
}
#[cfg(test)]
mod golem_view_tests {
    use super::*;
    #[test]
    fn golem_view_strict_roundtrip() {
        let v = GolemView {
            clay_used: 4,
            flags: 127,
            rotations: [1, 1, 0, 0],
        };
        assert_eq!(GolemView::decode(&v.encode()[1..]), Some(v));
        for p in [
            &[0, 0][..],
            &[0, 0, 0, 0][..],
            &[5, 0, 0][..],
            &[0, 128, 0][..],
            &[0, 0, 16][..],
        ] {
            assert!(GolemView::decode(p).is_none());
        }
    }
}

/// Private source miniquest journal state (path and six independently heard stories).
pub const OPCODE_CURSE_OF_ZAROS_VIEW: u8 = 137;
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CurseOfZarosView {
    pub path: u8,
    pub spoken: u8,
}
impl CurseOfZarosView {
    pub fn encode(self) -> Vec<u8> {
        vec![
            OPCODE_CURSE_OF_ZAROS_VIEW,
            self.path.min(3),
            self.spoken & 63,
        ]
    }
    pub fn decode(payload: &[u8]) -> Option<Self> {
        match payload {
            &[path, spoken] if path <= 3 && spoken <= 63 => Some(Self { path, spoken }),
            _ => None,
        }
    }
}
#[cfg(test)]
mod curse_of_zaros_view_tests {
    use super::*;
    #[test]
    fn curse_of_zaros_view_strict_roundtrip() {
        for path in 0..=3 {
            for spoken in 0..=63 {
                let view = CurseOfZarosView { path, spoken };
                assert_eq!(CurseOfZarosView::decode(&view.encode()[1..]), Some(view));
            }
        }
        for payload in [&[][..], &[0][..], &[4, 0][..], &[0, 64][..], &[0, 0, 0][..]] {
            assert!(CurseOfZarosView::decode(payload).is_none());
        }
    }
}

#[test]
fn npc_hit_strict_roundtrip() {
    let hit = NpcHit {
        index: 5,
        npc_id: 1,
        generation: 9,
        serial: 27,
        x: 3200,
        y: 3200,
        plane: 0,
        primary: (0, 0),
        secondary: Some((5, 2)),
        health: 127,
    };
    let frame = hit.frame();
    assert_eq!(frame[0], 138);
    assert_eq!(NpcHit::decode(&frame[1..]), Some(hit));
    let primary = NpcHit {
        secondary: None,
        ..hit
    };
    assert_eq!(NpcHit::decode(&primary.frame()[1..]), Some(primary));
    let mut trailing = frame[1..].to_vec();
    trailing.push(0);
    assert_eq!(NpcHit::decode(&trailing), None);
    for length in 0..frame.len() - 1 {
        assert!(NpcHit::decode(&frame[1..1 + length]).is_none());
    }
    for (offset, value) in [(24, 4), (26, 3), (28, 2), (30, 3)] {
        let mut b = frame[1..].to_vec();
        b[offset] = value;
        assert!(NpcHit::decode(&b).is_none());
    }
}

/// Private Dig Site journal state. 136-139 belong to other original quest ports.
pub const OPCODE_DIGSITE_VIEW: u8 = 140;
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DigsiteView {
    pub requested: u8,
    pub answers: [u8; 3],
    pub flags: u8,
}
impl DigsiteView {
    pub fn encode(self) -> Vec<u8> {
        vec![
            OPCODE_DIGSITE_VIEW,
            self.requested & 7,
            self.answers[0] & 7,
            self.answers[1] & 7,
            self.answers[2] & 7,
            self.flags & 63,
        ]
    }
    pub fn decode(p: &[u8]) -> Option<Self> {
        if p.len() != 5 || p[..4].iter().any(|&a| a > 7) || p[4] > 63 {
            return None;
        }
        Some(Self {
            requested: p[0],
            answers: [p[1], p[2], p[3]],
            flags: p[4],
        })
    }
}
#[cfg(test)]
mod digsite_view_tests {
    use super::*;
    #[test]
    fn digsite_view_strict_decode() {
        let v = DigsiteView {
            requested: 7,
            answers: [7, 5, 2],
            flags: 63,
        };
        assert_eq!(DigsiteView::decode(&v.encode()[1..]), Some(v));
        for p in [
            &[][..],
            &[0, 0, 0, 0][..],
            &[0, 0, 0, 0, 0, 0][..],
            &[8, 0, 0, 0, 0][..],
            &[0, 8, 0, 0, 0][..],
            &[0, 0, 0, 0, 64][..],
        ] {
            assert!(DigsiteView::decode(p).is_none());
        }
    }
}

#[test]
fn npc_speech_internal_notification_rejects_malformed_payloads() {
    let speech = NpcSpeech {
        index: 7,
        npc_id: 1,
        generation: u64::MAX,
        x: 3220,
        y: 3221,
        plane: 3,
        text: "Hi€".into(),
    };
    let frame = speech.frame();
    assert_eq!(frame[0], OPCODE_NPC_SPEECH);
    assert_eq!(NpcSpeech::decode(&frame[1..]), Some(speech.clone()));
    for len in 0..17 {
        assert!(NpcSpeech::decode(&frame[1..1 + len]).is_none());
    }
    for (offset, value) in [(16, 4), (17, 0), (17, 255), (0, 255), (2, 255)] {
        let mut bad = frame[1..].to_vec();
        bad[offset] = value;
        assert!(NpcSpeech::decode(&bad).is_none());
    }
    for text in ["a".repeat(81), "bad\nchat".into(), "bad\0chat".into()] {
        let bad = NpcSpeech {
            text,
            ..speech.clone()
        };
        assert!(NpcSpeech::decode(&bad.frame()[1..]).is_none());
    }
    let maximum = NpcSpeech {
        text: "😀".repeat(80),
        ..speech
    };
    assert_eq!(NpcSpeech::decode(&maximum.frame()[1..]), Some(maximum));
}
