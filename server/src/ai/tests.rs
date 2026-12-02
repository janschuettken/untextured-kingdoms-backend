//! Ein Computergegner spielt allein auf der Standardkarte.

use protocol::{AiLevel, BuildingKind, ClientMsg};

use super::Computer;
use crate::{economy::Economy, game::apply_command, map::GameMap, world::World};

const MAP: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/maps/zwei-burgen.txt"));

/// `minutes` Spielminuten mit einem Computergegner (Spieler 1) simulieren.
fn play(level: AiLevel, minutes: u32) -> World {
    play_many(&[level], minutes)
}

/// Mehrere Computergegner (Spieler 1, 2, ...) auf den ersten Startplätzen.
fn play_many(levels: &[AiLevel], minutes: u32) -> World {
    play_on(MAP, levels, minutes)
}

fn play_on(map_text: &str, levels: &[AiLevel], minutes: u32) -> World {
    play_watch(map_text, levels, minutes, |_, _| {})
}

/// Wie `play_on`, ruft aber alle zehn Spielsekunden `watch` auf.
fn play_watch(map_text: &str, levels: &[AiLevel], minutes: u32, watch: impl FnMut(&World, &[Computer])) -> World {
    let seats: Vec<(AiLevel, &str)> = levels.iter().map(|&l| (l, "")).collect();
    play_seats(map_text, &seats, minutes, None, watch)
}

/// Computer mit Stärke und Charakter (Id aus `all`, ohne `all`: wie die Stufe).
fn play_seats(
    map_text: &str,
    seats: &[(AiLevel, &str)],
    minutes: u32,
    all: Option<&protocol::AiPersonalities>,
    mut watch: impl FnMut(&World, &[Computer]),
) -> World {
    let map = GameMap::parse(map_text).unwrap();
    let economy = Economy::parse(crate::economy::ECONOMY_JSON).unwrap();
    let spawns = map.spawns.clone();
    let mut world = World::new(map, economy);
    let mut ais: Vec<Computer> = Vec::new();
    for (i, &(level, personality)) in seats.iter().enumerate() {
        let player = i as u32 + 1;
        world.spawn_player_at(player, spawns[i]);
        ais.push(match all {
            Some(all) => Computer::new(super::Seat { player, level, personality: personality.into(), daring: None, helpfulness: None, growth: None }, all, &world.economy),
            None => Computer::with_level(player, level, &world.economy),
        });
    }
    super::link(&mut ais);
    let (ticks, _) = tokio::sync::broadcast::channel(64);
    // Gröbere Schritte als im Spiel (20 je Sekunde), damit der Test schnell bleibt.
    let dt = 0.25;
    let mut rejected = 0;
    for step in 0..(minutes as f32 * 60.0 / dt) as u32 {
        for ai in &mut ais {
            world.self_carry.insert(ai.player);
            for cmd in ai.think(&world, dt) {
                let what = format!("{cmd:?}");
                if let Err(e) = apply_command(&mut world, &ticks, ai.player, cmd) {
                    println!("Spieler {}: abgelehnt {} ({what:.120})", ai.player, e.key);
                    rejected += 1;
                }
            }
        }
        world.step(dt);
        if step % (10.0 / dt) as u32 == 0 {
            watch(&world, &ais);
        }
        for e in world.take_events() {
            if let protocol::ServerMsg::PlayerDefeated { player, by } = e {
                println!("min {:.0}: Spieler {player} ausgeschieden (König gefallen durch {by:?})", step as f32 * dt / 60.0);
            }
        }
        let _ = world.take_dirty_stocks();
    }
    assert!(rejected < 5, "{rejected} Befehle abgelehnt: er soll vorher prüfen");
    world
}

fn count(world: &World, kind: BuildingKind) -> usize {
    world.buildings.iter().filter(|b| b.owner == 1 && b.kind == kind).count()
}

#[test]
fn leichter_computer_baut_wirtschaft_armee_und_mauer() {
    let world = play(AiLevel::Easy, 40);
    let summary: Vec<_> = [
        BuildingKind::Woodcutter,
        BuildingKind::House,
        BuildingKind::Storehouse,
        BuildingKind::Orchard,
        BuildingKind::Sawmill,
        BuildingKind::Barracks,
        BuildingKind::Gate,
        BuildingKind::Palisade,
        BuildingKind::Wall,
    ]
    .iter()
    .map(|&k| (k, count(&world, k)))
    .collect();
    let stock = world.stock_state(1);
    assert!(count(&world, BuildingKind::Woodcutter) >= 2, "{summary:?}");
    assert!(count(&world, BuildingKind::House) >= 2, "{summary:?}");
    assert!(count(&world, BuildingKind::Barracks) >= 1, "{summary:?}");
    assert!(stock.army.soldiers >= 1, "{summary:?} {:?}", stock.army);
    assert!(count(&world, BuildingKind::Gate) >= 1, "{summary:?}");
    // Mauer aus Stein, wo der reicht, sonst erst Palisade.
    assert!(count(&world, BuildingKind::Palisade) + count(&world, BuildingKind::Wall) >= 10, "{summary:?}");
}

#[test]
fn normaler_computer_baut_mehr() {
    let world = play(AiLevel::Normal, 40);
    let stock = world.stock_state(1);
    assert!(count(&world, BuildingKind::Woodcutter) >= 4);
    assert!(count(&world, BuildingKind::Barracks) >= 1);
    assert!(stock.army.soldiers >= 6, "{:?}", stock.army);
    assert!(count(&world, BuildingKind::Gate) >= 1, "{:?} {:?}", stock.pools, stock.goods);
}

#[test]
fn schwerer_computer_baut_torhaus_wege_und_grosse_armee() {
    let mut grown = 0;
    let world = play_watch(MAP, &[AiLevel::Hard], 60, |_, ais| grown = grown.max(ais[0].grow_round));
    let stock = world.stock_state(1);
    let roads = count(&world, BuildingKind::StonePath);
    let mut kinds = std::collections::BTreeMap::new();
    for b in world.buildings.iter().filter(|b| b.owner == 1) {
        *kinds.entry(format!("{:?}", b.kind)).or_insert(0) += 1;
    }
    assert!(roads >= 5, "nur {roads} Wegfelder: {kinds:?}");
    // Schwer sperrt auf dieser Karte nur die Engstelle (Graben ringsum): wenige Mauern, aber dicht,
    // mit Zinnen (Stufe 2).
    let walls: Vec<_> = world.buildings.iter().filter(|b| b.owner == 1 && b.kind == BuildingKind::Wall).collect();
    assert!(walls.len() >= 5, "{kinds:?}");
    assert!(walls.iter().filter(|b| b.level >= 2).count() >= 3, "keine Zinnen: {kinds:?}");
    assert!(world.castle_status(1).closed, "Burg offen: {:?} {kinds:?}", world.castle_status(1));
    // Burggraben vor der Mauer.
    assert!(count(&world, BuildingKind::Moat) >= 5, "kein Burggraben: {kinds:?}");
    assert!(count(&world, BuildingKind::Market) >= 1);
    assert!(count(&world, BuildingKind::Barracks) >= 2);
    assert!(stock.army.soldiers >= 15, "{:?}", stock.army);
    let on_keep = world.units.iter().filter(|u| u.owner == 1 && u.is_on_wall()).count();
    assert!(on_keep >= 1, "keine Bogenschützen oben");
    assert!(count(&world, BuildingKind::Apothecary) >= 1, "{kinds:?}");
    let healers = world.units.iter().filter(|u| u.owner == 1 && u.kind == protocol::UnitKind::Healer).count();
    assert!(healers >= 1, "keine Heiler");
    // Burg zu, Bauliste durch: er baut weiter aus.
    assert!(grown > 0, "baut nach fertiger Burg nicht weiter");
    // Wagenschuppen mit Karren: in seinem Umkreis tragen die Arbeiter nicht mehr selbst.
    assert!(world.buildings.iter().any(|b| b.owner == 1 && b.kind == BuildingKind::CartShed && b.level >= 2), "{kinds:?}");
    let carted = world.buildings.iter().filter(|b| b.owner == 1 && b.settings.recipe.is_some() && !b.settings.worker_carries).count();
    assert!(carted >= 3, "nur {carted} Betriebe ohne Selbsttragen");
}

#[test]
fn zwei_computer_kommen_sich_nicht_in_die_quere() {
    let world = play_many(&[AiLevel::Easy, AiLevel::Normal], 30);
    for p in [1, 2] {
        let n = world.buildings.iter().filter(|b| b.owner == p).count();
        assert!(n >= 15, "Spieler {p}: nur {n} Gebäude");
    }
}

/// Zufallskarte mit Flüssen und Furten, vier Computer aller Stärken.
#[test]
fn vier_computer_auf_zufallskarte_mit_fluessen() {
    const RANDOM: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/maps/4-player-zufall-256-682070261.txt"));
    let world = play_on(RANDOM, &[AiLevel::Easy, AiLevel::Normal, AiLevel::Hard, AiLevel::Hard], 45);
    for p in 1..=4 {
        let n = world.buildings.iter().filter(|b| b.owner == p && world.economy.building(b.kind).is_some_and(|d| !d.is_road())).count();
        let kinds = |k: BuildingKind| world.buildings.iter().filter(|b| b.owner == p && b.kind == k).count();
        println!(
            "Spieler {p}: {n} Gebäude, {} Soldaten, Wege {}, Tore {}+{}, Mauer {}, Türme {}, oben {}",
            world.stock_state(p).army.soldiers,
            kinds(BuildingKind::WoodPath) + kinds(BuildingKind::StonePath),
            kinds(BuildingKind::Gate),
            kinds(BuildingKind::Gatehouse),
            kinds(BuildingKind::Palisade) + kinds(BuildingKind::Wall) + kinds(BuildingKind::HighWall),
            kinds(BuildingKind::Tower),
            world.units.iter().filter(|u| u.owner == p && u.is_on_wall()).count()
        );
        // Mit Kampf kann einer ausscheiden (König gefallen): dann wurde er erobert.
        assert!(n >= 12 || world.is_eliminated(p), "Spieler {p}: nur {n} Gebäude");
    }
    // Mindestens die beiden schweren halten durch.
    assert!(!world.is_eliminated(3) || !world.is_eliminated(4));
}

/// Der schwere Computer schätzt den leichten als schwächer ein und schickt eine Welle hin.
#[test]
fn schwerer_computer_greift_den_schwaecheren_an() {
    let mut launched = None;
    let mut farthest = 0.0f32;
    let world = play_watch(MAP, &[AiLevel::Hard, AiLevel::Easy], 70, |world, ais| {
        if let Some(c) = &ais[0].campaign {
            if launched.is_none() {
                println!("Welle nach {:.0} min: {} Soldaten gegen Spieler {}", ais[0].clock / 60.0, c.units.len(), c.target);
            }
            launched.get_or_insert((c.target, c.units.len()));
        }
        let keep = world.buildings.iter().find(|b| b.owner == 1 && b.kind == BuildingKind::Keep).unwrap();
        for u in world.units.iter().filter(|u| u.owner == 1 && u.kind.is_soldier()) {
            farthest = farthest.max((u.pos.0 - keep.x as f32).hypot(u.pos.1 - keep.y as f32));
        }
    });
    let (target, size) = launched.expect("keine Welle losgeschickt");
    assert_eq!(target, 2);
    assert!(size >= 10, "nur {size} Soldaten in der Welle");
    // Die Burgen liegen weit auseinander (keine Höchstentfernung).
    assert!(farthest > 100.0, "Welle nur {farthest:.0} Felder weit gekommen");
    let _ = world;
}

/// Charakter ohne Angriffslust schickt nie jemanden los.
#[test]
fn friedlicher_charakter_greift_nicht_an() {
    let mut p = super::personality::neutral();
    p.aggression = 0;
    let eco = crate::economy::Economy::parse(crate::economy::ECONOMY_JSON).unwrap();
    let all = protocol::AiPersonalities { personalities: vec![p] };
    let c = Computer::new(super::Seat { player: 1, level: AiLevel::Hard, personality: String::new(), daring: None, helpfulness: None, growth: None }, &all, &eco);
    assert!(c.profile.attack.is_none());
}

/// Die eingebauten Charaktere spielen alle (auf der Zufallskarte, schwer).
#[test]
fn alle_charaktere_bauen_eine_burg() {
    const RANDOM: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/maps/4-player-zufall-256-682070261.txt"));
    let all = super::personality::parse(super::personality::PERSONALITIES_JSON).unwrap();
    let ids: Vec<&str> = all.personalities.iter().map(|p| p.id.as_str()).take(4).collect();
    let seats: Vec<(AiLevel, &str)> = ids.iter().map(|&id| (AiLevel::Normal, id)).collect();
    let world = play_seats(RANDOM, &seats, 45, Some(&all), |_, _| {});
    for (i, id) in ids.iter().enumerate() {
        let p = i as u32 + 1;
        let n = world.buildings.iter().filter(|b| b.owner == p && world.economy.building(b.kind).is_some_and(|d| !d.is_road())).count();
        let mut kinds = std::collections::BTreeMap::new();
        for b in world.buildings.iter().filter(|b| b.owner == p) {
            *kinds.entry(format!("{:?}", b.kind)).or_insert(0) += 1;
        }
        let st = world.castle_status(p);
        println!("{id}: {n} Gebäude, {} Soldaten, Burg zu {} {kinds:?}", world.stock_state(p).army.soldiers, st.closed);
        assert!(n >= 12, "{id}: nur {n} Gebäude");
    }
}

/// Verlauf zum Ansehen (nicht im normalen Testlauf): `cargo test -p server verlauf -- --ignored --nocapture`.
/// Umgebungsvariablen: AI_MAP (Dateiname in maps/), AI_LEVELS (z. B. "hard,normal,easy,easy"), AI_MINUTES.
#[test]
#[ignore]
fn verlauf() {
    let map = std::env::var("AI_MAP").unwrap_or("4-player-zufall-256-682070261.txt".into());
    let text = std::fs::read_to_string(format!("{}/maps/{map}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let levels: Vec<AiLevel> = std::env::var("AI_LEVELS")
        .unwrap_or("hard,normal,easy".into())
        .split(',')
        .map(|s| match s {
            "easy" => AiLevel::Easy,
            "normal" => AiLevel::Normal,
            _ => AiLevel::Hard,
        })
        .collect();
    let minutes: u32 = std::env::var("AI_MINUTES").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
    let mut tick = 0;
    let n = levels.len() as u32;
    let world = play_watch(&text, &levels, minutes, |world, ais| {
        tick += 1;
        if tick % 12 != 1 {
            return;
        }
        for p in 1..=n {
            if world.is_eliminated(p) {
                continue;
            }
            let kinds = |k: BuildingKind| world.buildings.iter().filter(|b| b.owner == p && b.kind == k).count();
            let walls: Vec<_> = world.buildings.iter().filter(|b| b.owner == p && matches!(b.kind, BuildingKind::Palisade | BuildingKind::Wall | BuildingKind::HighWall)).collect();
            let st = world.stock_state(p);
            let g = |good: protocol::Good| st.goods.iter().find(|x| x.good == good).map_or(0, |x| x.amount);
            let camp = ais[(p - 1) as usize].campaign.as_ref().map_or(String::new(), |c| format!(" WELLE {}→{}", c.units.len(), c.target));
            println!(
                "min {:>2} P{p}: geb {:>3} stbr {} pal {:>3} zu {} mauer {:>3} (L2 {:>3}) tore {}+{} türme {} sold {:>2} oben {:>2} armb {} heil {} | holz {} br {} st {} bl {} eisen {} salbe {} taler {} | wagen L{} selbst {}/{} brücken {}{camp}",
                ais[0].clock as u32 / 60,
                world.buildings.iter().filter(|b| b.owner == p).count(),
                kinds(BuildingKind::Quarry),
                kinds(BuildingKind::Palisade),
                if world.castle_status(p).closed { "J" } else { "n" },
                walls.len(),
                walls.iter().filter(|b| b.level >= 2).count(),
                kinds(BuildingKind::Gate),
                kinds(BuildingKind::Gatehouse),
                kinds(BuildingKind::Tower) + kinds(BuildingKind::HighTower),
                st.army.soldiers,
                world.units.iter().filter(|u| u.owner == p && u.is_on_wall()).count(),
                world.units.iter().filter(|u| u.owner == p && u.kind == protocol::UnitKind::Crossbowman).count(),
                world.units.iter().filter(|u| u.owner == p && u.kind == protocol::UnitKind::Healer).count(),
                g(protocol::Good::Wood),
                g(protocol::Good::Boards),
                g(protocol::Good::Stone),
                g(protocol::Good::Blocks),
                g(protocol::Good::Iron),
                g(protocol::Good::Salve),
                st.taler,
                world.buildings.iter().filter(|b| b.owner == p && b.kind == BuildingKind::CartShed).map(|b| b.level.to_string()).collect::<Vec<_>>().join("/"),
                world.buildings.iter().filter(|b| b.owner == p && b.settings.worker_carries && b.settings.recipe.is_some()).count(),
                world.buildings.iter().filter(|b| b.owner == p && b.settings.recipe.is_some()).count(),
                kinds(BuildingKind::Bridge),
            );
        }
    });
    for p in 1..=n {
        let mut kinds = std::collections::BTreeMap::new();
        for b in world.buildings.iter().filter(|b| b.owner == p) {
            *kinds.entry(format!("{:?}", b.kind)).or_insert(0) += 1;
        }
        println!("Spieler {p}, Gebäude: {kinds:?}");
    }
    for p in 1..=n {
        println!("Spieler {p}: ausgeschieden {}", world.is_eliminated(p));
    }
}

/// Verbündeter (2) wird von Spieler 3 bedrängt: Spieler 1 schickt einen Teil seiner Soldaten
/// und Waren, aber nicht alle; ohne Hilfsbereitschaft niemanden.
#[test]
fn hilft_dem_verbuendeten_aber_nicht_mit_allen() {
    use protocol::{ClientMsg, UnitKind};
    const RANDOM: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/maps/4-player-zufall-256-682070261.txt"));
    let setup = |help: u8| {
        let map = GameMap::parse(RANDOM).unwrap();
        let spawns = map.spawns.clone();
        let mut world = World::new(map, Economy::parse(crate::economy::ECONOMY_JSON).unwrap());
        for p in 1..=3 {
            world.spawn_player_at(p, spawns[p as usize - 1]);
        }
        world.set_team(1, 1);
        world.set_team(2, 1);
        world.give_everything_for_tests(1);
        let home = super::attack::keep_center(&world, 1).unwrap();
        for i in 0..14 {
            let id = 50_000 + i;
            world.units.push(crate::world::Unit::new(id, 1, UnitKind::Spearman, (home.0 + 6.0 + (i % 4) as f32, home.1 + 6.0 + (i / 4) as f32)));
        }
        let ally = super::attack::keep_center(&world, 2).unwrap();
        for i in 0..3 {
            world.units.push(crate::world::Unit::new(60_000 + i, 3, UnitKind::Swordsman, (ally.0 + 8.0 + i as f32, ally.1 + 8.0)));
        }
        let all = protocol::AiPersonalities { personalities: vec![super::personality::neutral()] };
        let seat = super::Seat { player: 1, level: AiLevel::Normal, personality: String::new(), daring: None, helpfulness: Some(help), growth: None };
        let mut ai = Computer::new(seat, &all, &world.economy);
        let mut cmds = Vec::new();
        for _ in 0..20 {
            cmds.extend(ai.think(&world, 0.25));
        }
        // Nur Befehle, die zum Verbündeten führen.
        let relief: Vec<usize> = cmds
            .iter()
            .filter_map(|c| match c {
                ClientMsg::MoveUnits { unit_ids, x, y, .. } if (x - ally.0).hypot(y - ally.1) < 30.0 => Some(unit_ids.len()),
                _ => None,
            })
            .collect();
        (cmds, relief)
    };
    let (cmds, sent) = setup(50);
    println!("geschickt: {sent:?}");
    assert!(!sent.is_empty(), "keine Hilfe");
    // 14 Speerträger, 4 bleiben daheim, höchstens die Hälfte der übrigen, und nur so viele
    // wie gegen drei Schwertkämpfer nötig.
    assert!(sent[0] >= 2 && sent[0] <= 5, "{} geschickt", sent[0]);
    assert!(cmds.iter().any(|c| matches!(c, ClientMsg::SendGoods { to: 2, goods, .. } if !goods.is_empty())), "Waren für den Verbündeten");
    let (none, sent) = setup(0);
    assert!(sent.is_empty());
    assert!(!none.iter().any(|c| matches!(c, ClientMsg::SendGoods { .. })));
}

/// Wo die Rechenzeit hingeht (nicht im normalen Testlauf), im echten Takt (20 Ticks je Sekunde):
/// `cargo test --release -p server lastprofil -- --ignored --nocapture`.
/// Umgebungsvariablen: AI_MAP, AI_PLAYERS (Standard 4), AI_MINUTES (Standard 30), AI_BONUS
/// (Startvorteil in %, z. B. 3000 für rund 1000 Einheiten mit 8 Spielern).
#[test]
#[ignore]
fn lastprofil() {
    use crate::profile::{Phase, PhaseTimes};
    use std::time::Instant;
    let map = std::env::var("AI_MAP").unwrap_or("4-player-zufall-256-682070261.txt".into());
    let text = std::fs::read_to_string(format!("{}/maps/{map}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let players: usize = std::env::var("AI_PLAYERS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let minutes: u32 = std::env::var("AI_MINUTES").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
    // Startvorteil in Prozent (je 25 % ein Soldat): 2500 gibt jedem Spieler 100 Soldaten,
    // so kommen schnell viele Einheiten zusammen.
    let bonus: u32 = std::env::var("AI_BONUS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let all = super::personality::parse(super::personality::PERSONALITIES_JSON).unwrap();
    let map = GameMap::parse(&text).unwrap();
    let economy = Economy::parse(crate::economy::ECONOMY_JSON).unwrap();
    let spawns = map.spawns.clone();
    let mut world = World::new(map, economy);
    let mut ais: Vec<Computer> = Vec::new();
    for (i, p) in all.personalities.iter().take(players).enumerate() {
        let player = i as u32 + 1;
        world.spawn_player_at(player, spawns[i]);
        world.grant_start_bonus(player, bonus);
        let seat = super::Seat { player, level: AiLevel::Hard, personality: p.id.clone(), daring: None, helpfulness: None, growth: None };
        ais.push(Computer::new(seat, &all, &world.economy));
    }
    let (ticks, _) = tokio::sync::broadcast::channel(64);
    let dt = 0.05;
    let mut rows: Vec<(u32, PhaseTimes)> = Vec::new();
    for step in 0..(minutes as f32 * 60.0 / dt) as u32 {
        let started = Instant::now();
        let mut phases = PhaseTimes::default();
        phases.time(Phase::Ai, || {
            let thinking = Instant::now();
            for ai in &mut ais {
                if ai.due(dt as f32) && thinking.elapsed() > std::time::Duration::from_millis(8) {
                    ai.postpone(dt as f32);
                    continue;
                }
                world.self_carry.insert(ai.player);
                for cmd in ai.think(&world, dt) {
                    let _ = apply_command(&mut world, &ticks, ai.player, cmd);
                }
            }
        });
        world.phase_us = PhaseTimes::default();
        world.step(dt);
        phases.merge(&world.phase_us);
        phases.time(Phase::Send, || {
            let _ = world.take_events();
            let _ = world.take_dirty_stocks();
            let _ = world.snapshot();
        });
        if step % (10 * 20) == 0 {
            phases.time(Phase::Castle, || {
                for p in 1..=players as u32 {
                    let _ = world.castle_status(p);
                }
            });
        }
        if step % (60 * 20) == 0 {
            phases.time(Phase::Save, || serde_json::to_string(&world.to_save("x")).unwrap().len());
        }
        rows.push((started.elapsed().as_micros() as u32, phases));
        if step % (60 * 20) == 0 {
            let last: Vec<u32> = rows.iter().rev().take(1200).map(|r| r.0).collect();
            let avg = last.iter().sum::<u32>() as f32 / last.len() as f32 / 1000.0;
            let max = *last.iter().max().unwrap() as f32 / 1000.0;
            println!("min {:>3}: {} Einheiten, {} Gebäude, Schnitt {avg:.2} ms, Spitze {max:.1} ms", step / 1200, world.units.len(), world.buildings.len());
        }
    }
    report(rows);
}

/// Großschlacht (nicht im normalen Testlauf): zwei Heere mit je `BATTLE_UNITS` (Standard 500)
/// Soldaten marschieren aufeinander zu und kämpfen, ohne Computergegner.
/// `cargo test --release -p server lastprofil_schlacht -- --ignored --nocapture`.
#[test]
#[ignore]
fn lastprofil_schlacht() {
    use crate::profile::{Phase, PhaseTimes};
    use std::time::Instant;
    let per_side: u32 = std::env::var("BATTLE_UNITS").ok().and_then(|s| s.parse().ok()).unwrap_or(500);
    let seconds: u32 = std::env::var("BATTLE_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(180);
    let text = std::fs::read_to_string(format!("{}/maps/4-player-zufall-256-682070261.txt", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let map = GameMap::parse(&text).unwrap();
    let economy = Economy::parse(crate::economy::ECONOMY_JSON).unwrap();
    let spawns = map.spawns.clone();
    let mut world = World::new(map, economy);
    world.spawn_player_at(1, spawns[0]);
    world.spawn_player_at(2, spawns[1]);
    let kinds = [protocol::UnitKind::Spearman, protocol::UnitKind::Swordsman, protocol::UnitKind::Archer, protocol::UnitKind::Spearman, protocol::UnitKind::Crossbowman];
    let mut id = 100_000;
    let mut armies: Vec<Vec<u32>> = Vec::new();
    for (player, home) in [(1u32, spawns[0]), (2, spawns[1])] {
        let mut ids = Vec::new();
        // Freie Felder in Ringen um den Startpunkt (abseits des Bergfrieds).
        let mut r = 8i64;
        while ids.len() < per_side as usize && r < 80 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs().max(dy.abs()) != r || ids.len() >= per_side as usize {
                        continue;
                    }
                    let (x, y) = (home.0 as i64 + dx, home.1 as i64 + dy);
                    if x < 0 || y < 0 || !world.map.nav.is_open(x as i32, y as i32) {
                        continue;
                    }
                    let kind = kinds[ids.len() % kinds.len()];
                    world.units.push(crate::world::Unit::new(id, player, kind, (x as f32 + 0.5, y as f32 + 0.5)));
                    ids.push(id);
                    id += 1;
                }
            }
            r += 1;
        }
        armies.push(ids);
    }
    let (ticks, _) = tokio::sync::broadcast::channel(64);
    // Beide Heere in die Mitte zwischen den Burgen.
    let mid = ((spawns[0].0 + spawns[1].0) as f32 / 2.0, (spawns[0].1 + spawns[1].1) as f32 / 2.0);
    for (i, ids) in armies.iter().enumerate() {
        let cmd = ClientMsg::MoveUnits { unit_ids: ids.clone(), x: mid.0, y: mid.1, fast: None, append: None };
        apply_command(&mut world, &ticks, i as u32 + 1, cmd).unwrap();
    }
    let dt = 0.05;
    let mut rows: Vec<(u32, PhaseTimes)> = Vec::new();
    for step in 0..(seconds as f32 / dt) as u32 {
        let started = Instant::now();
        let mut phases = PhaseTimes::default();
        world.phase_us = PhaseTimes::default();
        world.step(dt);
        phases.merge(&world.phase_us);
        phases.time(Phase::Send, || {
            let _ = world.take_events();
            let _ = world.take_dirty_stocks();
            let _ = world.snapshot();
        });
        rows.push((started.elapsed().as_micros() as u32, phases));
        if step % (10 * 20) == 0 {
            let last: Vec<u32> = rows.iter().rev().take(200).map(|r| r.0).collect();
            let avg = last.iter().sum::<u32>() as f32 / last.len() as f32 / 1000.0;
            let max = *last.iter().max().unwrap() as f32 / 1000.0;
            println!("s {:>3}: {} Einheiten, Schnitt {avg:.2} ms, Spitze {max:.1} ms", step / 20, world.units.len());
        }
    }
    report(rows);
}

/// Echter Spielstand (Spieldatei aus Admin „Exportieren“) im echten Takt, mit Computergegnern
/// wie im Spiel (nicht im normalen Testlauf):
/// `SAVE_FILE=/pfad/spiel.json cargo test --release -p server lastprofil_spielstand -- --ignored --nocapture`.
/// SAVE_SECONDS (Standard 120): so lange laufen lassen.
#[test]
#[ignore]
fn lastprofil_spielstand() {
    use crate::profile::{Phase, PhaseTimes};
    use std::time::{Duration, Instant};
    let path = std::env::var("SAVE_FILE").expect("SAVE_FILE fehlt");
    let seconds: u32 = std::env::var("SAVE_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
    let mut file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let map_text = file["map_text"].as_str().unwrap().to_string();
    let seats: Vec<super::Seat> = file["slots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let level: AiLevel = serde_json::from_value(s.get("computer")?.clone()).ok()?;
            Some(super::Seat {
                player: i as u32 + 1,
                level,
                personality: s["personality"].as_str().unwrap_or("").to_string(),
                daring: serde_json::from_value(s["daring"].clone()).ok().flatten(),
                helpfulness: serde_json::from_value(s["helpfulness"].clone()).ok().flatten(),
                growth: serde_json::from_value(s["growth"].clone()).ok().flatten(),
            })
        })
        .collect();
    let save: crate::world::SaveGame = serde_json::from_value(file["save"].take()).unwrap();
    let economy = Economy::parse(crate::economy::ECONOMY_JSON).unwrap();
    let mut world = World::from_save(GameMap::parse(&map_text).unwrap(), economy, save).unwrap();
    let all = super::personality::parse(super::personality::PERSONALITIES_JSON).unwrap();
    let mut ais = super::computers(&seats, &all, &world.economy);
    println!("{} Einheiten, {} Gebäude, {} Computer", world.units.len(), world.buildings.len(), ais.len());
    let (ticks, _) = tokio::sync::broadcast::channel(64);
    let dt = 0.05;
    let mut rows: Vec<(u32, PhaseTimes)> = Vec::new();
    for step in 0..(seconds as f32 / dt) as u32 {
        let started = Instant::now();
        let mut phases = PhaseTimes::default();
        phases.time(Phase::Ai, || {
            let thinking = Instant::now();
            for ai in &mut ais {
                if world.is_eliminated(ai.player) {
                    continue;
                }
                if ai.due(dt) && thinking.elapsed() > Duration::from_millis(8) {
                    ai.postpone(dt);
                    continue;
                }
                world.self_carry.insert(ai.player);
                for cmd in ai.think(&world, dt) {
                    let _ = apply_command(&mut world, &ticks, ai.player, cmd);
                }
            }
        });
        world.phase_us = PhaseTimes::default();
        world.step(dt);
        phases.merge(&world.phase_us);
        phases.time(Phase::Send, || {
            let _ = world.take_events();
            let _ = world.take_dirty_stocks();
            let _ = world.snapshot();
        });
        if step % 40 == 0 {
            phases.time(Phase::Castle, || world.castle_status(1));
        }
        rows.push((started.elapsed().as_micros() as u32, phases));
        if step % (10 * 20) == 0 {
            let last: Vec<u32> = rows.iter().rev().take(200).map(|r| r.0).collect();
            let avg = last.iter().sum::<u32>() as f32 / last.len() as f32 / 1000.0;
            let max = *last.iter().max().unwrap() as f32 / 1000.0;
            println!("s {:>3}: {} Einheiten, Schnitt {avg:.2} ms, Spitze {max:.1} ms", step / 20, world.units.len());
        }
    }
    report(rows);
}

/// Rechenzeit je Teilschritt zusammenfassen: Schnitt, Spitze, langsamste Ticks.
fn report(mut rows: Vec<(u32, crate::profile::PhaseTimes)>) {
    use crate::profile::{PHASE_COUNT, PHASE_NAMES};
    let n = rows.len() as f32;
    let mut sum = [0u64; PHASE_COUNT];
    let mut max = [0u32; PHASE_COUNT];
    for (_, p) in &rows {
        for i in 0..PHASE_COUNT {
            sum[i] += p.0[i] as u64;
            max[i] = max[i].max(p.0[i]);
        }
    }
    let mut order: Vec<usize> = (0..PHASE_COUNT).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sum[i]));
    println!("{:<12} {:>9} {:>9}", "Teil", "Schnitt", "Spitze");
    for i in order {
        println!("{:<12} {:>7.3}ms {:>7.1}ms", PHASE_NAMES[i], sum[i] as f32 / n / 1000.0, max[i] as f32 / 1000.0);
    }
    let late = rows.iter().filter(|r| r.0 > 50_000).count();
    let over10 = rows.iter().filter(|r| r.0 > 10_000).count();
    println!("Ticks: {}, über 10 ms: {over10}, über 50 ms: {late}", rows.len());
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    for (total, p) in rows.iter().take(15) {
        let mut parts: Vec<(usize, u32)> = p.0.iter().copied().enumerate().filter(|&(_, v)| v > 500).collect();
        parts.sort_by_key(|&(_, v)| std::cmp::Reverse(v));
        let text: Vec<String> = parts.iter().map(|&(i, v)| format!("{} {:.1}", PHASE_NAMES[i], v as f32 / 1000.0)).collect();
        println!("{:>6.1} ms: {}", *total as f32 / 1000.0, text.join(", "));
    }
}


#[test]
fn baut_belagerungsgeraete_wenn_der_gegner_zu_ist() {
    let map = GameMap::parse(MAP).unwrap();
    let economy = Economy::parse(crate::economy::ECONOMY_JSON).unwrap();
    let spawns = map.spawns.clone();
    let mut world = World::new(map, economy);
    world.spawn_player_at(1, spawns[0]);
    world.spawn_player_at(2, spawns[1]);
    let goods: Vec<protocol::GoodAmount> = [protocol::Good::Wood, protocol::Good::Boards, protocol::Good::Stone, protocol::Good::Iron]
        .into_iter()
        .map(|good| protocol::GoodAmount { good, amount: 400 })
        .collect();
    world.admin_give(1, &goods, 3000);
    world.place_building_rotated(1, BuildingKind::Storehouse, spawns[0].0 + 8, spawns[0].1 + 8, 0, 1).ok();
    let mut ai = Computer::with_level(1, AiLevel::Hard, &world.economy);
    // So tun, als wäre die Burg des Gegners schon zu.
    ai.siege_wanted = true;
    ai.next_siege_check = f32::MAX;
    let (ticks, _) = tokio::sync::broadcast::channel(64);
    let dt = 0.25;
    let mut engine = false;
    for _ in 0..(8.0 * 60.0 / dt) as u32 {
        world.self_carry.insert(1);
        for cmd in ai.think(&world, dt) {
            let _ = apply_command(&mut world, &ticks, 1, cmd);
        }
        world.step(dt);
        let _ = world.take_events();
        let _ = world.take_dirty_stocks();
        if world.units.iter().any(|u| u.owner == 1 && u.kind == protocol::UnitKind::Catapult) {
            engine = true;
            break;
        }
    }
    assert!(count(&world, BuildingKind::SiegeWorkshop) >= 1, "Werkstatt gebaut");
    assert!(world.units.iter().any(|u| u.owner == 1 && u.kind == protocol::UnitKind::Builder), "Baumeister ausgebildet");
    assert!(engine, "ein Katapult steht");
}


/// Flache Karte `w` x `h` für Einzeltests, Gelände und Vorkommen je Feld.
fn flat_world(w: usize, h: usize, spawns: &[(u32, u32)], water: impl Fn(usize, usize) -> bool, forest: impl Fn(usize, usize) -> bool) -> World {
    let terrain: Vec<String> = (0..h).map(|y| (0..w).map(|x| if water(x, y) { '~' } else { '0' }).collect()).collect();
    let resources: Vec<String> = (0..h).map(|y| (0..w).map(|x| if forest(x, y) { 'W' } else { '.' }).collect()).collect();
    let spawn: Vec<String> = spawns.iter().map(|s| format!("spawn {} {}", s.0, s.1)).collect();
    let text = format!("{}\n[terrain]\n{}\n[resources]\n{}\n", spawn.join("\n"), terrain.join("\n"), resources.join("\n"));
    let map = GameMap::parse(&text).unwrap();
    let economy = Economy::parse(crate::economy::ECONOMY_JSON).unwrap().without_people().without_build_radius();
    let mut world = World::new(map, economy);
    for (i, &s) in spawns.iter().enumerate() {
        world.spawn_player_at(i as u32 + 1, s);
        world.give_everything_for_tests(i as u32 + 1);
    }
    world
}

fn keep_door(world: &World, p: u32) -> (u32, u32) {
    super::attack::keep_door(world, p).unwrap()
}

/// Ein Fluss trennt die beiden Burgen: der Computer schlägt eine Brücke, danach führt ein Weg hinüber.
#[test]
fn baut_eine_bruecke_zum_feind_ueber_den_fluss() {
    let mut world = flat_world(140, 70, &[(25, 35), (115, 35)], |x, _| (66..70).contains(&x), |_, _| false);
    let (ticks, _) = tokio::sync::broadcast::channel(64);
    let from = keep_door(&world, 1);
    let door = keep_door(&world, 2);
    let reaches = |world: &World| {
        let path = world.map.nav.find_path((from.0 as i32, from.1 as i32), (door.0 as i32, door.1 as i32));
        path.last().is_some_and(|&(x, y)| (x - door.0 as i32).abs() + (y - door.1 as i32).abs() <= 2)
    };
    assert!(!reaches(&world), "ohne Brücke gibt es keinen Weg");
    let mut ai = Computer::with_level(1, AiLevel::Hard, &world.economy);
    let stock = world.stock_state(1);
    let cmd = ai.plan_bridge(&world, &stock, &[], (from.0 as f32 + 0.5, from.1 as f32 + 0.5), door).expect("keine Brücke geplant");
    assert!(matches!(cmd, ClientMsg::PlaceBridge { w: 4, h: 1, .. }), "{cmd:?}");
    apply_command(&mut world, &ticks, 1, cmd).expect("Brücke abgelehnt");
    assert!(!reaches(&world), "erst eine Baustelle");
    let site = world.buildings.iter().find(|b| b.owner == 1 && b.kind == BuildingKind::Bridge).map(|b| b.id).expect("Baustelle");
    world.finish_bridge(site);
    assert!(reaches(&world), "auch mit Brücke kein Weg");
    // Gleich danach keine zweite.
    assert!(ai.plan_bridge(&world, &world.stock_state(1), &[], (from.0 as f32, from.1 as f32), door).is_none());
}

/// Eine eigene Brückenbaustelle: erst eine Belagerungswerkstatt, dann Baumeister hinschicken.
#[test]
fn schickt_baumeister_zur_brueckenbaustelle() {
    let mut world = flat_world(140, 70, &[(25, 35), (115, 35)], |x, _| (66..70).contains(&x), |_, _| false);
    world.give_everything_for_tests(1);
    let (ticks, _) = tokio::sync::broadcast::channel(64);
    apply_command(&mut world, &ticks, 1, ClientMsg::PlaceBridge { x: 66, y: 35, w: 4, h: 1 }).expect("Brücke passt");
    let site = world.buildings.iter().find(|b| b.kind == BuildingKind::Bridge).map(|b| b.id).unwrap();
    let mut ai = Computer::with_level(1, AiLevel::Hard, &world.economy);
    let mut cmds = Vec::new();
    ai.bridge_builders(&world, &world.stock_state(1), &mut cmds);
    assert_eq!(ai.extra.get(&BuildingKind::SiegeWorkshop), Some(&1), "will eine Werkstatt");
    world.place_building(1, BuildingKind::SiegeWorkshop, 40, 20).expect("Werkstatt passt");
    world.units.push(crate::world::Unit::new(70_000, 1, protocol::UnitKind::Builder, (45.5, 30.5)));
    let mut cmds = Vec::new();
    ai.bridge_builders(&world, &world.stock_state(1), &mut cmds);
    assert!(cmds.iter().any(|c| matches!(c, ClientMsg::BuildSite { building_id, unit_ids } if *building_id == site && unit_ids.contains(&70_000))), "{cmds:?}");
    assert!(cmds.iter().any(|c| matches!(c, ClientMsg::TrainUnits { kind: protocol::UnitKind::Builder, .. })), "bildet einen zweiten aus: {cmds:?}");
}

/// Ist der Wald um einen Holzfäller abgeholzt, zieht er zum nächsten Wald.
#[test]
fn holzfaeller_zieht_zum_naechsten_wald() {
    let mut world = flat_world(140, 140, &[(30, 30)], |_, _| false, |x, y| (85..115).contains(&x) && (85..115).contains(&y));
    let (ticks, _) = tokio::sync::broadcast::channel(64);
    let cutter = world.place_building_rotated(1, BuildingKind::Woodcutter, 50, 30, 0, 1).unwrap().id;
    let mut ai = Computer::with_level(1, AiLevel::Easy, &world.economy);
    let mut moved = None;
    for _ in 0..40 {
        for cmd in ai.think(&world, 5.0) {
            if let ClientMsg::MoveBuilding { building_id, .. } = cmd {
                assert_eq!(building_id, cutter);
                moved = Some(cmd.clone());
            }
            let _ = apply_command(&mut world, &ticks, 1, cmd);
        }
        if moved.is_some() {
            break;
        }
    }
    assert!(moved.is_some(), "Holzfäller ist nicht umgezogen");
    let b = world.buildings.iter().find(|b| b.id == cutter).unwrap();
    assert!(b.x >= 70 && b.y >= 70, "steht jetzt bei {},{}", b.x, b.y);
}

/// Nach einem abgebrochenen Angriff will er mehr Soldaten (und Essen für sie), und die
/// nächste Welle gegen denselben Gegner muss stärker sein.
#[test]
fn nach_abgebrochenem_angriff_eine_groessere_armee() {
    let world = flat_world(100, 100, &[(30, 30)], |_, _| false, |_, _| false);
    let mut ai = Computer::with_level(1, AiLevel::Normal, &world.economy);
    let before = ai.army_target();
    ai.attack_failed(&world, 2, 120.0);
    assert!(ai.army_target() > before, "{} nicht mehr als {before}", ai.army_target());
    assert!(ai.extra.get(&BuildingKind::Orchard).copied().unwrap_or(0) >= 1, "keine Obstplantage mehr fürs Heer");
    assert_eq!(ai.failed_power.get(&2).copied(), Some(120.0));
    for _ in 0..10 {
        ai.attack_failed(&world, 2, 80.0);
    }
    assert!(ai.army_target() <= before * 2, "höchstens doppelt so groß");
    assert_eq!(ai.failed_power.get(&2).copied(), Some(120.0), "die stärkste gescheiterte Welle zählt");
}

/// Verbündete Computer sehen die Angriffe des anderen und ziehen gegen denselben Gegner.
#[test]
fn verbuendete_stimmen_ihre_angriffe_ab() {
    let mut world = flat_world(200, 100, &[(30, 30), (30, 70), (170, 20), (170, 80)], |_, _| false, |_, _| false);
    world.set_team(1, 1);
    world.set_team(2, 1);
    let eco = Economy::parse(crate::economy::ECONOMY_JSON).unwrap();
    let mut ais = vec![Computer::with_level(1, AiLevel::Hard, &eco), Computer::with_level(2, AiLevel::Hard, &eco), Computer::with_level(3, AiLevel::Hard, &eco)];
    super::link(&mut ais);
    ais[0].post(&world, Some((4, 50.0, true)));
    let calls = ais[1].ally_calls(&world);
    assert_eq!(calls.len(), 1, "der Verbündete sieht den Angriff");
    assert_eq!(calls[0].target, 4);
    assert!(ais[2].ally_calls(&world).is_empty(), "ein Gegner sieht ihn nicht");
    // Das Ziel des Verbündeten geht vor (sonst wäre es der nähere Spieler 3).
    let from = (40.0, 50.0);
    assert_eq!(super::attack::choose_target(&world, 2, from, None).unwrap().0, 3);
    assert_eq!(super::attack::choose_target(&world, 2, from, Some(4)).unwrap().0, 4);
    // Zurückgezogen: weg von der Tafel.
    ais[0].post(&world, None);
    assert!(ais[1].ally_calls(&world).is_empty());
}
