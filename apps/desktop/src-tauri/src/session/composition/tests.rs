use super::*;

fn proposal(value: Value) -> Proposal {
    serde_json::from_value(value).unwrap()
}
fn page(title: &str, chart: bool) -> Value {
    let data = chart.then(|| json!({"labels":["North","South"],"values":[240,320]}));
    json!({"title":title, "body":"Production increased in both regions.", "caption":"Weekly totals", "chart":data})
}
fn series(n: usize) -> Proposal {
    proposal(
        json!({"op":"create","pages":(0..n).map(|i|page(&format!("Region {}",i+1),true)).collect::<Vec<_>>()}),
    )
}
fn submit(engine: &mut Engine, request: &str, proposal: Proposal) -> u64 {
    let turn = engine.begin(request).unwrap();
    engine.stage(turn, proposal).unwrap();
    engine.apply(turn).unwrap();
    turn
}
fn editing(engine: &mut Engine, change: Value) -> u64 {
    submit(engine, "Adjust the current draft", proposal(change))
}

#[test]
fn interrupt_steer_style_and_resume_only_the_remaining_pages() {
    let mut e = Engine::default();
    let goal = "Compare production by region";
    let first = submit(&mut e, goal, series(4));
    let initial = e.snapshot();
    assert_eq!(initial["selected"], 1);
    assert_eq!(initial["pending"], 3);
    assert_eq!(initial["pages"][0]["objects"][0]["points"], 42);
    assert_eq!(
        initial["pages"][0]["objects"][2]["values"],
        json!([240, 320])
    );
    e.advance(first).unwrap();
    let signal = e.signal();
    std::thread::spawn(move || signal.interrupt())
        .join()
        .unwrap();
    assert_eq!(e.snapshot()["paused"], true);
    assert!(e.advance(first).is_err());
    editing(&mut e, json!({"op":"select","page":1}));
    editing(
        &mut e,
        json!({"op":"replace_text","page":1,"object":2,"text":"New heading"}),
    );
    editing(
        &mut e,
        json!({"op":"size","page":1,"object":2,"points":6,"relative":true}),
    );
    editing(
        &mut e,
        json!({"op":"move_chart","page":1,"object":4,"x":64,"y":-24,"relative":true}),
    );
    let before_style = e.snapshot();
    assert_eq!(before_style["pending"], 2);
    assert_eq!(before_style["pages"][0]["objects"][2]["x"], 600);
    assert_eq!(before_style["pages"][0]["objects"][2]["y"], 208);
    editing(&mut e, json!({"op":"reuse_style","page":1}));
    let approved = e.snapshot();
    assert_eq!(approved["pages"][1]["objects"][0]["points"], 48);
    assert_eq!(approved["paused"], true);
    assert!(e.advance(first).is_err());
    let resume = editing(&mut e, json!({"op":"resume"}));
    assert_eq!(e.snapshot()["pending"], 1);
    e.advance(resume).unwrap();
    assert!(e.advance(resume).is_err());
    let done = e.snapshot();
    assert_eq!(done["goal"], goal);
    assert_eq!(done["pending"], 0);
    assert_eq!(done["pages"].as_array().unwrap().len(), 4);
    for (i, p) in done["pages"].as_array().unwrap().iter().enumerate() {
        let objects = &p["objects"];
        assert_eq!(objects[0]["points"], 48);
        if i == 0 {
            assert_eq!(objects[0]["text"], "New heading");
        } else {
            assert_eq!(objects[0]["text"], format!("Region {}", i + 1));
            assert_eq!(objects[2]["x"], 536);
        }
        assert_eq!(objects[2]["values"], json!([240, 320]));
        assert_eq!(objects[2]["labels"], json!(["North", "South"]));
    }
}

fn resize() -> Proposal {
    Proposal::Size {
        page: 1,
        object: 2,
        points: 52,
        relative: false,
    }
}
fn stage_resize(e: &mut Engine) -> u64 {
    let turn = e.begin("Set the heading to 52 points").unwrap();
    e.stage(turn, resize()).unwrap();
    turn
}
fn mutate(e: &mut Engine, edit: impl FnOnce(&mut Value)) {
    let mut state: Value = serde_json::from_slice(&e.store.bytes).unwrap();
    edit(&mut state);
    e.store.bytes = serde_json::to_vec(&state).unwrap();
}

#[test]
fn incomplete_or_malformed_proposals_cannot_smuggle_authority() {
    for raw in [
        r#"{"op":"undo","all":true}"#,
        r#"{"op":"resume","turn":3}"#,
        r#"{"op":"select","page":1,"page":2}"#,
        r#"{"op":"replace_text","page":1,"object":2,"text":"Other","op":"undo"}"#,
        r#"{"op":"size","page":1,"object":2,"points":1.5,"relative":true}"#,
        r#"{"op":"size","page":1,"object":2,"points":12}"#,
        r#"{"op":"reuse_style","page":1,"font":"Other"}"#,
        r#"{"op":"create","pages":[{"title":"Heading","body":"Text","caption":"","chart":null,"id":1}]}"#,
        r#"{"op":"create","pages":[{"title":"Heading","body":"Text","caption":"","chart":{"labels":["X"],"values":[1],"url":"external"}}]}"#,
        r#"{"op":"save","path":"other"}"#,
    ] {
        assert!(serde_json::from_str::<Proposal>(raw).is_err(), "{raw}");
    }
}

#[test]
fn reject_invalid_future_pages_before_creating_anything() {
    for invalid in [
        json!({"title":"  "}),
        json!({"caption":"X\u{202e}"}),
        json!({"body":"word ".repeat(600)}),
        json!({"title":"W".repeat(50)}),
        json!({"chart":{"labels":["A","a "],"values":[1,2]}}),
        json!({"chart":{"labels":["A"],"values":[]}}),
        json!({"chart":{"labels":["A"],"values":[9_007_199_254_740_992i64]}}),
        json!({"chart":{"labels":[],"values":[]}}),
    ] {
        let mut e = Engine::default();
        let turn = e.begin("Create a short report").unwrap();
        let mut next = page("Later", true);
        for (k, v) in invalid.as_object().unwrap() {
            next[k] = v.clone();
        }
        let create = proposal(json!({"op":"create","pages":[page("First",false),next]}));
        assert!(e.stage(turn, create).is_err());
        assert!(e.apply(turn).is_err());
        assert_eq!(e.snapshot()["revision"], 0);
        assert_eq!(e.snapshot()["pending"], 0);
    }
    let mut e = Engine::default();
    for count in [0, 33] {
        let turn = e.begin("Create").unwrap();
        assert!(e.stage(turn, series(count)).is_err());
    }
}

#[test]
fn selected_visible_object_role_geometry_and_fit_must_match() {
    let mut e = Engine::default();
    submit(&mut e, "Compare two regions", series(2));
    e.interrupt();
    let before = e.snapshot();
    for plan in [
        json!({"op":"select","page":6}),
        json!({"op":"reuse_style","page":6}),
        json!({"op":"replace_text","page":1,"object":7,"text":"Unknown"}),
        json!({"op":"replace_text","page":1,"object":4,"text":"Hidden data"}),
        json!({"op":"size","page":1,"object":4,"points":20,"relative":false}),
        json!({"op":"size","page":1,"object":2,"points":2147483647,"relative":true}),
        json!({"op":"size","page":1,"object":2,"points":90,"relative":false}),
        json!({"op":"size","page":1,"object":2,"points":-42,"relative":true}),
        json!({"op":"size","page":1,"object":2,"points":0,"relative":true}),
        json!({"op":"move_chart","page":1,"object":3,"x":600,"y":200,"relative":false}),
        json!({"op":"move_chart","page":1,"object":4,"x":-710,"y":0,"relative":true}),
        json!({"op":"move_chart","page":1,"object":4,"x":-70,"y":0,"relative":true}),
        json!({"op":"move_chart","page":1,"object":4,"x":0,"y":80,"relative":true}),
        json!({"op":"move_chart","page":1,"object":4,"x":2147483647,"y":232,"relative":false}),
        json!({"op":"move_chart","page":1,"object":4,"x":2147483647,"y":0,"relative":true}),
    ] {
        let turn = e.begin("Update current item").unwrap();
        assert!(e.stage(turn, proposal(plan.clone())).is_err(), "{plan}");
        assert_eq!(before, e.snapshot());
    }
    let turn = e.begin("Start another draft").unwrap();
    assert!(e.stage(turn, series(1)).is_err());
    assert_eq!(before, e.snapshot());
}

#[test]
fn undo_restores_verified_edits_without_restarting_pending_work() {
    let mut e = Engine::default();
    let turn = submit(&mut e, "Report", series(3));
    let original = e.snapshot();
    submit(&mut e, "Resize", resize());
    editing(
        &mut e,
        json!({"op":"replace_text","page":1,"object":5,"text":"Audited total"}),
    );
    let edited = e.snapshot();
    assert_eq!(edited["pages"][0]["objects"][0]["points"], 52);
    assert_eq!(edited["pages"][0]["objects"][3]["text"], "Audited total");
    editing(&mut e, json!({"op":"reuse_style","page":1}));
    editing(&mut e, json!({"op":"undo"}));
    assert_eq!(e.snapshot()["pages"], edited["pages"]);
    editing(&mut e, json!({"op":"undo"}));
    editing(&mut e, json!({"op":"undo"}));
    assert_eq!(e.snapshot()["pages"], original["pages"]);
    assert_eq!(e.snapshot()["paused"], true);
    assert!(e.advance(turn).is_err());
    editing(&mut e, json!({"op":"resume"}));
    assert_eq!(e.snapshot()["pages"][1]["objects"][0]["points"], 42);
    assert_eq!(e.snapshot()["pages"][1]["objects"][3]["points"], 14);
    editing(&mut e, json!({"op":"undo"}));
    assert_eq!(e.snapshot()["pages"], original["pages"]);
    assert_eq!(e.snapshot()["paused"], true);
}

#[test]
fn an_outside_edit_breaks_undo_history_and_old_ids_are_never_recycled() {
    let mut e = Engine::default();
    submit(&mut e, "Original", series(1));
    editing(&mut e, json!({"op":"undo"}));
    submit(&mut e, "Next", series(1));
    let page = e.snapshot()["pages"][0].clone();
    assert_eq!(page["id"], 6);
    let turn = e.begin("Resize").unwrap();
    assert!(e.stage(turn, resize()).is_err());
    mutate(&mut e, |v| {
        v["pages"][0]["objects"][1]["text"] = json!("Independent update")
    });
    let turn = e.begin("Undo").unwrap();
    assert_eq!(e.stage(turn, Proposal::Undo {}), Err(UNDO));
    editing(
        &mut e,
        json!({"op":"size","page":6,"object":7,"points":48,"relative":false}),
    );
    editing(&mut e, json!({"op":"undo"}));
    let turn = e.begin("Undo again").unwrap();
    assert_eq!(e.stage(turn, Proposal::Undo {}), Err(UNDO));
    assert_eq!(
        e.snapshot()["pages"][0]["objects"][1]["text"],
        "Independent update"
    );
}

#[test]
fn style_application_is_atomic_and_never_changes_chart_positions_or_unmatched_roles() {
    let mut e = Engine::default();
    let mut cover = page("Annual review", false);
    cover["caption"] = json!("");
    let initial =
        proposal(json!({"op":"create","pages":[cover,page("North",true),page("South",true)]}));
    let first = submit(&mut e, "Review", initial);
    assert_eq!(
        e.snapshot()["pages"][0]["objects"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(e.snapshot()["pages"][0]["objects"][0]["points"], 60);
    e.advance(first).unwrap();
    editing(&mut e, json!({"op":"select","page":1}));
    editing(
        &mut e,
        json!({"op":"size","page":1,"object":2,"points":72,"relative":false}),
    );
    let before = e.snapshot();
    let turn = e.begin("Apply that style").unwrap();
    assert!(e.stage(turn, Proposal::ReuseStyle { page: 1 }).is_err());
    assert_eq!(before, e.snapshot());
    editing(
        &mut e,
        json!({"op":"size","page":1,"object":2,"points":44,"relative":false}),
    );
    editing(&mut e, json!({"op":"reuse_style","page":1}));
    editing(&mut e, json!({"op":"resume"}));
    let next = e.snapshot();
    for index in [1, 2] {
        let objects = &next["pages"][index]["objects"];
        assert_eq!(objects[0]["points"], 44);
        assert_eq!(objects[1]["points"], 26);
        assert_eq!(objects[2]["x"], 536);
        assert_eq!(objects[3]["points"], 14);
    }
}

#[test]
fn a_late_planner_reply_or_old_preview_cannot_consume_a_new_turn() {
    let mut e = Engine::default();
    let initial = e.begin("Start a report").unwrap();
    let current = e.begin("Start another report").unwrap();
    assert_eq!(e.stage(initial, series(1)), Err(STOPPED));
    e.stage(current, series(2)).unwrap();
    assert_eq!(e.stage(current, series(1)), Err(STOPPED));
    assert_eq!(e.apply(initial), Err(STOPPED));
    e.apply(current).unwrap();
    assert_eq!(e.apply(current), Err(STOPPED));
    assert_eq!(e.snapshot()["revision"], 1);
    let first = stage_resize(&mut e);
    let next = stage_resize(&mut e);
    assert_eq!(e.apply(first), Err(STOPPED));
    e.apply(next).unwrap();
    assert_eq!(e.snapshot()["revision"], 2);
    assert_eq!(e.snapshot()["pages"][0]["objects"][0]["points"], 52);
    let stopped = e.begin("Resume").unwrap();
    e.stage(stopped, Proposal::Resume {}).unwrap();
    e.signal().interrupt();
    assert_eq!(e.apply(stopped), Err(STOPPED));
    assert_eq!(e.snapshot()["pending"], 1);
}

#[test]
fn stop_at_each_commit_boundary_never_replays_a_write() {
    for at in 0..4 {
        let mut e = Engine::default();
        let id = e.begin("Create a series").unwrap();
        if at == 0 {
            e.interrupt();
            assert_eq!(e.stage(id, series(2)), Err(STOPPED));
        } else {
            e.stage(id, series(2)).unwrap();
            if at == 1 {
                e.interrupt();
                assert_eq!(e.apply(id), Err(STOPPED));
            } else {
                let permit = e.issue(id).unwrap();
                if at == 2 {
                    e.interrupt();
                }
                e.store.execute(permit);
                if at == 3 {
                    e.interrupt();
                }
                assert!(e.issued.is_some());
                assert_eq!(e.reconcile(), if at == 3 { Ok(()) } else { Err(STOPPED) });
            }
        }
        assert_eq!(
            e.snapshot()["pages"].as_array().unwrap().len(),
            usize::from(at == 3)
        );
        assert_eq!(e.snapshot()["paused"], at == 3);
        assert!(e.advance(id).is_err());
        assert!(e.apply(id).is_err());
    }
}

#[test]
fn expired_or_changed_target_cannot_reach_dispatch() {
    for change in 0..4 {
        let mut e = Engine::default();
        submit(&mut e, "Report", series(1));
        let turn = stage_resize(&mut e);
        match change {
            0 => e.preview.as_mut().unwrap().expected.expires = Instant::now(),
            1 => e.store.owner += 1,
            2 => e.store.revision += 1,
            _ => mutate(&mut e, |v| v["pages"][0]["objects"][0]["id"] = json!(33)),
        }
        let before = e.snapshot();
        assert!(e.apply(turn).is_err());
        assert_eq!(e.snapshot(), before);
        assert_eq!(
            e.controller.state(),
            skydive_controller::ControllerState::Idle
        );
    }
}

#[test]
fn delayed_or_missing_readback_locks_every_operation_even_after_stop() {
    let mut e = Engine::default();
    let turn = e.begin("Report").unwrap();
    e.stage(turn, series(2)).unwrap();
    let permit = e.issue(turn).unwrap();
    assert_eq!(e.reconcile(), Err(UNKNOWN)); // the actuator has not written yet
    assert_eq!(e.snapshot()["revision"], 0);
    assert!(e.apply(turn).is_err());
    e.store.execute(permit);
    let receipt = e.store.receipt.take();
    e.interrupt();
    assert_eq!(e.reconcile(), Err(UNKNOWN));
    assert_eq!(e.begin("Create again"), Err(UNKNOWN));
    assert_eq!(e.snapshot()["unresolved"], true);
    e.store.receipt = Some((999, 1));
    assert_eq!(e.reconcile(), Err(UNKNOWN));
    e.store.receipt = receipt;
    e.reconcile().unwrap();
    assert_eq!(e.snapshot()["revision"], 1);
    assert_eq!(e.snapshot()["paused"], true);
    assert!(e.advance(turn).is_err());
    assert!(e.reconcile().is_err());
    editing(&mut e, json!({"op":"resume"}));
    assert_eq!(e.snapshot()["revision"], 2);
}

#[test]
fn a_different_store_or_replaced_object_cannot_settle_an_issued_receipt() {
    for replace_owner in [true, false] {
        let mut e = Engine::default();
        submit(&mut e, "Report", series(1));
        let id = stage_resize(&mut e);
        let permit = e.issue(id).unwrap();
        e.store.execute(permit);
        let bytes = e.store.bytes.clone();
        let owner = e.store.owner;
        if replace_owner {
            e.store.owner += 1;
        } else {
            mutate(&mut e, |v| v["pages"][0]["objects"][0]["id"] = json!(42));
        }
        assert_eq!(e.reconcile(), Err(UNKNOWN));
        assert_eq!(e.begin("Another request"), Err(UNKNOWN));
        e.store.owner = owner;
        e.store.bytes = bytes;
        e.reconcile().unwrap();
        assert_eq!(e.snapshot()["revision"], 2);
    }
}

#[test]
fn verifying_the_full_draft_detects_changed_bystanders_and_hidden_work() {
    for queued in [true, false] {
        let mut e = Engine::default();
        submit(&mut e, "Report", series(2));
        let id = stage_resize(&mut e);
        let permit = e.issue(id).unwrap();
        e.store.execute(permit);
        mutate(&mut e, |v| {
            let list = if queued { "pending" } else { "pages" };
            v[list][0]["objects"][1]["text"] = json!("Unapproved edit");
        });
        assert_eq!(e.reconcile(), Err(CHANGED));
        assert!(e.history.is_empty());
        assert!(e.advance(id).is_err());
        assert!(!e.snapshot()["unresolved"].as_bool().unwrap());
    }
}

#[test]
fn palette_is_a_single_verified_draft_property_across_pause_undo_and_continuation() {
    let mut e = Engine::default();
    let repaint = |palette| Proposal::Restyle { palette };
    let turn = e.begin("Change the colors").unwrap();
    assert!(e.stage(turn, repaint(Palette::Ink)).is_err());
    submit(&mut e, "Review", series(3));
    e.interrupt();
    submit(&mut e, "Update the title size", resize());
    editing(
        &mut e,
        json!({"op":"move_chart","page":1,"object":4,"x":64,"y":-24,"relative":true}),
    );
    let original = e.store.read().unwrap().draft;
    assert_eq!(e.snapshot()["palette"], "harbor");
    let ink = editing(&mut e, json!({"op":"restyle","palette":"ink"}));
    assert_eq!(e.snapshot()["palette"], "ink");
    assert_eq!(e.snapshot()["paused"], true);
    assert!(e.advance(ink).is_err());
    let mut intended = original.clone();
    intended.palette = Palette::Ink;
    assert_eq!(e.store.read().unwrap().draft, intended);
    let again = e.begin("Use the same colors").unwrap();
    assert!(e.stage(again, repaint(Palette::Ink)).is_err());
    editing(&mut e, json!({"op":"undo"}));
    assert_eq!(e.store.read().unwrap().draft, original);
    submit(&mut e, "Use warmer colors", repaint(Palette::Clay));
    let resume = editing(&mut e, json!({"op":"resume"}));
    e.advance(resume).unwrap();
    let done = e.snapshot();
    assert_eq!(done["palette"], "clay");
    assert_eq!(done["pending"], 0);
    assert_eq!(done["goal"], "Review");
    assert_eq!(done["pages"][0]["objects"][0]["points"], 52);
    assert_eq!(done["pages"][0]["objects"][2]["x"], 600);
    submit(&mut e, "Restore default colors", repaint(Palette::Harbor));
    assert_eq!(e.snapshot()["palette"], "harbor");
    assert_eq!(e.snapshot()["pages"], done["pages"]);
}

#[test]
fn restyle_rejects_untrusted_colors_stale_selection_and_late_or_missing_receipts() {
    for raw in [
        r##"{"op":"restyle","palette":"#000000"}"##,
        r#"{"op":"restyle","palette":"INK"}"#,
        r#"{"op":"restyle","palette":"ink","points":18}"#,
        r#"{"op":"restyle","palette":"ink","palette":"clay"}"#,
    ] {
        assert!(serde_json::from_str::<Proposal>(raw).is_err());
    }
    let mut e = Engine::default();
    let first = submit(&mut e, "Review", series(3));
    e.advance(first).unwrap();
    e.interrupt();
    let stage = |engine: &mut Engine| {
        let id = engine.begin("Change palette").unwrap();
        engine
            .stage(
                id,
                Proposal::Restyle {
                    palette: Palette::Clay,
                },
            )
            .unwrap();
        id
    };
    let stale = stage(&mut e);
    mutate(&mut e, |v| v["selected"] = json!(1));
    assert_eq!(e.apply(stale), Err(CHANGED));
    assert_eq!(e.snapshot()["palette"], "harbor");
    let interrupted = stage(&mut e);
    e.interrupt();
    assert_eq!(e.apply(interrupted), Err(STOPPED));
    assert_eq!(e.snapshot()["palette"], "harbor");

    let id = stage(&mut e);
    let permit = e.issue(id).unwrap();
    e.store.execute(permit);
    let receipt = e.store.receipt.take();
    e.interrupt();
    assert_eq!(e.reconcile(), Err(UNKNOWN));
    assert_eq!(e.begin("Resume"), Err(UNKNOWN));
    e.store.receipt = receipt;
    e.reconcile().unwrap();
    assert_eq!(e.snapshot()["palette"], "clay");
    assert_eq!(e.snapshot()["paused"], true);
    assert!(e.apply(id).is_err());
}
