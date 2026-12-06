//! Experiment: routing in the open pack.

use crate::common::open_pack_game;

#[test]
fn experiment_sofa_route() { for which in 0..3 {
    let mut game = open_pack_game();
    let sim = game.local_selected_sim().expect("selected");
    let sofa = crate::common::object_id(&game, 0x7F00_0051);
    let pos = |g: &sims_game::game::Game, id: u16| g.lot().world().objects[&id].position;
    eprintln!("sim {sim} at {:?}, sofa {sofa} at {:?}", pos(&game, sim), pos(&game, sofa));
    {
        let w = game.lot().world();
        eprintln!("rooms: {:?}", w.rooms.rooms.iter().map(|(k, r)| (*k, r.outdoors, r.tiles.len())).collect::<Vec<_>>());
        for (id, o) in &w.objects { if false { eprintln!("obj {id} guid {:#x} pos {:?} room {} fp {:?} flags {} cost {}", o.guid, o.position, o.data[29], o.footprint, o.data[8], o.data[10]); } }
    }
    let menu = game.lot_mut().pie_menu(sim, sofa).expect("menu");
    for e in &menu.entries { eprintln!("entry {:?}", e.action); }
    let chat = menu.entries.get(which).expect("chat").action.clone();
    let r = game.lot_mut().pick(sim, chat).expect("pick"); eprintln!("pick {r:?} queue={}", game.lot().world().objects[&sim].person.as_ref().unwrap().queue.len());
    for t in 0..120 {
        game.run(1);
        if t < 3 || t % 10 == 0 {
            let w = game.lot().world();
            let o = &w.objects[&sim];
            let p = o.person.as_ref().unwrap();
            eprintln!("t{t} sim at {:?} stopped={:?} errs={:?} active={} {} queue={} stack={:?} motives={:?} route={:?} w62={} ", o.position, game.stopped(), game.errors(), p.active.target, p.active.action, p.last.action, o.stack.iter().map(|f| (f.tree, f.node, f.primitive_state)).collect::<Vec<_>>(), p.motives.iter().map(|m| *m as i32).collect::<Vec<_>>(), w.routing.routes.get(&sim).map(|r| r.contexts.len()), p.data[62]);
        }
    }
}
}

#[test]
fn experiment_budget_fault() {
    let mut game = open_pack_game();
    for step in 0..10 {
        game.run(300);
        let w = game.lot().world();
        for id in [21u16, 22] {
            let o = &w.objects[&id];
            let p = o.person.as_ref().unwrap();
            eprintln!(
                "k{step} ask {:?} obj {id} g30={} g9={} pos {:?} active {} {} last {} motives {:?} errs {:?}",
                game.asking().map(|a| format!("{a:?}").chars().take(160).collect::<String>()), w.globals[30], w.globals[9], o.position, p.active.target, p.active.action, p.last.action,
                p.motives.iter().map(|m| *m as i32).collect::<Vec<_>>(), game.errors()
            );
        }
    }
}
