use super::*;
use serde_json::json;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A block from (0, 0, 0) to (20, 10, 5) and a pin of radius 2 on it, from Z = 5 to Z = 12 at
/// X = 15, Y = 4: no two sides of the whole look alike.
fn block_and_pin() -> Session {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 20, "width": 10, "height": 5, "corner": [0, 0, 0], "body_name": "Block"}));
    run(&mut s, "solid.cylinder", json!({"radius": 2, "height": 7, "base": [15, 4, 5], "body_name": "Pin", "operation": "new"}));
    s
}

fn folder(case: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("solidcraft-orient-{case}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temporary folder");
    dir
}

/// The box around the triangles of an STL or 3MF file, and the volume they enclose: negative when
/// they face inwards.
fn read(path: &str) -> ([f64; 3], [f64; 3], f64) {
    let bytes = std::fs::read(path).expect("the mesh file");
    let triangles: Vec<[[f64; 3]; 3]> = if path.ends_with(".stl") {
        solidcraft_io::read_stl(&bytes).expect("an STL file").iter().map(|t| t.map(|p| p.map(f64::from))).collect()
    } else {
        let (objects, _) = solidcraft_io::read_3mf(&bytes).expect("a 3MF file");
        objects.iter().flat_map(|o| o.triangles.iter().map(|t| t.map(|i| <[f64; 3]>::from(o.positions[i as usize])))).collect()
    };
    let (mut min, mut max, mut volume) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3], 0.);
    for [a, b, c] in &triangles {
        for p in [a, b, c] {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        volume += (a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.;
    }
    (min, max, volume)
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
}

#[test]
fn each_side_goes_down_and_each_plane_mirrors_in_every_mesh_export() {
    let mut s = block_and_pin();
    let undo = s.undo.len();
    let dir = folder("sides");
    let (_, _, volume) = {
        let path = dir.join("plain.stl").to_string_lossy().into_owned();
        run(&mut s, "file.save_mesh", json!({"path": path}));
        read(&path)
    };
    assert!(volume > 1000., "{volume}");
    // The whole reaches from (0, 0, 0) to (20, 10, 12). Which axis comes to point down says where
    // the others go: with the front (-Y) down, the top looks to -Y; with the left (-X) down, the
    // top looks to -X; with the right (+X) down, to +X.
    let cases = [
        (json!({}), [0., 0., 0.], [20., 10., 12.]),
        (json!({"down": "bottom"}), [0., 0., 0.], [20., 10., 12.]),
        (json!({"down": "top"}), [0., -10., -12.], [20., 0., 0.]),
        (json!({"down": "front"}), [0., -12., 0.], [20., 0., 10.]),
        (json!({"down": "back"}), [0., 0., -10.], [20., 12., 0.]),
        (json!({"down": "left"}), [-12., 0., 0.], [0., 10., 20.]),
        (json!({"down": "right"}), [0., 0., -20.], [12., 10., 0.]),
        (json!({"mirror": "yz"}), [-20., 0., 0.], [0., 10., 12.]),
        (json!({"mirror": "xz"}), [0., -10., 0.], [20., 0., 12.]),
        (json!({"mirror": "xy"}), [0., 0., -12.], [20., 10., 0.]),
        (json!({"rotate": [0, 0, 90]}), [-10., 0., 0.], [0., 20., 12.]),
        // Mirrored first (X from -20 to 0), then the right side down (X to -Z), then a quarter
        // turn about Z.
        (json!({"mirror": "yz", "down": "right", "rotate": [0, 0, 90]}), [-10., 0., 0.], [0., 12., 20.]),
    ];
    for (n, (orient, min, max)) in cases.iter().enumerate() {
        for (id, ext, extra) in [
            ("file.save_mesh", "stl", json!({})),
            ("file.save_mesh", "3mf", json!({})),
            ("file.export_stl", "stl", json!({"ascii": true})),
            ("file.export_stl", "stl", json!({"ascii": true, "solids": "face"})),
            ("file.export_3mf", "3mf", json!({})),
            ("file.export", "stl", json!({"format": "stl"})),
            ("file.export", "3mf", json!({"format": "3mf-tagged"})),
        ] {
            let path = dir.join(format!("{n}.{ext}")).to_string_lossy().into_owned();
            let mut p = json!({"path": path, "orient": orient});
            p.as_object_mut().expect("object").extend(extra.as_object().expect("object").clone());
            let reply = run(&mut s, id, p);
            assert!(reply.get("warnings").is_none(), "{id} {extra} {orient}: {reply}");
            let (low, high, held) = read(&path);
            assert!(near(low, *min) && near(high, *max), "{id} {extra} {orient}: {low:?} {high:?}");
            // As much material as before, and the triangles still face outwards.
            assert!((held - volume).abs() < 1e-3 * volume, "{id} {extra} {orient}: {held} of {volume}");
        }
    }
    // The design has not moved, and nothing was added to undo.
    assert_eq!(s.undo.len(), undo);
    let world = s.world_state().expect("the design");
    let top = solidcraft_kernel::measure_mass(&world.body("Pin").expect("Pin").body).expect("measure").bbox.max;
    assert!(near(top.into(), [17., 6., 12.]), "{top:?}");
}

#[test]
fn a_body_laid_on_its_print_face_is_turned_after_that() {
    // The block's end at X = 20 goes on the bed, so it stands 20 mm high about the origin; then it
    // is turned over, so it hangs 20 mm below.
    let mut s = block_and_pin();
    run(&mut s, "body.print_face", json!({"body": "Block", "point": [20, 5, 2.5]}));
    let path = folder("laid").join("a.stl").to_string_lossy().into_owned();
    let reply =
        run(&mut s, "file.save_mesh", json!({"path": path, "bodies": ["Block"], "lay_on_print_faces": true, "orient": {"rotate": [180, 0, 0]}}));
    assert_eq!(reply["print_faces"], json!(["Block"]), "{reply}");
    let (min, max, _) = read(&path);
    assert!(near([min[2], max[2], min[0] + max[0]], [-20., 0., 0.]), "{min:?} {max:?}");
}

#[test]
fn every_placement_of_a_part_is_turned_with_the_others() {
    // A 3MF writes the mesh of a part placed many times once: turned, each placement still is
    // where the turned whole has it. Blocks of 20 x 10 x 5 at X = 0 and X = 50, mirrored in X.
    let mut s = Session::default();
    run(&mut s, "component.create", json!({"name": "Part"}));
    run(&mut s, "solid.box", json!({"length": 20, "width": 10, "height": 5, "corner": [0, 0, 0], "body_name": "Block"}));
    run(&mut s, "component.activate", json!({"component": "root"}));
    run(&mut s, "occurrence.copy", json!({"component": "Part", "translate": [50, 0, 0]}));
    let dir = folder("placed");
    for name in ["a.stl", "a.3mf"] {
        let path = dir.join(name).to_string_lossy().into_owned();
        run(&mut s, "file.save_mesh", json!({"path": path, "orient": {"mirror": "yz", "down": "top"}}));
        let (min, max, volume) = read(&path);
        assert!(near(min, [-70., -10., -5.]) && near(max, [0., 0., 0.]), "{name}: {min:?} {max:?}");
        assert!((volume - 2000.).abs() < 1e-2, "{name}: {volume}");
    }
}

#[test]
fn a_wrong_orient_or_one_for_another_format_writes_nothing() {
    let mut s = block_and_pin();
    let dir = folder("refused");
    for (id, name, orient) in [
        ("file.export", "a.step", json!({"down": "top"})),
        ("file.export", "a.obj", json!({"down": "top"})),
        ("file.export", "a.glb", json!({"mirror": "xy"})),
        ("file.export", "a.urdf", json!({"rotate": [0, 0, 90]})),
        ("file.save_mesh", "a.stl", json!("top")),
        ("file.save_mesh", "a.stl", json!([])),
        ("file.save_mesh", "a.stl", json!({"down": "up"})),
        ("file.save_mesh", "a.stl", json!({"mirror": "x"})),
        ("file.save_mesh", "a.stl", json!({"rotate": [90, 0]})),
        ("file.save_mesh", "a.stl", json!({"rotate": 90})),
        ("file.save_mesh", "a.stl", json!({"turn": [90, 0, 0]})),
    ] {
        let path = dir.join(name).to_string_lossy().into_owned();
        let e = s.execute(id, &json!({"path": path, "orient": orient})).expect_err(name).to_string();
        assert!(e.contains("`orient`"), "{id} {name} {orient}: {e}");
        assert!(!dir.join(name).exists(), "{id} {name} {orient}: a refused export writes nothing");
    }
    let path = dir.join("sent.stl").to_string_lossy().into_owned();
    let e = s.execute("file.save_mesh", &json!({"path": path, "slicer": "orca", "orient": {"down": "top"}})).expect_err("a slicer").to_string();
    assert!(e.contains("`orient`") && !dir.join("sent.stl").exists(), "{e}");
}

#[test]
fn what_save_as_mesh_shows_is_what_it_writes() {
    let mut s = block_and_pin();
    // The view has drawn the design, so its bodies hold their triangles.
    for b in &s.world_state().expect("the design").bodies {
        b.try_mesh().expect("the display mesh");
    }
    let p = json!({"bodies": ["Block"], "orient": {"mirror": "yz", "rotate": [30, -20, 10]}});
    let shown = s.oriented_bodies(&p).expect("the bodies shown");
    assert_eq!(shown.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Block"]);
    let path = folder("shown").join("a.stl").to_string_lossy().into_owned();
    run(&mut s, "file.save_mesh", json!({"path": path, "bodies": ["Block"], "orient": p["orient"]}));
    let (min, max, _) = read(&path);
    let bounds = shown[0].mesh_bounds();
    assert!(near(bounds.min.into(), min) && near(bounds.max.into(), max), "{bounds:?} {min:?} {max:?}");
}
