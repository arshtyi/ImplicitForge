// Storage/uniform members mirror the 16-byte lanes of Instruction and Params.
struct Instruction {
    op: vec4<u32>,
    center: vec4<f32>,
    size: vec4<f32>,
}
struct Params {
    dims: vec4<u32>,
    eye: vec4<f32>,
    forward: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    tint: vec4<f32>,
}
@group(0) @binding(0)
var<uniform> frame: Params;
@group(0) @binding(1)
var<storage, read> program: array<Instruction>;
@group(0) @binding(2)
var<storage, read_write> pixels: array<u32>;

const HEATMAP: u32 = 8u; // Host-only flag in the sample mode lane.
struct Counts {
    steps: u32,
    normal_queries: u32,
}

fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    if k == 0.0 {
        return min(a, b);
    }
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

// The host validates every program before upload: no underflow, max stack 64,
// max length 255, exactly one final value. Binary ops pop rhs, then lhs.
fn scene(p: vec3<f32>) -> f32 {
    if frame.dims.z == 0u {
        return 1.0e30;
    }
    var stack: array<f32, 64>;
    var depth = 0u;
    for(var i = 0u; i < min(frame.dims.z, 255u); i++) {
        let inst = program[i];
        let op = inst.op.x;
        if op <= 2u || op == 7u || op == 9u || op == 10u {
            let q = p - inst.center.xyz;
            var d: f32;
            switch op {
                case 0u { d = length(q) - inst.size.x; }
                case 1u {
                    let e = abs(q) - inst.size.xyz;
                    d = length(max(e, vec3<f32>(0.0))) + min(max(e.x, max(e.y, e.z)), 0.0);
                }
                case 9u {
                    // Capsule segment is centered on and aligned with the selected axis.
                    var local = q;
                    if inst.op.y == 1u {
                        local = q.yxz;
                    }
                    if inst.op.y == 2u {
                        local = q.xzy;
                    }
                    local.y -= clamp(local.y, -inst.size.y, inst.size.y);
                    d = length(local) - inst.size.x;
                }
                case 10u {
                    let radius = inst.size.w;
                    let e = abs(q) - (inst.size.xyz - vec3<f32>(radius));
                    d = length(max(e, vec3<f32>(0.0))) + min(max(e.x, max(e.y, e.z)), 0.0) - radius;
                }
                default {
                    // Local Y is the symmetry axis. Both fields are even in every coordinate.
                    var local = q;
                    if inst.op.y == 1u {
                        local = q.yxz;
                    }
                    if inst.op.y == 2u {
                        local = q.xzy;
                    }
                    let d2 = vec2<f32>(length(local.xz) - inst.size.x, local.y);
                    if op == 2u {
                        d = length(d2) - inst.size.y;
                    } else {
                        let e = vec2<f32>(d2.x, abs(d2.y) - inst.size.y);
                        d = length(max(e, vec2<f32>(0.0))) + min(max(e.x, e.y), 0.0);
                    }
                }
            }
            stack[depth] = d;
            depth++;
        } else {
            depth--;
            let b = stack[depth];
            let a = stack[depth - 1u];
            var d = min(a, b);
            switch op {
                case 4u { d = max(a, -b); }
                case 5u { d = max(a, b); }
                case 6u { d = smooth_min(a, b, inst.size.x); }
                case 8u {
                    if inst.size.x == 0.0 {
                        d = max(a, -b);
                    } else {
                        d = -smooth_min(-a, b, inst.size.x);
                    }
                }
                default {} // hard union
            }
            stack[depth - 1u] = d;
        }
    }
    return stack[0];
}

fn normalized_or_up(v: vec3<f32>) -> vec3<f32> {
    if dot(v, v) > 1e-12 {
        return normalize(v);
    }
    return vec3<f32>(0, 1, 0);
}

fn normal(p: vec3<f32>) -> vec3<f32> {
    let e = vec3<f32>(0.0015, 0, 0);
    return normalized_or_up(
            vec3<f32>(
                scene(p + e.xyz) - scene(p - e.xyz),
                scene(p + e.zxy) - scene(p - e.zxy),
                scene(p + e.yzx) - scene(p - e.yzx),
            ),
        );
}

const LIGHT = vec3<f32>(-0.48, 0.8, 0.36);
fn shadow(origin: vec3<f32>, counts: ptr<function, Counts>) -> f32 {
    var v = 1.0;
    var s = 0.012;
    var i = 0u;
    while i < 48u && s <= 12.0 {
        i++;
        let d = scene(origin + s * LIGHT);
        if d < 0.001 {
            v = 0.0;
            break;
        }
        v = min(v, 12.0 * d / s);
        s += d;
    }
    if (frame.dims.w & HEATMAP) != 0u { (*counts).steps += i; }
    return v;
}

fn trace(rd: vec3<f32>, counts: ptr<function, Counts>) -> vec3<f32> {
    let eye = frame.eye.xyz;
    let sky = mix(
            vec3<f32>(0.20, 0.30, 0.40),
            vec3<f32>(0.055, 0.095, 0.18),
            clamp(rd.y * 1.8 + 0.18, 0.0, 1.0),
        );
    var plane_t = 1e6;
    if rd.y < -0.0001 {
        let distance = (-1.2 - eye.y) / rd.y;
        if distance >= 0.0 {
            plane_t = distance;
        }
    }
    var t = 0.0;
    var object_hit = false;
    var i = 0u;
    while i < 128u && t <= min(plane_t, 32.0) {
        i++;
        let d = abs(scene(eye + t * rd));
        if d < 0.001 {
            object_hit = true;
            break;
        }
        t += d;
    }
    if (frame.dims.w & HEATMAP) != 0u { (*counts).steps += i; }
    if !object_hit {
        if plane_t > 32.0 {
            return sky;
        }
        // The last SDF step can overshoot the floor.
        t = plane_t;
    }
    let p = eye + rd * t;
    var n = vec3<f32>(0, 1, 0);
    var base: vec3<f32>;
    var rim = 0.0;
    if object_hit {
        n = normal(p);
        if (frame.dims.w & HEATMAP) != 0u { (*counts).normal_queries += 6u; }
        base = mix(
                frame.tint.xyz,
                vec3<f32>(0.95, 0.55, 0.21),
                0.22 * clamp(p.y * 0.55 + 0.48, 0.0, 1.0),
            );
        rim = pow(1.0 - clamp(dot(n, -rd), 0.0, 1.0), 3.0);
    } else {
        base = vec3<f32>(0.115, 0.165, 0.205)
            * (1.0 + 0.055 * cos(3.14159265 * p.x) * cos(3.14159265 * p.z));
    }
    let nl = max(dot(n, LIGHT), 0.0);
    var v = 1.0;
    if nl > 0.0 {
        v = shadow(p + 0.006 * n, counts);
    }
    let h = normalized_or_up(LIGHT - rd);
    let spec = pow(max(dot(n, h), 0.0), 32.0) * v * nl;
    let color =
        base * ((0.30 + 0.10 * n.y) + 0.82 * nl * v)
        + vec3<f32>(0.95, 0.82, 0.65) * spec * select(0.08, 0.40, object_hit)
        + vec3<f32>(0.12, 0.22, 0.30) * rim;
    let fog = clamp((t - 6.0) / 26.0, 0.0, 1.0);
    return mix(color, sky, fog * fog);
}

fn sample_pixel(position: vec2<f32>, counts: ptr<function, Counts>) -> vec3<f32> {
    let uv = position * 2.0 / vec2<f32>(frame.dims.xy) - 1.0;
    return trace(normalize(frame.forward.xyz + uv.x * frame.right.xyz - uv.y * frame.up.xyz), counts);
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= frame.dims.xy) {
        return;
    }
    let pixel_index = id.y * frame.dims.x + id.x;
    var counts: Counts;
    let origin = vec2<f32>(id.xy);
    var color = vec3<f32>(0.0);
    if (frame.dims.w & ~HEATMAP) == 1u {
        color = sample_pixel(origin + vec2<f32>(0.5), &counts);
    } else {
        for(var y = 0u; y < 2u; y++) {
            for(var x = 0u; x < 2u; x++) {
                color += sample_pixel(origin + (vec2<f32>(f32(x), f32(y)) * 0.5 + 0.25), &counts);
            }
        }
        color *= 0.25;
    }
    if (frame.dims.w & HEATMAP) != 0u {
        // Full binary postfix programs evaluate every leaf once per query.
        // This formula also gives zero for the empty program.
        let leaves = (frame.dims.z + 1u) / 2u;
        let evals = (counts.steps + counts.normal_queries) * leaves;
        // At most 4*(128+48) = 704 steps, (704+4*6)*128 = 93,184 evals.
        pixels[pixel_index] = (evals << 10u) | counts.steps;
    } else {
        let rgb = vec3<u32>(sqrt(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0))) * 255.0 + 0.5);
        pixels[pixel_index] = (rgb.r << 16u) | (rgb.g << 8u) | rgb.b;
    }
}
