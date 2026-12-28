use crate::test_support::run_all;
use serde_json::json;

use super::*;
use crate::Services;
use crate::dialogs::{apply_commands, face_sel, face_sel_on, for_feature as edit_dialog};

fn app_with(cmds: &[(&str, Value)]) -> SolveApp {
    let mut s = solidcraft_engine_app::session();
    for (id, p) in cmds {
        s.execute(id, p).unwrap();
    }
    SolveApp::new(s, Services::default())
}

/// A face pick places a boss; optional values left empty take the rule; ribs only with a count;
/// Edit Feature keeps the direction and refills the values.
#[test]
fn boss_from_a_face_pick() {
    let mut app = app_with(&[("solid.box", json!({"length": 60, "width": 60, "height": 3}))]);
    app.session.selection = face_sel(&app.session, Vec3::new(30.0, 30.0, 3.0)).into_iter().collect();
    app.start("plastic.boss");
    let mut d = app.dialog.clone().unwrap();
    assert_eq!(d.primary().map(|p| p.0), Some("Height"));
    let c = apply_commands(&app, &d).unwrap();
    let p = &c[0].1;
    assert_eq!(p["position"], json!([30.0, 30.0, 3.0]));
    assert_eq!(p["hole_diameter"], "3 mm");
    assert!(p.get("draft").is_none() && p.get("ribs").is_none(), "{p}");
    if let Kind::Plastic(Pl::Boss { ribs, .. }) = &mut d.kind {
        *ribs = "4".into();
    }
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].1["ribs"], "4");
    run_all(&mut app, c);
    let f = app.session.doc.features.last().unwrap().clone();
    let e = edit_dialog(&app, f.id, None).unwrap();
    assert!(matches!(&e.kind, Kind::Plastic(Pl::Boss { ribs, .. }) if ribs == "4"));
    let c = apply_commands(&app, &e).unwrap();
    assert_eq!(c[0].0, "timeline.redefine");
    assert_eq!(c[0].1["params"]["direction"], json!([0.0, 0.0, 1.0]));
}

/// Edit Feature on a boss whose ribs were given a count but no sizes (as a command or a script
/// leaves them) keeps the boss's own sizes on OK. The dialog showed 1, 3 and 1 mm there, and OK
/// wrote them in: a 10 mm boss's 1.5 mm ribs, 5 mm long and up to its top, became 1 mm thick,
/// 3 mm long and 1 mm below it. A boss with no ribs still offers those sizes for new ribs.
#[test]
fn editing_a_boss_keeps_the_rib_sizes_it_left_to_the_boss() {
    let mut app = app_with(&[
        ("solid.box", json!({"length": 60, "width": 60, "height": 3})),
        ("plastic.boss", json!({"position": [30, 30, 3], "diameter": 10, "height": 12, "hole_diameter": 4, "ribs": 4})),
    ]);
    let volume = |app: &mut SolveApp| app.session.execute("inspect.measure", &json!({})).unwrap()["total"]["volume_mm3"].as_f64().unwrap();
    let before = volume(&mut app);
    let id = app.session.doc.features.last().unwrap().id;
    let e = edit_dialog(&app, id, None).unwrap();
    let c = apply_commands(&app, &e).unwrap();
    let p = &c[0].1["params"];
    assert!(p.get("rib_thickness").is_none() && p.get("rib_length").is_none() && p.get("rib_offset").is_none(), "{p}");
    run_all(&mut app, c);
    assert!((volume(&mut app) - before).abs() < 1e-6, "OK changed the boss: {} mm³ before, {} after", before, volume(&mut app));
    // A boss without ribs, or with a count of 0: adding them in Edit Feature starts from the
    // dialog's sizes.
    for ribs in [json!(null), json!(0)] {
        let app = app_with(&[
            ("solid.box", json!({"length": 60, "width": 60, "height": 3})),
            ("plastic.boss", json!({"position": [30, 30, 3], "diameter": 10, "height": 12, "ribs": ribs})),
        ]);
        let id = app.session.doc.features.last().unwrap().id;
        let e = edit_dialog(&app, id, None).unwrap();
        assert!(
            matches!(&e.kind, Kind::Plastic(Pl::Boss { rib_thickness, rib_length, rib_offset, .. })
            if rib_thickness == "1 mm" && rib_length == "3 mm" && rib_offset == "1 mm"),
            "ribs {ribs}"
        );
    }
}

/// Two bodies touching at the picked point: Edit Feature keeps the feature on the body it is on.
#[test]
fn edit_keeps_the_body_of_a_plastic_feature_where_two_bodies_touch() {
    for tool in ["plastic.boss", "plastic.rest", "plastic.snap_fit"] {
        let mut app = app_with(&[
            ("solid.box", json!({"length": 60, "width": 60, "height": 3, "corner": [0, 0, 3], "body_name": "Lid", "operation": "new_body"})),
            ("solid.box", json!({"length": 60, "width": 60, "height": 3, "body_name": "Base", "operation": "new_body"})),
        ]);
        app.session.selection = face_sel_on(&app.session, Some("Base"), Vec3::new(30.0, 30.0, 3.0)).into_iter().collect();
        app.start(tool);
        let c = apply_commands(&app, app.dialog.as_ref().unwrap()).unwrap();
        assert_eq!(c[0].1["body"], "Base", "{tool}");
        run_all(&mut app, c);
        app.dialog = None;
        let id = app.session.doc.features.last().unwrap().id;
        let e = edit_dialog(&app, id, None).unwrap();
        let c = apply_commands(&app, &e).unwrap();
        assert_eq!(c[0].1["params"]["body"], "Base", "{tool}");
    }
}

/// Paint the same host used when the tool is opened from the application ribbon.
#[test]
fn boss_panel_shows_its_fields_and_shared_actions() {
    let mut app = app_with(&[("solid.box", json!({"length":60,"width":60,"height":3}))]);
    app.session.selection = face_sel(&app.session, Vec3::new(30.0, 30.0, 3.0)).into_iter().collect();
    app.start("plastic.boss");
    let ctx = crate::fonts::test_context();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0));
    let mut textures = Default::default();
    let mut output = None;
    for _ in 0..5 {
        let mut frame = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| crate::dialogs::show(&mut app, ui.ctx()));
        crate::ui_kit::test_textures_update(&mut textures, &frame.textures_delta);
        frame.textures_delta.clear();
        output = Some(frame);
    }
    let frame = output.unwrap();
    let panel = app.viewport.dialog_rect.expect("open desktop panel");
    if let Some(path) = std::env::var_os("SOLIDCRAFT_BOSS_PANEL_EVIDENCE") {
        crate::ui_kit::test_raster(&ctx, frame.shapes.clone(), frame.pixels_per_point, panel.expand(5.0), &textures).save(path).unwrap();
    }
    let labels: Vec<_> = crate::test_support::text_shapes(&frame).map(|shape| shape.galley.text()).collect();
    for label in ["Height", "Cancel", "OK"] {
        assert!(labels.contains(&solidcraft_ui_text::tr_label(label)), "{labels:?}");
    }
}

/// A snap fit's catch points across the face; a groove takes its clearance; rests can be round
/// or rectangular.
#[test]
fn snap_lip_rest() {
    for n in [Vec3::Z, Vec3::X, Vec3::new(0.0, -1.0, 0.0)] {
        let dirs = hook_dirs(n);
        assert_eq!(dirs.len(), 4);
        assert!(dirs.iter().all(|(_, d)| d.dot(n).abs() < 1e-12 && (d.len() - 1.0).abs() < 1e-12));
    }
    let mut app = app_with(&[
        ("solid.box", json!({"length": 80, "width": 50, "height": 30})),
        ("solid.shell", json!({"faces": [[40, 25, 30]], "thickness": 2})),
    ]);
    app.session.selection = face_sel(&app.session, Vec3::new(1.0, 25.0, 30.0)).into_iter().collect();
    app.start("plastic.lip");
    let mut d = app.dialog.clone().unwrap();
    if let Kind::Plastic(Pl::Lip { groove, gap, .. }) = &mut d.kind {
        *groove = true;
        *gap = "0.2 mm".into();
    }
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].1["type"], "groove");
    assert_eq!(c[0].1["gap"], "0.2 mm");
    run_all(&mut app, c);
    let mut app = app_with(&[("solid.box", json!({"length": 40, "width": 40, "height": 4}))]);
    app.session.selection = face_sel(&app.session, Vec3::new(20.0, 20.0, 4.0)).into_iter().collect();
    app.start("plastic.snap_fit");
    let c = apply_commands(&app, app.dialog.as_ref().unwrap()).unwrap();
    assert_eq!(c[0].1["hook"], json!([1.0, 0.0, 0.0]));
    run_all(&mut app, c);
    app.dialog = None;
    app.session.selection = face_sel(&app.session, Vec3::new(5.0, 5.0, 4.0)).into_iter().collect();
    app.start("plastic.rest");
    let mut d = app.dialog.clone().unwrap();
    assert!(apply_commands(&app, &d).unwrap()[0].1.get("length").is_none(), "round");
    if let Kind::Plastic(Pl::Rest { round, diameter, width, .. }) = &mut d.kind {
        *diameter = "8 mm".into();
        *width = "17 mm".into();
        *round = false;
    }
    let rectangular = &apply_commands(&app, &d).unwrap()[0].1;
    assert_eq!(rectangular["length"], "15 mm");
    assert_eq!(rectangular["width"], "17 mm");
    if let Kind::Plastic(Pl::Rest { round, .. }) = &mut d.kind {
        *round = true;
    }
    let circular = &apply_commands(&app, &d).unwrap()[0].1;
    assert!(circular.get("length").is_none());
    assert_eq!(circular["width"], "8 mm");
}

#[test]
fn plastic_rule_literal_display_uses_document_units_and_keeps_expressions() {
    let mut doc = solidcraft_engine::doc::Document::default();
    for (units, source, shown) in [
        ("mm", "0.1 in", "2.54 mm"),
        ("mm", "0.14 in", "3.556 mm"),
        ("mm", "0.05 in", "1.27 mm"),
        ("in", "25.4 mm", "1 in"),
        ("in", "25.4", "1 in"),
        ("in", "2 * 1 mm", "2 * 1 mm"),
    ] {
        doc.units = units.into();
        assert_eq!(rule_length_display(&doc, source), shown);
    }
    doc.units = "mm".into();
    let original = "0.1 in";
    let shown = rule_length_display(&doc, original);
    assert_eq!(doc.eval(original, ValueKind::Length).unwrap(), doc.eval(&shown, ValueKind::Length).unwrap());
}

#[test]
fn plastic_rule_literal_display_does_not_round_editable_values() {
    let mut doc = solidcraft_engine::doc::Document::default();
    for unit in ["mm", "in"] {
        doc.units = unit.into();
        for number in ["0.123456789012345", "0.00000000000000000012"] {
            let original = format!("{number} {unit}");
            let shown = rule_length_display(&doc, &original);
            let (digits, suffix) = shown.split_once(' ').unwrap();
            let edited = format!("{digits}0 {suffix}");
            let expected = doc.eval(&original, ValueKind::Length).unwrap();
            assert_eq!(doc.eval(&shown, ValueKind::Length).unwrap(), expected, "{shown}");
            assert_eq!(doc.eval(&edited, ValueKind::Length).unwrap(), expected, "{edited}");
        }
    }
}

/// The rule manager edits a library rule into the design; Assign gives bodies a rule.
#[test]
fn plastic_rules_manage_and_assign() {
    let mut app = app_with(&[("solid.box", json!({"length": 10, "width": 10, "height": 10}))]);
    app.start("plastic.manage_rules");
    let d = app.dialog.clone().unwrap();
    assert!(apply_commands(&app, &d).is_ok());
    app.session.selection = vec![Sel::Body { name: "Body1".into() }];
    app.start("plastic.assign_rule");
    let c = apply_commands(&app, app.dialog.as_ref().unwrap()).unwrap();
    assert_eq!(c[0].1["bodies"], json!(["Body1"]));
    assert_eq!(c[0].1["rule"], "ABS (1.5mm)");
    run_all(&mut app, c);
}

/// Features stored with bare numbers (as the old Plastic Enclosure sample did) edit with their
/// units written out, and re-applying keeps the values (#1936).
#[test]
fn bare_numbers_show_their_units() {
    let mut app = app_with(&[
        ("solid.box", json!({"length": 80, "width": 50, "height": 30})),
        ("solid.shell", json!({"faces": [[40, 25, 30]], "thickness": 2})),
        ("plastic.lip", json!({"face": [1, 25, 30], "width": 1, "height": 2})),
        (
            "plastic.snap_fit",
            json!({"position": [40, 44, 2], "hook": [0, -1, 0], "length": 14, "thickness": 1.5, "width": 6, "catch_depth": 1, "catch_length": 2}),
        ),
        (
            "plastic.boss",
            json!({"position": [10, 10, 2], "diameter": 7, "height": 12, "hole_diameter": 2.5, "draft": 1, "ribs": 4, "rib_thickness": 1, "rib_length": 3, "rib_offset": 1}),
        ),
    ]);
    let ids: Vec<_> = app.session.doc.features.iter().rev().take(3).map(|f| f.id).collect();
    let (boss, snap, lip) = (ids[0], ids[1], ids[2]);
    let d = edit_dialog(&app, lip, None).unwrap();
    let before = apply_commands(&app, &d).unwrap();
    assert!(matches!(&d.kind, Kind::Plastic(Pl::Lip { width, height, .. }) if width == "1 mm" && height == "2 mm"));
    let d = edit_dialog(&app, snap, None).unwrap();
    assert!(matches!(&d.kind, Kind::Plastic(Pl::SnapFit { length, thickness, width, catch_depth, catch_length, .. })
        if length == "14 mm" && thickness == "1.5 mm" && width == "6 mm" && catch_depth == "1 mm" && catch_length == "2 mm"));
    let d = edit_dialog(&app, boss, None).unwrap();
    assert!(matches!(&d.kind, Kind::Plastic(Pl::Boss { diameter, height, hole_diameter, draft, ribs, rib_thickness, rib_length, rib_offset, .. })
        if diameter == "7 mm" && height == "12 mm" && hole_diameter == "2.5 mm" && draft == "1 deg" && ribs == "4"
            && rib_thickness == "1 mm" && rib_length == "3 mm" && rib_offset == "1 mm"));
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].1["params"]["diameter"], "7 mm");
    assert_eq!(c[0].1["params"]["draft"], "1 deg");
    assert_eq!(c[0].1["params"]["ribs"], "4");
    // Re-applying the dialog redefines the features in place (no new ones, no errors).
    let count = |app: &SolveApp| app.session.doc.features.len();
    let n = count(&app);
    run_all(&mut app, c);
    run_all(&mut app, before);
    assert_eq!(count(&app), n);
}

/// #1994: the Snap Fit dialog sends Base Height and New Body when set, nothing when not,
/// and Edit Feature refills them.
#[test]
fn snap_fit_base_height_and_new_body_dialog() {
    let mut app = app_with(&[("solid.box", json!({"length": 40, "width": 40, "height": 4}))]);
    app.session.selection = face_sel(&app.session, Vec3::new(20.0, 20.0, 4.0)).into_iter().collect();
    app.start("plastic.snap_fit");
    let mut d = app.dialog.clone().unwrap();
    let p = &apply_commands(&app, &d).unwrap()[0].1;
    assert!(p.get("base_height").is_none() && p.get("new_body").is_none(), "defaults send nothing: {p}");
    if let Kind::Plastic(Pl::SnapFit { base_height, new_body, .. }) = &mut d.kind {
        *base_height = "2 mm".into();
        *new_body = true;
    }
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].1["base_height"], "2 mm");
    assert_eq!(c[0].1["new_body"], true);
    run_all(&mut app, c);
    let f = app.session.doc.features.last().unwrap().clone();
    let e = edit_dialog(&app, f.id, None).unwrap();
    assert!(matches!(&e.kind, Kind::Plastic(Pl::SnapFit { base_height, new_body, .. }) if base_height == "2 mm" && *new_body));
}

/// Edit Feature keeps a snap fit's catch direction when it is none of the four the dialog lists
/// (a command or a script may give any direction across the face). OK sent the first listed one
/// instead, so the catch turned from (1, 1, 0) to +X.
#[test]
fn editing_a_snap_fit_keeps_a_catch_direction_the_dialog_does_not_list() {
    let mut app = app_with(&[
        ("solid.box", json!({"length": 40, "width": 40, "height": 4})),
        (
            "plastic.snap_fit",
            json!({"position": [20, 20, 4], "hook": [1, 1, 0], "length": 8, "thickness": 1.5, "width": 4, "catch_depth": 1, "catch_length": 2}),
        ),
    ]);
    let id = app.session.doc.features.last().unwrap().id;
    let e = edit_dialog(&app, id, None).unwrap();
    let c = apply_commands(&app, &e).unwrap();
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let hook: Vec<f64> = c[0].1["params"]["hook"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    assert!(hook.len() == 3 && (hook[0] - h).abs() < 1e-9 && (hook[1] - h).abs() < 1e-9 && hook[2].abs() < 1e-9, "{hook:?}");
    run_all(&mut app, c);
    let FeatureKind::SnapFit { hook, .. } = &app.session.doc.feature(id).unwrap().kind else { panic!("no snap fit") };
    assert!(hook.0.dist(Vec3::new(h, h, 0.0)) < 1e-9, "{:?}", hook.0);
    // A listed direction picked in the dialog still replaces it.
    let mut e = edit_dialog(&app, id, None).unwrap();
    if let Kind::Plastic(Pl::SnapFit { hook, .. }) = &mut e.kind {
        *hook = 2;
    }
    let c = apply_commands(&app, &e).unwrap();
    assert_eq!(c[0].1["params"]["hook"], json!([0.0, 1.0, 0.0]));
}

/// `shown_expr` adds the unit only to a bare number of a length or an angle.
#[test]
fn shown_expr_adds_units_to_bare_numbers() {
    use crate::dialogs::shown_expr;
    assert_eq!(shown_expr("2", ValueKind::Length), "2 mm");
    assert_eq!(shown_expr("-1.5", ValueKind::Length), "-1.5 mm");
    assert_eq!(shown_expr("5", ValueKind::Angle), "5 deg");
    assert_eq!(shown_expr("4", ValueKind::Unitless), "4");
    assert_eq!(shown_expr("2 mm", ValueKind::Length), "2 mm");
    assert_eq!(shown_expr("w * 2", ValueKind::Length), "w * 2");
    assert_eq!(shown_expr("", ValueKind::Length), "");
}

#[test]
fn inch_plastic_rule_edit_preserves_material_angles_and_stored_lengths() {
    let mut h = crate::scenario::Harness::new();
    h.app.run("plastic.manage_rules", json!({"name":"Test","thickness":"2","draft":"3","active":true})).unwrap();
    h.app.run("document.units", json!({"units":"in"})).unwrap();
    h.app.start("plastic.manage_rules");
    h.frames(3);
    let mut d = h.app.dialog.clone().unwrap();
    let unchanged = apply_commands(&h.app, &d).unwrap().remove(0).1;
    assert_eq!(unchanged["thickness"], json!("2 mm"));
    assert_eq!(unchanged["draft"], json!("3 deg"));
    let Kind::Plastic(Pl::Rules { values, .. }) = &mut d.kind else { panic!("no rules") };
    values[1] = "0.25".into();
    let changed = apply_commands(&h.app, &d).unwrap().remove(0).1;
    assert_eq!(changed["thickness"], json!("0.25 in"));
    assert_eq!(changed["draft"], unchanged["draft"]);
    assert_eq!(changed["material"], unchanged["material"]);
}

/// The hints the plastic dialogs show in an empty optional field ("from the rule", "at the
/// face", …) are in the user's language: each has a message.
#[test]
fn optional_field_hints_have_messages() {
    crate::i18n::install();
    let ja = solidcraft_ui_text::Locale::for_language("ja");
    for hint in ["no hole", "to the face", "from the rule", "none", "at the face", "solid"] {
        assert_ne!(ja.label(hint), hint, "`{hint}` has a Japanese message");
    }
}

/// A design in `units` whose profile has the personal rules `library` (#26238), with Manage Plastic
/// Rules open and its Personal rules section unfolded.
fn rule_manager(units: &str, library: &crate::personal_plastic_rules::Library) -> crate::scenario::Harness {
    let mut h = crate::scenario::Harness::new();
    h.app.home.open = false;
    if units != "mm" {
        h.app.run("document.units", json!({ "units": units })).unwrap();
    }
    h.app.preferences.personal_plastic_rules = library.clone();
    open_rule_manager(&mut h);
    h
}

fn open_rule_manager(h: &mut crate::scenario::Harness) {
    h.app.start("plastic.manage_rules");
    h.frames(4);
    // Opened again, the section is as it was left.
    if h.widget("Save new").is_none() {
        h.step(&json!({"click":{"handle":"dialog:section:sheet.personal_rules.title"}})).unwrap();
        h.frames(4);
    }
}

/// The manager's values: the material, then `PlasticRule::fields`.
fn rule_values(h: &mut crate::scenario::Harness) -> &mut Vec<String> {
    match &mut h.app.dialog.as_mut().expect("the rule manager is open").kind {
        Kind::Plastic(Pl::Rules { values, .. }) => values,
        _ => panic!("expected Manage Plastic Rules"),
    }
}

fn name_personal_rule(h: &mut crate::scenario::Harness, button: &str, name: &str) {
    h.frames(4);
    h.step(&json!({ "widget": button })).unwrap();
    h.step(&json!({"click":{"handle":"dialog:sheet.personal_rules.name"}})).unwrap();
    h.step(&json!({"key":"A","cmd":true})).unwrap();
    h.step(&json!({ "text": name })).unwrap();
    h.step(&json!({"click":{"handle":"dialog:ok"}})).unwrap();
    h.frames(2);
}

fn choose_personal_rule(h: &mut crate::scenario::Harness, name: &str) {
    h.step(&json!({"click":{"handle":"dialog:sheet.personal_rules.rule"}})).unwrap();
    h.step(&json!({"click":{"handle":format!("dialog:sheet.personal_rules.rule:{name}")}})).unwrap();
    h.frames(4);
}

fn personal_rules(h: &crate::scenario::Harness) -> Value {
    serde_json::to_value(&h.app.preferences.personal_plastic_rules).unwrap()
}

/// #26238: a rule made in one design was missing in the next one. Saved as a personal rule it is
/// offered in every design, with the same sizes in inches, and only OK adds it to the design.
#[test]
fn a_personal_plastic_rule_is_offered_in_other_designs() {
    let mut h = rule_manager("mm", &Default::default());
    let typed = ["PETG", "2", "0.5 * Thickness", "0.1", "1 mm", "Thickness + 0.5", "0.15 * Thickness", "3", "3.5 mm", "1.2 mm", "0.5 deg"];
    *rule_values(&mut h) = typed.map(String::from).to_vec();
    name_personal_rule(&mut h, "Save new", "PETG 2mm");
    let saved = json!([{"name":"PETG 2mm","material":"PETG","thickness":"2 mm","nominal_radius":"0.5 * Thickness","clearance":"0.1 mm",
        "knife_edge":"1 mm","reveal_height":"Thickness + 0.5 mm","thickness_variation":"0.15 * Thickness","draft":"3",
        "max_thickness":"3.5 mm","min_thickness":"1.2 mm","min_draft":"0.5 deg"}]);
    assert_eq!(personal_rules(&h), saved);
    assert!(h.app.session.doc.plastic.is_empty(), "saving a personal rule is a preference, not a design change");

    let mut other = rule_manager("in", &h.app.preferences.personal_plastic_rules);
    choose_personal_rule(&mut other, "PETG 2mm");
    assert!(other.app.session.doc.plastic.is_empty(), "picking a personal rule changes nothing in the design");
    other.step(&json!({"click":{"handle":"dialog:ok"}})).unwrap();
    other.frames(4);
    let doc = &other.app.session.doc;
    let rule = doc.plastic.rules.iter().find(|r| r.name == "PETG 2mm").expect("OK adds the rule to the design");
    assert_eq!((rule.material.as_str(), doc.plastic.active.as_ref()), ("PETG", None), "Active rule is off until turned on");
    let v = doc.plastic_values(&doc.param_values().0, rule).unwrap();
    for (got, want) in [
        (v.thickness, 2.0),
        (v.nominal_radius, 1.0),
        (v.clearance, 0.1),
        (v.knife_edge, 1.0),
        (v.reveal_height, 2.5),
        (v.thickness_variation, 0.3),
        (v.draft.to_degrees(), 3.0),
        (v.max_thickness, 3.5),
        (v.min_thickness, 1.2),
        (v.min_draft.to_degrees(), 0.5),
    ] {
        assert!((got - want).abs() < 1e-9, "{got}, expected {want}: {v:?}");
    }
}

/// A rule of an inch design keeps its inches, also for a number typed before the design's unit
/// changed; the design's rule of the same name is updated, not added again.
#[test]
fn a_personal_plastic_rule_keeps_its_units_and_updates_the_designs_rule_of_its_name() {
    let mut h = rule_manager("mm", &Default::default());
    h.app.dialog = None;
    h.app.run("plastic.manage_rules", json!({"name":"Shop","thickness":"1.5 mm","clearance":"Thickness / 10 + 0.1","active":true})).unwrap();
    h.app.run("document.units", json!({ "units": "in" })).unwrap();
    open_rule_manager(&mut h);
    rule_values(&mut h)[2] = "0.02".into();
    name_personal_rule(&mut h, "Save new", "Shop");
    let saved = personal_rules(&h);
    assert_eq!([&saved[0]["thickness"], &saved[0]["nominal_radius"]], [&json!("1.5 mm"), &json!("0.02 in")]);
    assert_eq!(saved[0]["clearance"], "Thickness / 10 + 0.1 mm", "typed in millimetres");

    let mut other = rule_manager("mm", &h.app.preferences.personal_plastic_rules);
    other.app.dialog = None;
    other.app.run("plastic.manage_rules", json!({"name":"Shop","thickness":"9 mm","active":true})).unwrap();
    other.app.run("plastic.manage_rules", json!({"name":"Last","thickness":"8 mm"})).unwrap();
    open_rule_manager(&mut other);
    choose_personal_rule(&mut other, "Shop");
    other.step(&json!({"click":{"handle":"dialog:ok"}})).unwrap();
    other.frames(4);
    let doc = &other.app.session.doc;
    assert_eq!((doc.plastic.rules.len(), doc.plastic.active.as_deref()), (2, Some("Shop")));
    let v = doc.plastic_values(&doc.param_values().0, &doc.plastic_rule("Shop").unwrap()).unwrap();
    assert!((v.thickness - 1.5).abs() < 1e-9 && (v.nominal_radius - 0.508).abs() < 1e-9 && (v.clearance - 0.25).abs() < 1e-9, "{v:?}");
}

#[test]
fn personal_plastic_rules_are_changed_renamed_and_deleted_without_touching_the_design() {
    let mut h = rule_manager("mm", &Default::default());
    name_personal_rule(&mut h, "Save new", "Mine");
    assert_eq!(personal_rules(&h)[0]["thickness"], "1.5 mm", "the library rule the manager opens with");
    // Values the design could not use are refused with a message, and the prompt stays.
    rule_values(&mut h)[1] = "-1".into();
    name_personal_rule(&mut h, "Save new", "Bad");
    assert_eq!(personal_rules(&h).as_array().unwrap().len(), 1);
    assert!(crate::personal_plastic_rules::name_prompt_open(h.app.dialog.as_ref()));
    assert!(h.widget(crate::tr!("plastic.personal_rules.invalid_values")).is_some());
    h.step(&json!({"click":{"handle":"dialog:cancel"}})).unwrap();
    h.frames(2);
    rule_values(&mut h)[1] = "2.5".into();
    h.frames(4);
    h.step(&json!({"click":{"handle":"dialog:sheet.personal_rules:overwrite"}})).unwrap();
    h.frames(2);
    assert_eq!(personal_rules(&h)[0]["thickness"], "2.5 mm");
    name_personal_rule(&mut h, "Rename", "Ours");
    assert_eq!(personal_rules(&h)[0]["name"], "Ours");
    h.step(&json!({"widget":"Delete"})).unwrap();
    h.frames(1);
    h.step(&json!({"widget":"Confirm delete"})).unwrap();
    h.frames(2);
    assert_eq!(personal_rules(&h), json!([]));
    assert!(h.app.session.doc.plastic.is_empty(), "the design never changed");
}
