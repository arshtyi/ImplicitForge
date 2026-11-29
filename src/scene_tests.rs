use super::*;
use serde_json::{Value, json};

fn document(root: Value) -> Value {
    json!({"schema_version": 1, "name": "test", "parameter": "t", "tint": [0.2,0.3,0.4], "root": root})
}

fn scene(root: Value) -> Scene {
    load_json(&document(root).to_string(), [0.5; 3]).unwrap()
}

fn ball(x: f32, r: f32) -> Value {
    json!({"sphere": [[x,0,0],r]})
}

fn check_field(scene: &Scene, point: Vec3, expected: f32) {
    let a = scene.distance::<false, false>(point, &mut 0);
    let b = scene.distance::<true, false>(point, &mut 0);
    assert!((a - expected).abs() <= 1e-6, "{point}: {a} vs {expected}");
    assert_eq!(a, b, "{point}: pruned field");
    assert_eq!(a, postfix(&scene.code, point), "{point}: postfix field");
}

#[test]
fn translated_primitive_boundaries_and_sign() {
    let c = Vec3::new(2.0, -1.0, 3.0);
    let s = scene(json!({"sphere": [[2,-1,3],2]}));
    check_field(&s, c, -2.0);
    check_field(&s, c + 2.0 * Vec3::Z, 0.0);
    check_field(&s, c - 3.0 * Vec3::Y, 1.0);
    let b = scene(json!({"box": [[2,-1,3],[2,1,3]]}));
    check_field(&b, c, -1.0);
    check_field(&b, c + Vec3::new(-2.0, 1.0, 3.0), 0.0);
    check_field(&b, c + Vec3::new(5.0, 5.0, 0.0), 5.0);
    let t = scene(json!({"torus": [[2,-1,3],2,0.5]}));
    check_field(&t, c, 1.5);
    check_field(&t, c - 2.0 * Vec3::X, -0.5);
    check_field(&t, c + Vec3::new(0.0, -0.5, 2.0), 0.0);
    check_field(&t, c + 2.5 * Vec3::X, 0.0);
}

#[test]
fn ordered_boolean_and_blend_surfaces() {
    let a = ball(0.0, 2.0);
    let b = ball(0.0, 1.0);
    check_field(&scene(json!({"difference":[a,b]})), Vec3::ZERO, 1.0);
    check_field(&scene(json!({"difference":[a,b]})), Vec3::X * 1.5, -0.5);
    check_field(&scene(json!({"difference":[a,b]})), Vec3::X, 0.0);
    check_field(&scene(json!({"difference":[b,a]})), Vec3::X * 1.5, 0.5);
    check_field(&scene(json!({"intersection":[a,b]})), Vec3::X * 1.5, 0.5);
    check_field(&scene(json!({"union":[a,b]})), Vec3::X * 1.5, -0.5);
    check_field(&scene(json!({"smooth":[0,a,b]})), Vec3::X * 1.5, -0.5);
    check_field(&scene(json!({"smooth":[1,b,b]})), Vec3::X * 1.25, 0.0);
    check_field(&scene(json!({"smooth":[1,a,b]})), Vec3::ZERO, -2.0);
}

#[test]
fn pruning_handles_overlap_ties_and_near_ties() {
    // An unsigned box bound here would incorrectly skip the deeper interior.
    check_field(
        &scene(json!({"union":[ball(0.0,1.0),ball(0.0,2.0)]})),
        Vec3::ZERO,
        -2.0,
    );
    for r in [1.0, 1.0 + f32::EPSILON] {
        let s = scene(json!({"union": [ball(0.0,r),ball(0.0,1.0)]}));
        let mut n = 0;
        assert_eq!(s.distance::<true, true>(Vec3::ZERO, &mut n), -r);
        assert_eq!(n, 2, "a tie, or one ulp of slack, cannot authorize pruning");
    }
}

#[test]
fn unknown_smooth_expansion_and_partial_union_bound() {
    // At x=1.2 both original spheres are outside, but their smooth union is inside.
    let puff = json!({"smooth": [1,ball(0.0,1.0),ball(0.0,1.0)]});
    let p = Vec3::X * 1.2;
    let s = scene(json!({"union": [ball(1.2,0.02),puff]}));
    check_field(&s, p, -0.05);
    let s = scene(json!({"union":[ball(99.0,1.0),puff]}));
    let mut n = 0;
    check_field(&s, p, -0.05);
    s.distance::<true, true>(p, &mut n);
    assert_eq!(
        n, 2,
        "unknown subtree visited, remote bounded sibling skipped"
    );
    check_field(&scene(json!({"union": [puff,puff]})), p, -0.05);
}

#[test]
fn finite_union_incumbents_do_not_escape_through_nonunion_operators() {
    let nested = json!({"union": [ball(0.0,3.0),ball(9.0,1.0)]});
    let cavity = json!({"difference": [ball(0.0,4.0), nested]});
    check_field(
        &scene(json!({"union": [ball(0.0,0.5),cavity]})),
        Vec3::ZERO,
        -0.5,
    );
    // The subtractor must keep its true positive distance in empty space.
    let distant = json!({"union":[ball(10.0,1.0),ball(11.0,1.0)]});
    let cavity = json!({"difference": [ball(0.0,4.0),distant]});
    check_field(
        &scene(json!({"union": [ball(0.0,0.5),cavity]})),
        Vec3::ZERO,
        -4.0,
    );
}

#[test]
fn schema_rejects_invalid_endpoints_even_when_not_sampled() {
    let root = ball(0.0, 1.0);
    let mut doc = document(root.clone());
    for knob in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
        assert!(load_json(&doc.to_string(), [knob; 3]).is_err());
    }
    for (key, value) in [
        ("schema_version", json!(2)),
        ("version", json!(1)),
        ("tint", json!([1, 2, 1])),
        ("name", json!(" ")),
        ("parameter", json!("")),
        ("typo", json!(1)),
    ] {
        doc = document(root.clone());
        doc[key] = value;
        assert!(load_json(&doc.to_string(), [0.0; 3]).is_err());
    }
    for bad in [
        json!({"sphere":[[0,0,0],[1,-1]]}),
        json!({"sphere":[[0,0,0],{"parameter":0,"range":[1,2]}]}),
        json!({"box":[[0,0,0],[1,0,1]]}),
        json!({"torus":[[0,0,0],1,-1]}),
        json!({"smooth":[[0,-1],root,root]}),
        json!({"sphere":[[0,0],1]}),
        json!({"cylinder":[[0,0,0],1,[1,-1]]}),
        json!({"smooth_subtract":[[0,-1],root,root]}),
        json!({"not_sdf":[]}),
    ] {
        assert!(load_json(&document(bad).to_string(), [0.0; 3]).is_err());
    }
    let ramp = document(json!({"sphere": [[[0,2],0,0],[1,3]]})).to_string();
    for (t, expected) in [(0.0, 1.0), (0.5, -1.0), (1.0, -3.0)] {
        check_field(
            &load_json(&ramp, [t, 0.7, 0.9]).unwrap(),
            Vec3::X * 2.0,
            expected,
        );
    }
}

#[test]
fn indexed_ranges_select_only_the_named_control() {
    let x = json!({"parameter": 2, "range": [1, 3]});
    let y = json!({"parameter": 0, "range": [4, 0]});
    let r = json!({"parameter": 1, "range": [2, 6]});
    let doc = json!({"schema_version": 2, "name":"test", "parameters":["Y", "Radius", "X"],
        "tint":[1,1,1], "root":{"sphere":[[x,y,0],r]}});
    let s = load_json(&doc.to_string(), [0.25, 1.0, 0.0]).unwrap();
    assert_eq!(s.parameter_names, ["Y", "Radius", "X"]);
    // Each normalized knob interpolates its own range, including descending ranges.
    let middle = load_json(&doc.to_string(), [0.75, 0.25, 0.5]).unwrap();
    assert_eq!(middle.code[0].center, [2.0, 1.0, 0.0, 0.0]);
    assert_eq!(middle.code[0].size[0], 3.0);
    assert_eq!(s.code[0].center, [1.0, 3.0, 0.0, 0.0]);
    assert_eq!(s.code[0].size[0], 6.0);
    for (key, invalid) in [
        ("parameters", json!(["A", "B"])),
        ("parameters", json!(["A", "A", "C"])),
        ("parameters", json!(["A", "B", " "])),
        ("parameter", json!("legacy")),
        ("schema_version", json!(3)),
    ] {
        let mut bad = doc.clone();
        bad[key] = invalid;
        assert!(load_json(&bad.to_string(), [0.0; 3]).is_err());
    }
    for invalid in [
        json!([1, 2]),
        json!({"parameter":3,"range":[1,2]}),
        json!({"parameter":0,"range":[1,-1]}),
        json!({"parameter":0,"range":[1,2],"typo":true}),
    ] {
        let mut bad = doc.clone();
        bad["root"]["sphere"][1] = invalid;
        assert!(load_json(&bad.to_string(), [0.0; 3]).is_err());
    }
}

#[test]
fn one_normalized_control_samples_each_range_independently() {
    let doc = json!({
        "schema_version": 2, "name": "Shared control", "parameters": ["A", "B", "C"],
        "tint": [1, 1, 1], "root": {"sphere": [
            [{"parameter": 1, "range": [8, -4]}, 0, 0],
            {"parameter": 1, "range": [0.5, 2.5]}
        ]}
    })
    .to_string();
    for (t, x, radius) in [(0.0, 8.0, 0.5), (0.25, 5.0, 1.0), (1.0, -4.0, 2.5)] {
        let s = load_json(&doc, [0.75, t, 0.5]).unwrap();
        check_field(&s, Vec3::X * x, -radius);
        check_field(&s, Vec3::X * (x + radius), 0.0);
    }
}

#[test]
fn postfix_length_arity_stack_and_dimensions() {
    let leaf = Instruction::new(SPHERE, Vec3::ZERO, Vec3::X);
    let op = Instruction::operator(UNION, 0.0);
    let rake = |depth| {
        let mut code = vec![leaf; depth];
        code.extend(std::iter::repeat_n(op, depth - 1));
        code
    };
    assert!(validate_postfix(&rake(MAX_STACK)).is_ok());
    assert!(validate_postfix(&rake(MAX_STACK + 1)).is_err());
    let mut largest = fixture(128, 1.0, true).code;
    assert_eq!(largest.len(), MAX_INSTRUCTIONS);
    assert!(validate_postfix(&largest).is_ok());
    largest.extend([leaf, op]);
    assert!(validate_postfix(&largest).is_err());
    for bad in [
        vec![op],
        vec![leaf, leaf],
        vec![Instruction::operator(99, 0.0)],
        vec![leaf, leaf, Instruction::operator(SMOOTH_SUBTRACT, -0.1)],
        vec![leaf, Instruction::operator(SMOOTH_SUBTRACT, 0.0)],
        vec![Instruction::new(CYLINDER, Vec3::ZERO, Vec3::X)],
        vec![Instruction {
            op: [CYLINDER, 3, 0, 0],
            ..Instruction::new(CYLINDER, Vec3::ZERO, Vec3::ONE)
        }],
        vec![leaf, leaf, Instruction::operator(SMOOTH, -0.1)],
        vec![Instruction::new(SPHERE, Vec3::NAN, Vec3::X)],
        vec![Instruction::new(TORUS, Vec3::ZERO, Vec3::X)],
    ] {
        assert!(validate_postfix(&bad).is_err());
    }
    assert_eq!(std::mem::size_of::<Instruction>(), 48);
}

// Independent stack traversal with the same opcode ABI as the compute shader.
fn postfix(code: &[Instruction], p: Vec3) -> f32 {
    if code.is_empty() {
        return EMPTY_DISTANCE;
    }
    let mut stack = [0.0; MAX_STACK];
    let mut n = 0;
    for ins in code {
        let s = Vec3::from_slice(&ins.size);
        let q = p - Vec3::from_slice(&ins.center);
        let value = match ins.op[0] {
            SPHERE => q.length() - s.x,
            BOX => Shape::Cuboid(s).field(q),
            ROUNDED_BOX => {
                let radius = ins.size[3];
                let d = q.abs() - (s - Vec3::splat(radius));
                d.max(Vec3::ZERO).length() + d.max_element().min(0.0) - radius
            }
            CAPSULE => {
                let local = match ins.op[1] {
                    0 => q,
                    1 => Vec3::new(q.y, q.x, q.z),
                    2 => Vec3::new(q.x, q.z, q.y),
                    _ => unreachable!(),
                };
                let closest = Vec3::Y * local.y.clamp(-s.y, s.y);
                (local - closest).length() - s.x
            }
            TORUS | CYLINDER => {
                let (radial, height) = match ins.op[1] {
                    0 => (Vec2::new(q.x, q.z), q.y),
                    1 => (Vec2::new(q.y, q.z), q.x),
                    2 => (Vec2::new(q.x, q.y), q.z),
                    _ => unreachable!(),
                };
                let side = radial.length() - s.x;
                if ins.op[0] == TORUS {
                    Vec2::new(side, height).length() - s.y
                } else {
                    let cap = height.abs() - s.y;
                    Vec2::new(side.max(0.0), cap.max(0.0)).length() + side.max(cap).min(0.0)
                }
            }
            op => {
                let (a, b): (f32, f32) = (stack[n - 2], stack[n - 1]);
                n -= 2;
                match op {
                    UNION => a.min(b),
                    DIFFERENCE => a.max(-b),
                    INTERSECTION => a.max(b),
                    SMOOTH => smooth(a, b, s.x),
                    SMOOTH_SUBTRACT if s.x == 0.0 => a.max(-b),
                    SMOOTH_SUBTRACT => -smooth(-a, b, s.x),
                    _ => unreachable!(),
                }
            }
        };
        stack[n] = value;
        n += 1;
    }
    stack[0]
}

#[test]
fn every_demo_parameter_changes_solid_membership_independently() {
    for i in 0..DEMO_COUNT {
        let count = demo(i, [0.5; 3]).parameter_count;
        for axis in 0..count {
            let scenes = [0.0, 1.0].map(|t| {
                let mut v = [0.5; 3];
                v[axis] = t;
                demo(i, v)
            });
            let mut changes = 0;
            for x in -10..=10 {
                // Vertical spacing must resolve the 0.15-unit gallery roof slab.
                for y in -12..=24 {
                    for z in -6..=6 {
                        let p =
                            Vec3::new(x as f32 + 0.13, (y as f32 + 0.23) * 0.5, z as f32 + 0.17)
                                * 0.19;
                        let signs = scenes.each_ref().map(|s| {
                            let d = s.distance::<false, false>(p, &mut 0);
                            assert_eq!(d, postfix(&s.code, p));
                            assert_eq!(d, s.distance::<true, false>(p, &mut 0));
                            d < 0.0
                        });
                        changes += usize::from(signs[0] != signs[1]);
                    }
                }
            }
            assert!(
                changes > 1,
                "demo {i}, control {axis}: no appreciable volume moved"
            );
        }
    }
}

#[test]
fn historical_default_geometry_is_byte_exact() {
    // FNV-1a of the original nine instruction streams sampled at 0.5.
    let expected = [
        0x6f28ff593f357e8b,
        0xc999d113ad9fddf2,
        0x3dea52649132215f,
        0x0bae049fb6279e30,
        0x5bf33984af546b51,
        0xd602f5507a9bad97,
        0x36883cd8cb8d0bf9,
        0x3d96d079ddab9418,
        0xd5692965a49a9709,
    ];
    for (index, expected) in expected.into_iter().enumerate() {
        let s = demo(index, [0.5; 3]);
        let bytes = s.code.iter().flat_map(|ins| {
            ins.op
                .into_iter()
                .chain(ins.center.map(f32::to_bits))
                .chain(ins.size.map(f32::to_bits))
                .flat_map(u32::to_le_bytes)
        });
        let fingerprint = bytes.fold(0xcbf29ce484222325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        });
        assert_eq!(fingerprint, expected, "{} at default settings", s.name);
    }
}

#[test]
fn stamps_append_ordered_boolean_subtrees() {
    let base = || scene(ball(0.0, 1.0));
    let stamp = Stamp {
        center: [1.5, 0.0, 0.0],
        size: 1.0,
        blend: 0.5,
        ..Stamp::default()
    };
    // At 0.75 both operands have distance -0.25. At 1.5 only the stamp is solid.
    for (op, overlap, stamp_only) in [
        (StampOp::Union, -0.25, -1.0),
        (StampOp::Subtract, 0.25, 1.0),
        (StampOp::Intersect, -0.25, 0.5),
        (StampOp::Smooth, -0.375, -1.0),
    ] {
        let s = base().with_stamp(Stamp { op, ..stamp });
        assert_eq!(s.code.len(), 3);
        check_field(&s, Vec3::X * 0.75, overlap);
        check_field(&s, Vec3::X * 1.5, stamp_only);
        assert_eq!(postfix(&s.code, Vec3::X * 1.5), stamp_only);
    }
    // Fill the center with a box after carving a ring out of the sphere.
    let torus = Stamp {
        shape: StampShape::Torus,
        op: StampOp::Subtract,
        center: [0.0; 3],
        ..stamp
    };
    let cube = Stamp {
        shape: StampShape::Box,
        half_extents: [0.8; 3],
        center: [0.0; 3],
        ..stamp
    };
    let p = Vec3::X * 0.72;
    let filled = base().with_stamp(torus).with_stamp(cube);
    let carved = base().with_stamp(cube).with_stamp(torus);
    check_field(&filled, p, -0.08);
    check_field(&carved, p, 0.28);
    check_field(&carved, Vec3::ZERO, -0.44);
    for s in [filled, carved] {
        assert_eq!(s.code.len(), 5);
        validate_postfix(&s.code).unwrap();
        assert_eq!(postfix(&s.code, p), s.distance::<true, false>(p, &mut 0));
    }
}

#[test]
fn oriented_stamp_distances_and_world_bounds() {
    let center = Vec3::new(2.0, -1.0, 3.0);
    for axis in [StampAxis::X, StampAxis::Y, StampAxis::Z] {
        // These are right-handed local -> world rotations, including signs.
        let world = |v: Vec3| match axis {
            StampAxis::X => Vec3::new(v.y, -v.x, v.z),
            StampAxis::Y => v,
            StampAxis::Z => Vec3::new(v.x, -v.z, v.y),
        };
        let make = |shape, extents| {
            let stamp = Stamp {
                shape,
                axis,
                center: center.to_array(),
                size: 2.0,
                half_height: 1.0,
                half_extents: [2.0, 1.0, 3.0],
                ..Stamp::default()
            };
            let [leaf, _] = stamp.instructions();
            let s =
                Scene::compile("probe".into(), Default::default(), 0, [1.; 3], vec![leaf]).unwrap();
            let bounds = s.root_bounds.unwrap();
            let world_extents = world(extents).abs();
            assert_eq!(bounds.lo, center - world_extents);
            assert_eq!(bounds.hi, center + world_extents);
            s
        };
        let cylinder = make(StampShape::Cylinder, Vec3::new(2.0, 1.0, 2.0));
        for (local, d) in [
            (Vec3::ZERO, -1.0),
            (Vec3::new(1.75, 0.0, 0.0), -0.25),
            (Vec3::new(0.0, -0.75, 0.0), -0.25),
            (Vec3::new(0.0, 0.5, -2.0), 0.0),
            (Vec3::new(0.5, -1.0, 0.0), 0.0),
            (Vec3::new(2.0, 1.0, 0.0), 0.0),
            (Vec3::new(3.0, 0.0, 4.0), 3.0),
            (Vec3::new(0.0, 5.0, 1.0), 4.0),
            (Vec3::new(3.0, -5.0, 4.0), 5.0),
        ] {
            check_field(&cylinder, center + world(local), d);
        }
        let cuboid = make(StampShape::Box, Vec3::new(2.0, 1.0, 3.0));
        for (dir, half) in [(Vec3::X, 2.0), (Vec3::Y, 1.0), (Vec3::Z, 3.0)] {
            check_field(&cuboid, center + world(dir * half), 0.0);
            check_field(&cuboid, center - world(dir * (half + 0.5)), 0.5);
        }
        let torus = make(StampShape::Torus, Vec3::new(2.0, 0.56, 2.0));
        check_field(&torus, center + world(Vec3::new(1.44, 0.0, 0.0)), -0.56);
        check_field(&torus, center + world(Vec3::new(0.0, 0.56, 1.44)), 0.0);
    }
}

#[test]
fn capsule_and_rounded_box_stamp_geometry_and_encoding() {
    let center = Vec3::new(-3.0, 2.0, 4.0);
    for (axis, lane) in [(StampAxis::X, 1), (StampAxis::Y, 0), (StampAxis::Z, 2)] {
        let world = |v: Vec3| match axis {
            StampAxis::X => Vec3::new(v.y, -v.x, v.z),
            StampAxis::Y => v,
            StampAxis::Z => Vec3::new(v.x, -v.z, v.y),
        };
        let stamp = Stamp {
            shape: StampShape::Capsule,
            center: center.to_array(),
            axis,
            size: 0.5,
            half_height: 2.0,
            half_extents: [1.0, 2.0, 3.0],
            ..Stamp::default()
        };
        let capsule = demo(12, [0.5; 3]).with_stamp(stamp);
        let [leaf] = capsule.code.as_slice() else {
            panic!("expected one capsule")
        };
        assert_eq!(leaf.op, [9, lane, 0, 0]);
        assert_eq!(leaf.size, [0.5, 2.0, 0.0, 0.0]);
        let extent = world(Vec3::new(0.5, 2.5, 0.5)).abs();
        let bounds = capsule.root_bounds.unwrap();
        assert_eq!(bounds.lo, center - extent);
        assert_eq!(bounds.hi, center + extent);
        for (local, expected) in [
            (Vec3::ZERO, -0.5),
            (Vec3::new(0.0, -2.0, 0.0), -0.5),
            (Vec3::new(0.0, 2.25, 0.0), -0.25),
            (Vec3::new(0.5, 1.0, 0.0), 0.0),
            (Vec3::new(0.0, -2.5, 0.0), 0.0),
            (Vec3::new(0.0, 2.375, 0.5), 0.125),
        ] {
            check_field(&capsule, center + world(local), expected);
        }

        let outer = world(Vec3::from_array(stamp.half_extents)).abs();
        for (size, radius) in [(0.5, 0.5), (1.75, 1.0)] {
            let rounded = demo(12, [0.5; 3]).with_stamp(Stamp {
                shape: StampShape::RoundedBox,
                size,
                ..stamp
            });
            let [leaf] = rounded.code.as_slice() else {
                panic!("expected one rounded box")
            };
            assert_eq!(leaf.op, [10, 0, 0, 0]);
            assert_eq!(leaf.size, outer.extend(radius).to_array());
            let bounds = rounded.root_bounds.unwrap();
            assert_eq!(bounds.lo, center - outer);
            assert_eq!(bounds.hi, center + outer);
            let half = Vec3::from_array(stamp.half_extents);
            let corner_center = half - Vec3::splat(radius);
            for (local, expected) in [
                (Vec3::ZERO, -1.0),
                (corner_center, -radius),
                (-Vec3::Z * 3.0, 0.0),
                (Vec3::Y * 2.25, 0.25),
                (corner_center + Vec3::new(0.6, 0.8, 0.0) * radius, 0.0),
                (half, (3.0_f32.sqrt() - 1.0) * radius),
            ] {
                check_field(&rounded, center + world(local), expected);
            }
        }
    }
}

#[test]
fn new_stamps_compose_with_empty_and_nonempty_scenes() {
    for shape in [StampShape::Capsule, StampShape::RoundedBox] {
        // At the probe the base sphere and the primitive both have distance -0.5.
        let p = Vec3::X * 1.5;
        for (op, expected, adds_to_empty) in [
            (StampOp::Union, -0.5, true),
            (StampOp::Smooth, -0.625, true),
            (StampOp::Intersect, -0.5, false),
            (StampOp::Subtract, 0.5, false),
            (StampOp::SmoothSubtract, 0.5, false),
        ] {
            let stamp = Stamp {
                shape,
                op,
                size: 0.5,
                half_extents: [0.5, 1.0, 1.5],
                center: p.to_array(),
                blend: 0.5,
                ..Stamp::default()
            };
            let empty = demo(12, [0.5; 3]).with_stamp(stamp);
            assert_eq!(empty.code.len(), usize::from(adds_to_empty));
            check_field(&empty, p, if adds_to_empty { -0.5 } else { EMPTY_DISTANCE });
            let composed = scene(ball(0.0, 2.0)).with_stamp(stamp);
            assert_eq!(composed.code.len(), 3);
            validate_postfix(&composed.code).unwrap();
            check_field(&composed, p, expected);
        }
    }
}

#[test]
fn capsule_and_rounded_box_reject_invalid_instructions() {
    let capsule = Instruction::new(CAPSULE, Vec3::ZERO, Vec3::new(0.5, 2.0, 0.0));
    let rounded = Instruction {
        size: [2.0, 1.0, 3.0, 1.0],
        ..Instruction::new(ROUNDED_BOX, Vec3::ZERO, Vec3::ZERO)
    };
    for (leaf, dimensions, invalid_axis) in [(capsule, 2, 3), (rounded, 4, 1)] {
        validate_postfix(&[leaf]).unwrap();
        let mut bad = leaf;
        bad.op[1] = invalid_axis;
        assert!(validate_postfix(&[bad]).is_err());
        for i in 0..dimensions {
            for value in [0.0, -0.25, f32::NAN, f32::INFINITY] {
                let mut bad = leaf;
                bad.size[i] = value;
                assert!(validate_postfix(&[bad]).is_err(), "{:?}", bad);
            }
        }
    }
    let mut oversized = rounded;
    oversized.size[3] = 1.0 + f32::EPSILON;
    assert!(validate_postfix(&[oversized]).is_err());
}

#[test]
fn independent_blend_and_exact_zero_width() {
    let base = || scene(ball(0.0, 2.0));
    for k in [0.0, 0.25, 1.0] {
        let stamp = Stamp {
            size: 1.0,
            center: [0.0; 3],
            blend: k,
            ..Stamp::default()
        };
        let cut = base().with_stamp(Stamp {
            op: StampOp::SmoothSubtract,
            ..stamp
        });
        // At x=1.5 both the sphere and negated cutter equal -0.5.
        check_field(&cut, 1.5 * Vec3::X, -0.5 + k / 4.0);
        check_field(&cut, Vec3::ZERO, 1.0);
        check_field(&cut, 3.0 * Vec3::X, 1.0);
        let union = base().with_stamp(Stamp {
            op: StampOp::Smooth,
            center: [2.0, 0.0, 0.0],
            ..stamp
        });
        check_field(&union, 1.5 * Vec3::X, -0.5 - k / 4.0);
        assert_eq!(union.root_bounds.is_none(), k > 0.0);
        assert_eq!(cut.root_bounds.unwrap().hi, Vec3::splat(2.0));
        if k == 0.0 {
            let hard = base().with_stamp(Stamp {
                op: StampOp::Subtract,
                ..stamp
            });
            for x in -16..=16 {
                let p = Vec3::X * (x as f32 * 0.25);
                assert_eq!(
                    cut.distance::<true, false>(p, &mut 0),
                    hard.distance::<true, false>(p, &mut 0)
                );
            }
        }
    }
    // A smooth-cut left operand with unknown bounds remains unknown. A hard union
    // must still visit it at this point outside the original support planes.
    let puff = json!({"smooth": [1, ball(0.0,1.0), ball(0.0,1.0)]});
    let cut = json!({"smooth_subtract": [0.5, puff, {"cylinder":[[9,0,0],1,2]}]});
    check_field(
        &scene(json!({"union":[ball(1.2,0.02),cut]})),
        1.2 * Vec3::X,
        -0.05,
    );
}

#[test]
fn regrouped_oriented_stamps_match_ordered_postfix() {
    let base = || scene(ball(-4.0, 0.5));
    let mut stamps = Vec::new();
    for (i, axis) in [StampAxis::X, StampAxis::Y, StampAxis::Z]
        .into_iter()
        .enumerate()
    {
        for (j, shape) in [
            StampShape::Cylinder,
            StampShape::Box,
            StampShape::Torus,
            StampShape::Capsule,
            StampShape::RoundedBox,
        ]
        .into_iter()
        .enumerate()
        {
            stamps.push(Stamp {
                shape,
                axis,
                center: [i as f32 - 1.0, 0.25, j as f32 - 1.0],
                half_extents: [0.25, 1.25, 0.5],
                half_height: 1.5,
                ..Stamp::default()
            });
        }
    }
    let sequential = stamps.iter().copied().fold(base(), Scene::with_stamp);
    let grouped = base().with_stamps(&stamps, true);
    for x in -5..=5 {
        for z in -5..=5 {
            for y in [-0.75, 0.25, 1.0] {
                let p = Vec3::new(x as f32 * 0.45, y, z as f32 * 0.45);
                let expected = postfix(&sequential.code, p);
                check_field(&grouped, p, expected);
            }
        }
    }
}

#[test]
fn empty_program_and_exact_stamp_identities() {
    let doc = json!({"schema_version":2,"name":"Empty","parameters":["A","B","C"],"tint":[0.2,0.3,0.4],"root":null});
    let empty = load_json(&doc.to_string(), [0.5; 3]).unwrap();
    assert!(empty.code.is_empty() && empty.nodes.is_empty());
    assert!(empty.root_bounds.is_none());
    assert_eq!(empty.parameter_count, 0);
    validate_postfix(&empty.code).unwrap();
    for p in [
        Vec3::ZERO,
        Vec3::new(5.0, -1.2, 2.0),
        Vec3::new(100.0, 100.0, 100.0),
    ] {
        let d = empty.distance::<false, false>(p, &mut 0);
        assert_eq!(d, EMPTY_DISTANCE);
        assert!(d > 0.0, "empty set is outside at every point");
        assert_eq!(empty.distance::<true, false>(p, &mut 0), EMPTY_DISTANCE);
    }
    let mut rng = 42_u32;
    for _ in 0..64 {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let p = Vec3::new(
            (rng as i32 as f32) / 4096.0,
            -1.2,
            (rng.rotate_left(13) as i32 as f32) / 4096.0,
        );
        assert_eq!(empty.distance::<false, false>(p, &mut 0), EMPTY_DISTANCE);
        assert_eq!(empty.distance::<true, false>(p, &mut 0), EMPTY_DISTANCE);
    }
    assert_eq!(postfix(&[], Vec3::ZERO), EMPTY_DISTANCE);
    let v2 = |root| json!({"schema_version":2,"name":"v2","parameters":["A","B","C"],"tint":[0.2,0.3,0.4],"root":root});
    let first_union = load_json(
        &v2(json!({"union":[null,ball(0.0,1.0)]})).to_string(),
        [0.5; 3],
    )
    .unwrap();
    assert_eq!(first_union.code.len(), 1);
    assert!(validate_postfix(&first_union.code).is_ok());
    let empty_scene = || load_json(&doc.to_string(), [0.5; 3]).unwrap();
    let stamp = Stamp {
        center: [1.5, 0.0, 0.0],
        size: 1.0,
        ..Stamp::default()
    };
    let add = empty_scene().with_stamp(stamp);
    assert_eq!(add.code.len(), 1);
    check_field(&add, Vec3::X * 1.5, -1.0);
    check_field(&add, Vec3::new(2.5, 0.0, 0.0), 0.0);
    for op in [StampOp::Union, StampOp::Smooth] {
        let added = empty_scene().with_stamp(Stamp { op, ..stamp });
        assert_eq!(added.code.len(), 1);
        check_field(&added, Vec3::X * 1.5, -1.0);
    }
    for op in [
        StampOp::Subtract,
        StampOp::Intersect,
        StampOp::SmoothSubtract,
    ] {
        let unchanged = empty_scene().with_stamp(Stamp { op, ..stamp });
        assert!(unchanged.code.is_empty());
        assert_eq!(
            unchanged.distance::<false, false>(Vec3::ZERO, &mut 0),
            EMPTY_DISTANCE
        );
    }
    let a = ball(0.0, 2.0);
    let v2_scene = |root| load_json(&v2(root).to_string(), [0.5; 3]).unwrap();
    for (op, expected) in [
        (UNION, -1.0),
        (SMOOTH, -1.0),
        (DIFFERENCE, -1.0),
        (SMOOTH_SUBTRACT, -1.0),
    ] {
        let expression = if op == SMOOTH {
            json!({"smooth":[0.75,a.clone(),null]})
        } else if op == SMOOTH_SUBTRACT {
            json!({"smooth_subtract":[0.75,a.clone(),null]})
        } else if op == UNION {
            json!({"union": [null, a.clone()]})
        } else {
            json!({"difference": [a.clone(), null]})
        };
        let composed = v2_scene(expression);
        assert_eq!(composed.code.len(), 1);
        check_field(&composed, Vec3::X, expected);
    }
    for (name, expression) in [
        ("intersection", json!({"intersection":[null,a.clone()]})),
        ("difference", json!({"difference":[null,a.clone()]})),
        (
            "smooth_subtract",
            json!({"smooth_subtract":[0.5,null,a.clone()]}),
        ),
    ] {
        let composed = v2_scene(expression);
        assert!(composed.code.is_empty(), "{name}");
    }
    let subtract_empty = v2_scene(json!({"difference":[a.clone(),null]}));
    assert_eq!(subtract_empty.code.len(), 1);
    check_field(&subtract_empty, Vec3::X, -1.0);
    for malformed in [
        json!({"smooth":[-0.1,null,a.clone()]}),
        json!({"smooth_subtract":[-0.1,null,a.clone()]}),
    ] {
        assert!(load_json(&v2(malformed).to_string(), [0.5; 3]).is_err());
    }
    let empty_after = empty_scene().with_stamps(
        &[
            Stamp {
                op: StampOp::Subtract,
                ..stamp
            },
            Stamp {
                op: StampOp::Intersect,
                ..stamp
            },
            Stamp {
                op: StampOp::SmoothSubtract,
                ..stamp
            },
            Stamp {
                op: StampOp::Union,
                ..stamp
            },
            Stamp {
                center: [4.0, 0.0, 0.0],
                ..stamp
            },
        ],
        true,
    );
    assert_eq!(empty_after.code.len(), 3);
    check_field(&empty_after, Vec3::X * 4.0, -1.0);
    let max_stamps: Vec<_> = (0..128)
        .map(|i| Stamp {
            center: [i as f32 * 3.0, 0.0, 0.0],
            ..stamp
        })
        .collect();
    let max = empty_scene().with_stamps(&max_stamps, true);
    assert_eq!(max.code.len(), MAX_INSTRUCTIONS);
    validate_postfix(&max.code).unwrap();
    let max_history = max_stamps
        .iter()
        .copied()
        .fold(empty_scene(), |s, stamp| s.with_stamp(stamp));
    assert_eq!(max_history.code.len(), MAX_INSTRUCTIONS);
}

#[test]
fn added_presets_keep_controls_and_postfix_contracts() {
    let expected = [
        (
            "Signal Mushroom",
            ["Canopy radius", "Stalk radius", "Vent radius"],
            [0.94, 0.42, 0.35],
        ),
        (
            "Castle Keep",
            ["Tower radius", "Gate radius", "Crown height"],
            [0.58, 0.68, 0.87],
        ),
        (
            "Moon Lander",
            ["Cabin radius", "Footpad radius", "Dish radius"],
            [0.90, 0.67, 0.30],
        ),
    ];
    for (offset, (name, labels, tint)) in expected.into_iter().enumerate() {
        let s = demo(9 + offset, [0.5; 3]);
        assert_eq!(s.name, name);
        assert_eq!(s.parameter_names, labels.map(str::to_owned));
        assert_eq!(s.tint, tint);
        assert_eq!(s.parameter_count, 3);
        assert!(s.code.len() <= MAX_INSTRUCTIONS);
        validate_postfix(&s.code).unwrap();
        for axis in 0..3 {
            let mut lo = [0.5; 3];
            let mut hi = lo;
            lo[axis] = 0.0;
            hi[axis] = 1.0;
            let low_scene = demo(9 + offset, lo);
            let high_scene = demo(9 + offset, hi);

            let mut changes = 0;
            for x in -12..=12 {
                for y in -10..=16 {
                    for z in -12..=12 {
                        let p = Vec3::new(
                            x as f32 * 0.17 + 0.07,
                            y as f32 * 0.17 + 0.11,
                            z as f32 * 0.17 + 0.13,
                        );
                        changes += usize::from(
                            (low_scene.distance::<false, false>(p, &mut 0) < 0.0)
                                != (high_scene.distance::<false, false>(p, &mut 0) < 0.0),
                        );
                    }
                }
            }
            assert!(
                changes > 0,
                "{name} control {axis} has no silhouette effect"
            );
        }
    }
    let empty = demo(12, [0.5; 3]);
    assert_eq!(empty.name, "Empty Workshop");
    assert!(empty.code.is_empty());
    assert!(empty.root_bounds.is_none());
}

#[test]
fn lattice_regrouping_preserves_field_and_reduces_work() {
    for count in [1, 19, 64, 128] {
        let a = fixture(count, 1.3, false);
        let b = fixture(count, 1.3, true);
        let mut full = 0;
        let mut pruned = 0;
        for x in -11..=11 {
            for z in -9..=9 {
                let p = Vec3::new(x as f32 * 0.37, -0.96, z as f32 * 0.43);
                let expected = a.distance::<false, true>(p, &mut full);
                assert_eq!(expected, a.distance::<true, true>(p, &mut pruned));
                assert_eq!(expected, b.distance::<false, false>(p, &mut 0));
                assert_eq!(expected, b.distance::<true, false>(p, &mut 0));
            }
        }
        assert_eq!(full, 23 * 19 * count as u64);
        if count >= 64 {
            assert!(pruned < full / 4);
        }
    }
}
