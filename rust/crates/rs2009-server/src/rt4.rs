//! Loopback RT4 transport. Authentication, gameplay, ticks and persistence
//! belong to the same WorldState as the native sessions.
mod equipment;
mod inventory;
mod item_use;
mod npc_options;
mod npcs;
mod zones;
use crate::{net::NetError, WorldState, WorldStateHandle, GAME_TICK_MS};
use rs2009_db::accounts::LoginResult;
use rs2009_protocol::{
    packets::{self, item_action},
    rt4::{
        self,
        login::{self, RsaPrivateKey},
        scene::{self, Scene, Tile},
        sizes::{FROM_CLIENT, FROM_SERVER},
    },
    DiskCache, PacketReader, PacketWriter, CLIENT_REVISION,
};
use std::{io, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::timeout,
};

pub(crate) struct Endpoint {
    pub listener: TcpListener,
    pub key: Arc<RsaPrivateKey>,
}
pub async fn accept(
    endpoint: Option<&Endpoint>,
) -> io::Result<(TcpStream, SocketAddr, Arc<RsaPrivateKey>)> {
    let Some(endpoint) = endpoint else {
        return std::future::pending().await;
    };
    let (stream, addr) = endpoint.listener.accept().await?;
    Ok((stream, addr, endpoint.key.clone()))
}
pub async fn world_list(mut stream: TcpStream, world: WorldStateHandle) -> Result<(), NetError> {
    if stream.read_u8().await? != 255 {
        return Ok(());
    }
    // Native clients send only 255. WorldList.fetch also sends a checksum.
    let legacy = timeout(Duration::from_millis(500), stream.read_u32()).await;
    let bytes = {
        let w = world.read().await;
        let id = w.props.world_id;
        let players = w.player_count() as u16;
        if let Ok(stamp) = legacy {
            stamp?;
            let mut b = PacketWriter::new();
            b.write_bytes(&[1, 1, 1]);
            b.write_smart(225);
            b.write_u8(0);
            b.write_jagstr("USA");
            b.write_smart(id);
            b.write_smart(id);
            b.write_bytes(&[1, 0, 0]);
            b.write_u32(w.props.members as u32);
            b.write_u8(0);
            b.write_jagstr(&w.props.activity);
            b.write_u8(0);
            b.write_jagstr("127.0.0.1");
            b.write_u32(1);
            b.write_smart(0);
            b.write_u16(players);
            let mut reply = vec![0];
            reply.extend((b.len() as u16).to_be_bytes());
            reply.extend(b.into_bytes());
            reply
        } else {
            rs2009_protocol::encode_singleplayer_world_list(
                id,
                &w.props.activity,
                w.props.members,
                players,
            )
        }
    };
    stream.write_all(&bytes).await?;
    Ok(())
}
async fn js5(mut stream: TcpStream, cache: Option<&DiskCache>) -> Result<(), NetError> {
    if stream.read_u32().await? != CLIENT_REVISION || cache.is_none() {
        stream.write_all(&[6]).await?;
        return Ok(());
    }
    let Some(cache) = cache else { return Ok(()) };
    stream.write_all(&[0]).await?;
    let mut mask = 0;
    loop {
        let cmd = stream.read_u8().await?;
        let index = stream.read_u8().await?;
        let file = stream.read_u16().await?;
        match cmd {
            0 | 1 => {
                let bytes = if (index, file) == (255, 255) {
                    rt4::cache::references(cache).1
                } else {
                    cache
                        .read_container(index, file)
                        .map_err(|e| NetError::Server(e.to_string()))?
                };
                stream
                    .write_all(&rt4::cache::response(index, file, cmd == 1, mask, &bytes)?)
                    .await?;
            }
            2 | 3 | 6 => (),
            4 => mask = index,
            _ => return Ok(()),
        }
    }
}
async fn handshake(stream: &mut TcpStream, key: &RsaPrivateKey) -> Result<login::Login, NetError> {
    stream.read_u8().await?;
    let seed = rand::random();
    stream
        .write_all(&rs2009_protocol::login::encode_server_seed_reply(seed))
        .await?;
    if !matches!(stream.read_u8().await?, 16 | 18) {
        return Err(rt4::invalid("login type").into());
    }
    let size = stream.read_u16().await? as usize;
    if size > 2048 {
        return Err(rt4::invalid("login size").into());
    }
    let mut bytes = vec![0; size];
    stream.read_exact(&mut bytes).await?;
    Ok(login::decode(key, &bytes, seed)?)
}
pub async fn serve(
    mut stream: TcpStream,
    world: WorldStateHandle,
    key: Arc<RsaPrivateKey>,
    cache: Option<Arc<DiskCache>>,
) -> Result<(), NetError> {
    stream.set_nodelay(true)?;
    match stream.read_u8().await? {
        15 => return js5(stream, cache.as_deref()).await,
        14 => (),
        _ => return Ok(()),
    }
    let Ok(Ok(login)) = timeout(Duration::from_secs(15), handshake(&mut stream, &key)).await else {
        stream.write_all(&[3]).await?;
        return Ok(());
    };
    let (result, message) = {
        let mut w = world.write().await;
        if w.players
            .keys()
            .any(|n| n.eq_ignore_ascii_case(&login.name))
        {
            drop(w);
            stream.write_all(&[5]).await?;
            return Ok(());
        }
        w.login_player(&login.name, &login.password)
            .map_err(|e| NetError::Server(e.to_string()))?
    };
    let account = match result {
        LoginResult::LoggedIn(a) | LoginResult::AutoCreated(a) => a,
        LoginResult::Failed(_) => {
            stream.write_all(&[3]).await?;
            return Ok(());
        }
    };
    let name = account.username;
    let chat_codec = cache
        .as_deref()
        .and_then(|cache| rt4::chat::Huffman::from_cache(cache).ok());
    let mut initial = vec![2, account.rights as u8, 0, 0, 0, 1, 0, 0, 0, 1, 1, 1];
    let mut state = View::default();
    let (tx, mut rx) = mpsc::unbounded_channel();
    world.write().await.attach_rt4(&name, tx);
    let result = async {
        {
            let w = world.read().await;
            state.snapshot(&w, &name, cache.as_deref(), &mut initial, Some(&login), None)?;
        }
        chat(&mut initial, &message)?;
        stream.write_all(&initial).await?;
        let (mut read, mut write) = stream.split();
        let mut interval = tokio::time::interval(Duration::from_millis(GAME_TICK_MS));
        interval.tick().await;
        loop {
            // Keep a partially consumed packet alive across broadcasts and ticks.
            let receive = rt4::read_frame(&mut read, &FROM_CLIENT);
            tokio::pin!(receive);
            loop {
                let mut out = Vec::new();
                tokio::select! {
                    frame = &mut receive => {
                        let (op, data) = frame?;
                        let logout = command(&mut *world.write().await, &name, op, &data, chat_codec.as_ref(), cache.as_deref())?;
                        if logout {
                            write.write_all(&[86]).await?;
                            return Ok::<(), NetError>(());
                        }
                        break;
                    },
                    Some(frame) = rx.recv() => {
                        if frame.first() == Some(&packets::OPCODE_MESSAGE) {
                            if let Ok(text) = packets::decode_chat(&frame[1..]) {
                                chat(&mut out, &text)?;
                            }
                        } else if frame.first() == Some(&packets::OPCODE_POSITIONAL_EFFECT) {
                            if let Some(effect) = packets::PositionalEffect::decode(&frame[1..]) {
                                zones::sound(state.scene, effect, &mut out)?;
                            }
                        } else if frame.first() == Some(&packets::OPCODE_NPC_HIT) {
                            if let Some(hit) = packets::NpcHit::decode(&frame[1..]) {
                                state.npcs.hit(&*world.read().await, state.scene.tile, hit, &mut out)?;
                            }
                        } else if frame.first() == Some(&packets::OPCODE_NPC_SPEECH) {
                            if let Some(speech) = packets::NpcSpeech::decode(&frame[1..]) {
                                state.npcs.speech(&*world.read().await, state.scene.tile, &speech, &mut out)?;
                            }
                        } else if frame.first() == Some(&packets::OPCODE_NPC_SEQUENCE) {
                            if let Some(action) = packets::NpcSequence::decode(&frame[1..]) {
                                state.npcs.event(&*world.read().await, state.scene.tile, cache.as_deref(), action, &mut out)?;
                            }
                        } else if frame.first() == Some(&packets::OPCODE_SPELL_SEQUENCE) {
                            if let Some(action) = packets::SpellSequence::decode(&frame[1..]) {
                                send(&mut out,225,&state.players.local_sequence(action.sequence,0))?;
                            }
                        } else if matches!(frame.first(), Some(&packets::OPCODE_PLAYER_SEQUENCE) | Some(&packets::OPCODE_SPELL_ANIMATION)) {
                            if let Ok(id) = packets::decode_player_sequence(&frame[1..]) {
                                send(&mut out,225,&state.players.local_sequence(id,0))?;
                            }
                        } else if frame.first() == Some(&packets::OPCODE_SPEECH) {
                            if let Some((speaker, text)) = packets::decode_speech(&frame[1..]) {
                                let w = world.read().await;
                                state.npcs.pending_events(!rx.is_empty());
                                state.snapshot(&*w, &name, cache.as_deref(), &mut out, None, Some((&speaker, &text, chat_codec.as_ref())))?;
                            }
                        }
                    },
                    _ = interval.tick() => {
                        let w = world.read().await;
                        state.npcs.pending_events(!rx.is_empty());
                        state.snapshot(&*w, &name, cache.as_deref(), &mut out, None, None)?;
                    }
                }
                if !out.is_empty() {
                    timeout(Duration::from_secs(15), write.write_all(&out))
                        .await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
                }
            }
        }
    }.await;
    world
        .write()
        .await
        .logout_player(&name)
        .map_err(|e| NetError::Server(e.to_string()))?;
    result
}
fn send(out: &mut Vec<u8>, op: u8, data: &[u8]) -> io::Result<()> {
    out.extend(rt4::frame(op, data, &FROM_SERVER)?);
    Ok(())
}
fn chat(out: &mut Vec<u8>, text: &str) -> io::Result<()> {
    let mut bytes: Vec<_> = text.bytes().filter(|&c| c != 0).take(254).collect();
    bytes.push(0);
    send(out, 70, &bytes)
}
fn interfaces(out: &mut Vec<u8>, login: &login::Login) -> io::Result<()> {
    let (window, chatbox, chatbar, tabs): (u16, u16, u16, u16) = if login.resizable {
        (746, 23, 70, 93)
    } else {
        (548, 14, 75, 83)
    };
    let mut counter = login.verify_id;
    let mut w = PacketWriter::new();
    w.write_u16_le(window ^ 128);
    w.write_u8(128);
    w.write_u16_le(counter ^ 128);
    send(out, 145, w.as_bytes())?;
    let mut open = |parent: u16, child: u16, id: u16| {
        counter = counter.wrapping_add(1);
        let mut w = PacketWriter::new();
        w.write_u8(1);
        w.write_u16_le(parent);
        w.write_u16_le(child);
        w.write_u16(counter ^ 128);
        w.write_u16(id);
        send(out, 155, w.as_bytes())
    };
    open(window, chatbox, 751)?;
    open(window, chatbar, 752)?;
    open(752, 8, 137)?;
    for (slot, id) in [
        92, 320, 274, 149, 387, 271, 192, 662, 550, 551, 589, 261, 464, 187, 182,
    ]
    .into_iter()
    .enumerate()
    {
        open(window, tabs + slot as u16, id)?;
    }
    Ok(())
}
#[derive(Default)]
struct View {
    zones: zones::Zones,
    players: rt4::broadcast::Broadcast,
    scene: Scene,
    npcs: npcs::Sync,
    panels: Vec<u8>,
    local_look: Vec<u8>,
}
impl View {
    fn snapshot(
        &mut self,
        w: &WorldState,
        name: &str,
        cache: Option<&DiskCache>,
        out: &mut Vec<u8>,
        login: Option<&login::Login>,
        speech: Option<(&str, &str, Option<&rt4::chat::Huffman>)>,
    ) -> Result<(), NetError> {
        let p = w
            .players
            .get(name)
            .ok_or_else(|| rt4::invalid("player logged out"))?;
        let tile = Tile {
            x: p.position.x,
            y: p.position.y,
            plane: p.position.plane,
        };
        let moved = tile != self.scene.tile;
        if login.is_some() || self.scene.needs_rebuild(tile) {
            self.scene = Scene::new(tile);
            self.zones.rebuild(self.scene, cache);
            let empty = Default::default();
            let keys = cache.map(DiskCache::region_keys).unwrap_or(&empty);
            send(out, 162, &self.scene.rebuild(keys))?;
        }
        self.scene.tile = tile;
        if let Some(login) = login {
            interfaces(out, login)?;
        }
        let design = WorldState::visible_design(p).unwrap_or_default();
        let look =
            scene::appearance_with_combat(name, design, WorldState::appearance_combat_levels(p))?;
        let changed_look = login.is_some() || self.local_look != look;
        let mut nearby: Vec<_> = w
            .players
            .values()
            .filter(|other| {
                other.username != name
                    && other.position.plane == tile.plane
                    && other.position.x.abs_diff(tile.x) <= 15
                    && other.position.y.abs_diff(tile.y) <= 15
            })
            .map(|other| packets::NearbyPlayer {
                name: other.username.clone(),
                x: other.position.x,
                y: other.position.y,
                plane: tile.plane,
                design: WorldState::visible_design(other).unwrap_or_default(),
            })
            .collect();
        nearby.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        let update = self.players.encode_with_appearance(
            &self.scene,
            moved || login.is_some(),
            changed_look.then_some(look.as_slice()),
            &nearby,
            speech.map(|(who, text, _)| (who, text)),
            speech.and_then(|(_, _, codec)| codec),
            |nearby| {
                let other = w
                    .players
                    .get(&nearby.name)
                    .ok_or_else(|| rt4::invalid("nearby player logged out"))?;
                scene::appearance_with_combat(
                    &nearby.name,
                    nearby.design,
                    WorldState::appearance_combat_levels(other),
                )
            },
        )?;
        send(out, 225, &update)?;
        self.local_look = look;
        self.npcs.snapshot(w, tile, out)?;
        self.zones.update(w, name, self.scene, out)?;
        let mut panels = Vec::new();
        for id in 0..p.skills.levels().len() {
            let level = p.visible_skill_level(id);
            send(
                &mut panels,
                38,
                &rt4::skill(id as u8, level, p.skills.xp[id]),
            )?;
        }
        send(&mut panels, 234, &[p.run_energy])?;
        send(
            &mut panels,
            105,
            &rt4::container(93, 28, &WorldState::inventory_views(p, &w.item_defs)),
        )?;
        send(
            &mut panels,
            105,
            &rt4::container(94, 14, &equipment::views(p, &w.item_defs)),
        )?;
        if self.panels != panels {
            out.extend(&panels);
            self.panels = panels;
        }
        Ok(())
    }
}
fn command(
    w: &mut WorldState,
    name: &str,
    op: u8,
    data: &[u8],
    chat_codec: Option<&rt4::chat::Huffman>,
    cache: Option<&DiskCache>,
) -> Result<bool, NetError> {
    let mut r = PacketReader::new(data);
    match op {
        254 | 194 | 84 | 247 | 170 | 66 => zones::interact(w, name, op, data)?,
        rt4::item_use::OPCODE => item_use::interact(w, name, data)?,
        rt4::equipment::REMOVE_OPCODE => equipment::interact(w, name, data)?,
        215 | 39 | 77 => {
            let (x, y, run) = rt4::decode_walk(data, op == 39)?;
            w.set_walk_target(name, x, y, run);
        }
        44 => {
            let cmd = r.read_jagstr()?;
            w.chat(name, &format!("::{cmd}"));
        }
        rt4::chat::PUBLIC_CHAT_OPCODE => {
            if let Some(codec) = chat_codec {
                let message = codec.decode_public_chat(data)?;
                // Commands have their own opcode. Public text must stay on
                // the ordinary chat path in WorldState::chat.
                if message.text.trim_start().starts_with("::") {
                    return Err(rt4::invalid("command in public chat packet").into());
                }
                w.chat(name, &message.text);
            } else {
                w.message(name, "Public chat requires the original cache dictionary.");
            }
        }
        78 | 3 | 148 | 30 | 218 => {
            let action = rt4::npc_options::Action::decode(op, data)?;
            npc_options::interact(w, name, action, cache);
        }
        10 | 155 => return Ok(r.read_u32()? == (182 << 16 | 6)),
        156 | 55 | 153 | 161 | 135 => inventory::interact(w, name, op, data, cache)?,
        _ => (),
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player_update_frame(bytes: &[u8]) -> &[u8] {
        let mut offset = 0;
        while offset < bytes.len() {
            let op = bytes[offset];
            offset += 1;
            let len = match FROM_SERVER[usize::from(op)] {
                -1 => {
                    let n = usize::from(bytes[offset]);
                    offset += 1;
                    n
                }
                -2 => {
                    let n = usize::from(u16::from_be_bytes([bytes[offset], bytes[offset + 1]]));
                    offset += 2;
                    n
                }
                n if n >= 0 => n as usize,
                n => panic!("unexpected frame size {n} for {op}"),
            };
            let frame = &bytes[offset..offset + len];
            if op == 225 {
                return frame;
            }
            offset += len;
        }
        panic!("no player update");
    }

    #[test]
    fn combat_levels_refresh_local_and_nearby_without_movement() {
        let mut world =
            WorldState::new(Default::default(), rs2009_db::Db::open_in_memory().unwrap());
        world.terrain = None;
        world.login_player("fighter", "pw").unwrap();
        world.login_player("observer", "pw").unwrap();
        world.players.get_mut("observer").unwrap().position = world.players["fighter"].position;
        let mut view = View::default();
        let mut frames = Vec::new();
        view.snapshot(&world, "fighter", None, &mut frames, None, None)
            .unwrap();
        for name in ["fighter", "observer"] {
            world.players.get_mut(name).unwrap().skills =
                crate::skills::SkillSet::from_xp([crate::MAX_SKILL_XP; crate::SKILL_COUNT]);
        }
        frames.clear();
        view.snapshot(&world, "fighter", None, &mut frames, None, None)
            .unwrap();
        let frame = player_update_frame(&frames);
        let mut r = PacketReader::new(frame);
        r.start_bit_access();
        assert_eq!(r.read_bits(3).unwrap(), 4);
        assert_eq!(r.read_bits(8).unwrap(), 1);
        assert_eq!(r.read_bits(3).unwrap(), 4);
        assert_eq!(r.read_bits(11).unwrap(), 2047);
        let start = frame.len() - r.available_bits() / 8;
        let mut r = PacketReader::new(&frame[start..]);
        for _ in 0..2 {
            let body = rt4::masks::read(&mut r, None).unwrap().appearance.unwrap();
            assert_eq!(&body[body.len() - 4..], &[138, 138, 255, 0]);
        }
        assert_eq!(r.remaining(), 0);
        for name in ["fighter", "observer"] {
            world
                .players
                .get_mut(name)
                .unwrap()
                .skills
                .drain_level(0, 98);
        }
        frames.clear();
        view.snapshot(&world, "fighter", None, &mut frames, None, None)
            .unwrap();
        let frame = player_update_frame(&frames);
        let mut r = PacketReader::new(frame);
        r.start_bit_access();
        assert_eq!(r.read_bits(1).unwrap(), 0);
        assert_eq!(r.read_bits(8).unwrap(), 1);
        assert_eq!(r.read_bits(1).unwrap(), 0);
        let start = frame.len() - r.available_bits() / 8;
        let r = PacketReader::new(&frame[start..]);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn local_design_changes_refresh_once_without_teleport_or_relogin() {
        let mut world =
            WorldState::new(Default::default(), rs2009_db::Db::open_in_memory().unwrap());
        world.terrain = None;
        world.login_player("designer", "pw").unwrap();
        world.players.get_mut("designer").unwrap().tutorial_step = Some(0);
        let mut view = View::default();
        let mut frames = Vec::new();
        view.snapshot(&world, "designer", None, &mut frames, None, None)
            .unwrap();
        let mut reader = rt4::players::Players::default();
        let mut client_scene = view.scene;
        assert!(reader
            .update(&mut client_scene, player_update_frame(&frames), None)
            .unwrap()
            .local
            .is_some());
        let mut design = packets::CharacterDesign::default();
        design.styles[0] = 1;
        world.finish_character_design("designer", design);
        assert_eq!(world.players["designer"].tutorial_step, Some(1));
        let original_tile = client_scene.tile;
        frames.clear();
        view.snapshot(&world, "designer", None, &mut frames, None, None)
            .unwrap();
        let frame = player_update_frame(&frames);
        let mut bits = PacketReader::new(frame);
        bits.start_bit_access();
        assert_eq!(bits.read_bits(3).unwrap(), 4);
        let update = reader.update(&mut client_scene, frame, None).unwrap();
        assert_eq!(update.local, Some(design));
        assert_eq!(client_scene.tile, original_tile);
        assert!(update.local_animation.is_none());
        // Mouse preferences do not change encoded body appearance.
        world
            .players
            .get_mut("designer")
            .unwrap()
            .appearance
            .one_button_mouse = true;
        frames.clear();
        view.snapshot(&world, "designer", None, &mut frames, None, None)
            .unwrap();
        let update = reader
            .update(&mut client_scene, player_update_frame(&frames), None)
            .unwrap();
        assert!(update.local.is_none());
        assert_eq!(client_scene.tile, original_tile);
    }

    #[test]
    fn npc_option_malformed_lengths_are_rejected_before_world_dispatch() {
        let mut w = WorldState::new(Default::default(), rs2009_db::Db::open_in_memory().unwrap());
        w.login_player("npcoptions", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        assert!(w.attach_session("npcoptions", tx));
        for op in rt4::npc_options::OPCODES {
            for data in [&[][..], &[0][..], &[0, 1, 0][..]] {
                assert!(command(&mut w, "npcoptions", op, data, None, None).is_err());
                assert!(rx.try_recv().is_err());
            }
        }
    }

    #[test]
    #[ignore = "requires the original chat dictionary selection"]
    fn original_chat_dictionary_decodes_source_vector_into_shared_world_chat() {
        let cache = DiskCache::open(std::env::var("RS2009_CACHE").unwrap()).unwrap();
        let codec = rt4::chat::Huffman::from_cache(&cache).unwrap();
        let mut world =
            WorldState::new(Default::default(), rs2009_db::Db::open_in_memory().unwrap());
        world.login_player("alice", "pw").unwrap();
        world.login_player("bob", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        assert!(world.attach_session("bob", tx));
        let vector = [0, 0, 11, 131, 140, 112, 253, 149, 138, 128];
        assert!(!command(&mut world, "alice", 237, &vector, Some(&codec), None).unwrap());
        let frame = rx.try_recv().unwrap();
        assert_eq!(frame[0], packets::OPCODE_MESSAGE);
        assert_eq!(
            packets::decode_chat(&frame[1..]).unwrap(),
            "alice: hello world"
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            packets::encode_speech("alice", "hello world")
        );
        assert!(rx.try_recv().is_err());
        for text in ["::bank", "  ::bank"] {
            let packet = codec.encode_public_chat(text, 0, 0).unwrap();
            assert!(command(&mut world, "alice", 237, &packet, Some(&codec), None).is_err());
        }
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn java_public_chat_reaches_native_sessions_without_running_commands() {
        let mut world = WorldState::new(
            rs2009_config::WorldProps::default(),
            rs2009_db::Db::open_in_memory().unwrap(),
        );
        world.login_player("alice", "pw").unwrap();
        world.login_player("bob", "pw").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        assert!(world.attach_session("bob", tx));
        let codec = rt4::chat::Huffman::new(&[8; 256]).unwrap();
        let packet = codec.encode_public_chat("hello", 0, 0).unwrap();
        assert!(!command(&mut world, "alice", 237, &packet, Some(&codec), None).unwrap());
        let frame = rx.try_recv().unwrap();
        assert_eq!(frame[0], packets::OPCODE_MESSAGE);
        assert_eq!(packets::decode_chat(&frame[1..]).unwrap(), "alice: hello");
        assert_eq!(
            rx.try_recv().unwrap(),
            packets::encode_speech("alice", "hello")
        );
        assert!(rx.try_recv().is_err());
        for text in ["::bank", "  ::bank"] {
            let packet = codec.encode_public_chat(text, 0, 0).unwrap();
            assert!(command(&mut world, "alice", 237, &packet, Some(&codec), None).is_err());
        }
        assert!(command(&mut world, "alice", 237, &[0, 0, 81], Some(&codec), None).is_err());
        assert!(rx.try_recv().is_err());
    }
}
