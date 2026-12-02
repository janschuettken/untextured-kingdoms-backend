//! Burggraben (`BuildingKind::Moat`).
//!
//! Ein Grabenstück ist ein gewöhnliches Gebäude der Gruppe Befestigung: ein Feld groß,
//! wird wie eine Mauer in Linien gezogen und sperrt das Feld für alle Einheiten am Boden,
//! auch für die eigenen. Alles Besondere steckt in den Daten (economy.json):
//! - Rüstung: Nahkampf richtet voll etwas aus (Feinde schütten den Graben zu), Fernkampf,
//!   Belagerung und Feuer gar nichts. Die Lebenspunkte sind also, wie tief er noch ist.
//! - Höhe fast 0: Pfeile fliegen darüber, auf ihm steht niemand.
//!
//! Zugeschüttet (0 Lebenspunkte) verschwindet das Stück, das Feld ist wieder begehbar.
//! Der Besitzer kann ihn wie eine Mauer ausbessern (tiefer graben) oder abreißen.
//! Belagerungsgeräte zielen nicht auf Gräben (`siege_target`).

#[cfg(test)]
mod tests {
    use crate::economy::Economy;
    use crate::map::GameMap;
    use crate::world::{Unit, World};
    use protocol::{AttackTarget, BuildingKind, UnitKind};

    /// 40 x 24 flach, Spieler 1 links oben, Spieler 2 rechts unten (weit weg vom Graben).
    fn world() -> World {
        let row = "0".repeat(40);
        let text = format!("spawn 1 1\nspawn 38 22\n{}", format!("{row}\n").repeat(24));
        let eco = Economy::parse(crate::economy::ECONOMY_JSON).unwrap().without_start_building().without_people().without_build_radius();
        let mut w = World::new(GameMap::parse(&text).unwrap(), eco);
        w.spawn_player(1);
        w.spawn_player(2);
        w.give_everything_for_tests(1);
        w
    }

    /// Graben quer über die ganze Karte in Spalte `x`.
    fn dig_column(w: &mut World, x: u32) -> Vec<u32> {
        (0..24).map(|y| w.place_building(1, BuildingKind::Moat, x, y).expect("Graben geht").id).collect()
    }

    fn king(w: &World, p: u32) -> u32 {
        w.units.iter().find(|u| u.owner == p && u.kind == UnitKind::King).unwrap().id
    }

    #[test]
    fn graben_sperrt_auch_die_eigenen() {
        let mut w = world();
        dig_column(&mut w, 10);
        assert!(!w.map.nav.is_open(10, 5), "Grabenfeld ist zu");
        let k = king(&w, 1);
        w.order_move(1, &[k], (20.5, 2.5));
        for _ in 0..20 * 30 {
            w.step(0.05);
        }
        let p = w.units.iter().find(|u| u.id == k).unwrap().pos;
        assert!(p.0 < 10.0, "König bleibt diesseits des Grabens: {p:?}");
    }

    #[test]
    fn feinde_schuetten_den_graben_im_nahkampf_zu() {
        let mut w = world();
        let ids = dig_column(&mut w, 10);
        let piece = ids[12];
        let hp = w.buildings.iter().find(|b| b.id == piece).unwrap().hp;
        // Bogenschützen können ihn nicht zuschütten: sie laufen nur hin.
        w.units.push(Unit::new(50_001, 2, UnitKind::Archer, (14.5, 12.5)));
        w.order_attack(2, &[50_001], AttackTarget::Building { id: piece });
        assert!(w.units.iter().find(|u| u.id == 50_001).unwrap().attack_order.is_none(), "Fernkampf schüttet nicht zu");
        // Speerträger schon.
        w.units.push(Unit::new(50_002, 2, UnitKind::Spearman, (11.5, 12.5)));
        w.units.push(Unit::new(50_003, 2, UnitKind::Spearman, (11.5, 11.5)));
        assert!(w.order_attack(2, &[50_002, 50_003], AttackTarget::Building { id: piece }));
        let mut filled = false;
        for _ in 0..20 * 600 {
            w.step(0.05);
            match w.buildings.iter().find(|b| b.id == piece) {
                Some(b) => assert!(b.hp <= hp),
                None => {
                    filled = true;
                    break;
                }
            }
        }
        assert!(filled, "Grabenstück ist zugeschüttet");
        assert!(w.map.nav.is_open(10, 12), "zugeschüttet: wieder begehbar");
        assert!(w.buildings.iter().any(|b| b.id == ids[11]), "die Nachbarn bleiben");
    }

    #[test]
    fn graben_brennt_nicht_und_gilt_als_befestigung() {
        let w = world();
        let def = w.economy.building(BuildingKind::Moat).expect("in economy.json");
        assert_eq!(def.category, protocol::BuildingCategory::Fortification);
        assert_eq!(w.economy.damage_against(100, protocol::DamageType::Fire, &def.at(1).armor), 0);
        assert_eq!(w.economy.damage_against(100, protocol::DamageType::Siege, &def.at(1).armor), 0);
        assert!(w.economy.damage_against(100, protocol::DamageType::Melee, &def.at(1).armor) > 0);
    }

    #[test]
    fn zugbruecke_ersetzt_den_graben_und_geht_wie_ein_tor() {
        let mut w = world();
        let ids = dig_column(&mut w, 10);
        let bridge = w.place_building(1, BuildingKind::Drawbridge, 10, 5).expect("Zugbrücke auf eigenem Graben").id;
        assert!(!w.buildings.iter().any(|b| b.id == ids[5]), "Grabenfeld ersetzt");
        assert!(w.map.nav.is_open(10, 5), "offen: begehbar");
        assert!(!w.map.nav.is_open(10, 6), "daneben bleibt Graben");
        // Der König kommt hinüber.
        let k = king(&w, 1);
        w.order_move(1, &[k], (20.5, 5.5));
        for _ in 0..20 * 30 {
            w.step(0.05);
        }
        assert!(w.units.iter().find(|u| u.id == k).unwrap().pos.0 > 15.0, "über die Zugbrücke");
        // Feinde nahe: sie geht hoch und sperrt.
        w.units.push(Unit::new(50_010, 2, UnitKind::Spearman, (14.5, 5.5)));
        w.step(0.05);
        let b = w.buildings.iter().find(|b| b.id == bridge).unwrap();
        assert!(!b.gate_open, "hochgezogen");
        assert!(!w.map.nav.is_open(10, 5), "zu: gesperrt");
    }

    #[test]
    fn zugbruecke_nicht_auf_fremdem_graben() {
        let mut w = world();
        dig_column(&mut w, 10);
        w.give_everything_for_tests(2);
        assert!(w.place_building(2, BuildingKind::Drawbridge, 10, 20).is_err());
    }
}
