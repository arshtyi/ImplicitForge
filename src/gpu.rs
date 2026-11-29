//! Optional headless compute renderer. A successful frame includes dispatch,
//! transfer to a staging buffer, mapping, and a copy into the CPU framebuffer.

use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;

use crate::render::{Frame, Params, heat_color};
use crate::scene::{Instruction, MAX_INSTRUCTIONS, Scene, validate_postfix};
use wgpu::BufferUsages as Usage;

mod selection;

struct FrameBuffers {
    output: wgpu::Buffer,
    staging: wgpu::Buffer,
    bindings: wgpu::BindGroup,
}

const WORKGROUP: u32 = 8;
const PROGRAM_BYTES: u64 = (MAX_INSTRUCTIONS * size_of::<Instruction>()) as u64;

pub struct Gpu {
    pub name: String,
    pub software: bool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    instructions: wgpu::Buffer,
    frame: Option<FrameBuffers>,
    // wgpu's default uncaptured-error handler panics. Keep the first error so
    // the caller can switch backends even when the driver reports it later.
    failure: Arc<OnceLock<String>>,
}

fn buffer(device: &wgpu::Device, label: &str, size: u64, usage: Usage) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}

impl Gpu {
    pub fn new() -> Result<Self, String> {
        selection::open().map_err(|e| e.reasons.join("; "))
    }

    fn from_device(
        device: wgpu::Device,
        queue: wgpu::Queue,
        name: String,
        software: bool,
    ) -> Result<Self, String> {
        let failure = Arc::new(OnceLock::new());
        let sink = Arc::clone(&failure);
        device.on_uncaptured_error(Arc::new(move |e| {
            let _ = sink.set(format!("wgpu: {e}"));
        }));
        let sink = Arc::clone(&failure);
        device.set_device_lost_callback(move |reason, message| {
            let _ = sink.set(format!("Compute device lost ({reason:?}): {message}"));
        });
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("postfix sphere tracer"),
            source: wgpu::ShaderSource::Wgsl(include_str!("trace.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("ray dispatch"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(format!("Compute pipeline validation on {name}: {error}"));
        }
        let params = buffer(
            &device,
            "camera",
            size_of::<Params>() as u64,
            Usage::UNIFORM | Usage::COPY_DST,
        );
        let instructions = buffer(
            &device,
            "postfix scene",
            PROGRAM_BYTES,
            Usage::STORAGE | Usage::COPY_DST,
        );
        let mut gpu = Self {
            name,
            software,
            device,
            queue,
            pipeline,
            params,
            instructions,
            frame: None,
            failure,
        };
        // Some drivers defer linking or fail only on the SSBO-to-host path.
        // Confirm a non-black pixel from the real tracer before selecting one.
        let scene = crate::scene::fixture(1, 1., false);
        let probe = Params::new(&scene, Default::default(), 1, 1).single_sample();
        if gpu.render(&scene, &probe)? == [0] {
            return Err("trace dispatch produced an empty probe pixel".into());
        }
        Ok(gpu)
    }

    fn check_device(&self) -> Result<(), String> {
        match self.failure.get() {
            Some(error) => Err(format!("{}: {error}", self.name)),
            None => Ok(()),
        }
    }

    fn allocate_frame(&self, capacity: u64) -> FrameBuffers {
        let output = buffer(
            &self.device,
            "trace output",
            capacity,
            Usage::STORAGE | Usage::COPY_SRC,
        );
        let staging = buffer(
            &self.device,
            "pixel readback",
            capacity,
            Usage::COPY_DST | Usage::MAP_READ,
        );
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame buffers"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.instructions.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        FrameBuffers {
            output,
            staging,
            bindings,
        }
    }

    pub fn render(&mut self, scene: &Scene, params: &Params) -> Result<Vec<u32>, String> {
        Ok(self.render_frame(scene, params, false)?.pixels)
    }

    pub fn render_heatmap(&mut self, scene: &Scene, params: &Params) -> Result<Frame, String> {
        self.render_frame(scene, params, true)
    }

    fn render_frame(
        &mut self,
        scene: &Scene,
        params: &Params,
        heatmap: bool,
    ) -> Result<Frame, String> {
        self.check_device()?;
        validate_postfix(&scene.code)?;
        let [width, height, n, mode] = params.dims;
        if mode != 1 && mode != 4 {
            return Err(format!("Unsupported sample mode {mode}"));
        }
        if n as usize != scene.code.len() {
            return Err("Camera instruction count disagrees with scene".into());
        }
        let limits = self.device.limits();
        let groups = [width.div_ceil(WORKGROUP), height.div_ceil(WORKGROUP)];
        if width == 0
            || height == 0
            || groups
                .iter()
                .any(|&g| g > limits.max_compute_workgroups_per_dimension)
        {
            return Err(format!("Unsupported compute dimensions {width} x {height}"));
        }
        let maximum = limits
            .max_buffer_size
            .min(u64::from(limits.max_storage_buffer_binding_size));
        let bytes = u64::from(width) * u64::from(height) * 4;
        // Map from offset zero through an aligned end even for odd pixel counts.
        let transfer_bytes = bytes.next_multiple_of(wgpu::MAP_ALIGNMENT);
        if transfer_bytes > maximum {
            return Err(format!(
                "Aligned frame needs {transfer_bytes} bytes, device limit is {maximum}"
            ));
        }
        if self
            .frame
            .as_ref()
            .is_none_or(|f| f.output.size() < transfer_bytes)
        {
            // Nearby sizes and all subsequent smaller refinement levels reuse
            // both buffers and their bind group. Bind at least 16 bytes on GL.
            let capacity = transfer_bytes.next_power_of_two().max(16).min(maximum);
            self.frame = Some(self.allocate_frame(capacity));
            self.check_device()?;
        }
        let frame = self.frame.as_ref().expect("frame allocated above");
        let mut dispatch_params = *params;
        if heatmap {
            dispatch_params.dims[3] |= 8;
        }
        self.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&dispatch_params));
        if !scene.code.is_empty() {
            self.queue
                .write_buffer(&self.instructions, 0, bytemuck::cast_slice(&scene.code));
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &frame.bindings, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], 1);
        }
        encoder.copy_buffer_to_buffer(&frame.output, 0, &frame.staging, 0, transfer_bytes);
        self.queue.submit([encoder.finish()]);
        self.check_device()?;

        let slice = frame.staging.slice(0..transfer_bytes);
        let (tx, rx) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        // Native poll waits for execution AND delivers map callbacks. An
        // unhealthy/timed-out device must never feed a stale staging image.
        if let Err(e) = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        }) {
            let error = self
                .failure
                .get_or_init(|| format!("Compute readback poll failed: {e}"));
            return Err(error.clone());
        }
        self.check_device()?;
        rx.try_recv()
            .map_err(|e| format!("Missing readback callback: {e}"))?
            .map_err(|e| format!("Cannot map pixel staging buffer: {e}"))?;
        let mapped = slice.get_mapped_range();
        let words: &[u32] = bytemuck::cast_slice(&mapped[..bytes as usize]);
        let (mut steps, mut evals) = (0u64, 0u64);
        let pixels = if heatmap {
            words
                .iter()
                .map(|&word| {
                    // trace.wgsl stores march steps in the low ten bits.
                    steps += u64::from(word & 0x3ff);
                    let pixel_evals = u64::from(word >> 10);
                    evals += pixel_evals;
                    heat_color(pixel_evals)
                })
                .collect()
        } else {
            words.to_vec()
        };
        drop(mapped);
        frame.staging.unmap();
        Ok(Frame {
            pixels,
            evals,
            steps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        render::{Camera, cpu},
        scene::{DEMO_COUNT, Stamp, StampAxis, StampOp, StampShape, demo},
    };

    #[test]
    fn compute_images_match_cpu_when_adapter_available() {
        let mut gpu = match selection::open() {
            Ok(gpu) => gpu,
            Err(error) if !error.attempted_setup => {
                eprintln!("SKIP GPU image comparison: {}", error.reasons.join("; "));
                return;
            }
            Err(error) => panic!("GPU setup or probe failed: {}", error.reasons.join("; ")),
        };
        eprintln!("GPU image comparison on {}", gpu.name);
        // The first SDF step exceeds FAR, but this ray hits the floor 1.2 units below the eye.
        let floor_scene = crate::scene::fixture(1, 1.0, false);
        let mut floor_ray = Params::new(&floor_scene, Camera::default(), 1, 1).single_sample();
        floor_ray.eye = [-64.0, 0.0, 0.0, 0.0];
        floor_ray.forward = [0.0, -1.0, 0.0, 0.0];
        let expected = cpu::<false, false>(&floor_scene, &floor_ray, false, &|| false).unwrap();
        let actual = gpu.render(&floor_scene, &floor_ray).unwrap();
        for shift in [0, 8, 16] {
            let channel = |rgb: u32| (rgb >> shift) & 255u32;
            assert!(
                channel(expected.pixels[0]).abs_diff(channel(actual[0])) <= 1,
                "Floor hit on {}: CPU {:06x}, GPU {:06x}",
                gpu.name,
                expected.pixels[0],
                actual[0]
            );
        }

        let gallery = (0..DEMO_COUNT).map(|i| demo(i, [0.5; 3]));
        let stamped = [
            (StampShape::Box, StampOp::Union, StampAxis::Z),
            (StampShape::Torus, StampOp::Subtract, StampAxis::X),
            (StampShape::Sphere, StampOp::Intersect, StampAxis::Y),
            (StampShape::Sphere, StampOp::Smooth, StampAxis::Y),
            (StampShape::Cylinder, StampOp::SmoothSubtract, StampAxis::Z),
            (StampShape::Cylinder, StampOp::Union, StampAxis::X),
            (StampShape::Capsule, StampOp::Union, StampAxis::Z),
            (StampShape::RoundedBox, StampOp::Union, StampAxis::X),
        ]
        .into_iter()
        .map(|(shape, op, axis)| {
            demo(1, [0.3, 0.7, 0.2]).with_stamp(Stamp {
                shape,
                op,
                axis,
                center: [0.55, 0.35, 0.58],
                size: 0.75,
                half_extents: [0.40, 0.75, 0.28],
                half_height: 0.32,
                blend: 0.24,
            })
        });
        let grouped = demo(0, [0.5; 3]).with_stamps(
            &[
                Stamp {
                    shape: StampShape::Cylinder,
                    half_height: 0.22,
                    axis: StampAxis::Z,
                    ..Stamp::default()
                },
                Stamp {
                    shape: StampShape::Torus,
                    center: [-0.8, 0.4, 1.2],
                    axis: StampAxis::X,
                    ..Stamp::default()
                },
                Stamp {
                    shape: StampShape::Box,
                    center: [0.9, 0.6, 0.7],
                    half_extents: [0.2, 0.4, 0.8],
                    axis: StampAxis::Z,
                    ..Stamp::default()
                },
            ],
            true,
        );
        let cases = gallery
            .chain(stamped)
            .chain([grouped])
            .enumerate()
            .map(|(index, scene)| (scene, [(65, 43), (63, 41), (67, 45)][index % 3]));
        // Hit the longest legal program and the widest legal dispatch without
        // making the CPU reference render a full-resolution image.
        let boundaries = [
            (crate::scene::fixture(128, 1., false), (9, 7)),
            (crate::scene::fixture(1, 1., false), (1440, 1)),
        ];
        for (scene, (w, h)) in cases.chain(boundaries) {
            let params = Params::new(&scene, Camera::default(), w, h);
            for params in [params, params.single_sample()] {
                let reference = cpu::<false, false>(&scene, &params, false, &|| false).unwrap();
                let result = gpu.render(&scene, &params).unwrap();
                assert_eq!(result.len(), reference.pixels.len());
                let mut sum = 0u64;
                let mut outliers = 0;
                for (&a, &b) in result.iter().zip(&reference.pixels) {
                    let mut peak = 0;
                    for shift in [0, 8, 16] {
                        let delta = ((a >> shift) & 255u32).abs_diff((b >> shift) & 255u32);
                        sum += u64::from(delta);
                        peak = peak.max(delta);
                    }
                    outliers += usize::from(peak > 4);
                }
                // Permit rare differently classified silhouette/shadow rays, but
                // not a systematic lighting, channel packing, or camera offset.
                let mae = sum as f64 / (3 * result.len()) as f64;
                assert!(
                    mae <= 0.75 && outliers * 100 <= result.len(),
                    "{} on {}: MAE={mae:.3}/255, {outliers}/{} pixels exceed 4/255",
                    scene.name,
                    gpu.name,
                    result.len()
                );
            }
        }
        compare_heatmap_counts(&mut gpu);
        compare_field_samples(gpu);
    }

    fn compare_heatmap_counts(gpu: &mut Gpu) {
        use crate::render::heatmap;

        let empty_workshop = || {
            crate::scene::load_json(include_str!("../scenes/empty_workshop.json"), [0.5; 3])
                .unwrap()
        };
        let empty = empty_workshop();
        let mut solid = empty_workshop();
        // Coincident unit boxes preserve the analytic field at maximum program length.
        for _ in 0..128 {
            solid = solid.with_stamp(Stamp {
                shape: StampShape::Box,
                center: [0.; 3],
                half_extents: [1.; 3],
                ..Stamp::default()
            });
        }
        for (scene, eye, dir, steps, evals) in [
            // The empty field takes one primary step, and the floor adds one shadow step.
            (&empty, [0., 0., 0., 0.], [0., 1., 0., 0.], 1, 0),
            (&empty, [0., 0., 0., 0.], [0., -1., 0., 0.], 2, 0),
            // A distant floor hit samples the full field twice, without normal probes.
            (&solid, [-64., 0., 0., 0.], [0., -1., 0., 0.], 2, 256),
            // The unlit box face takes two primary steps and six normal probes.
            (&solid, [0., 0., -3., 0.], [0., 0., 1., 0.], 2, 1024),
            // Parallel to the face at distance 1/256, all 128 steps stay beside it.
            // Four samples exercise the tenth step bit and seventeenth eval bit.
            (
                &solid,
                [1. + 1. / 256., 0., 0., 0.],
                [0., 0., 1., 0.],
                128,
                16384,
            ),
        ] {
            let mut ray = Params::new(scene, Camera::default(), 1, 1);
            ray.eye = eye;
            ray.forward = dir;
            // All four final-quality subsamples trace the same analytic ray.
            ray.right = [0.; 4];
            ray.up = [0.; 4];
            for params in [ray.single_sample(), ray] {
                let samples = u64::from(params.dims[3]);
                let actual = gpu.render_heatmap(scene, &params).unwrap();
                assert_eq!(
                    (actual.steps, actual.evals),
                    (steps * samples, evals * samples)
                );
                assert_eq!(actual.pixels.len(), 1);
                assert_eq!(actual.pixels[0], heat_color(evals * samples));
            }
        }

        let scenes = (0..DEMO_COUNT).map(|i| demo(i, [0.45, 0.62, 0.28]));
        let stamp_ops = [
            StampOp::Union,
            StampOp::Subtract,
            StampOp::Intersect,
            StampOp::Smooth,
            StampOp::SmoothSubtract,
        ]
        .into_iter()
        .map(|op| {
            demo(1, [0.45, 0.62, 0.28]).with_stamp(Stamp {
                shape: StampShape::Box,
                op,
                axis: StampAxis::Y,
                center: [0.2, 0.6, 0.35],
                size: 0.64,
                half_extents: [0.3, 0.65, 0.4],
                half_height: 0.4,
                blend: 0.22,
            })
        });
        for (scene_index, scene) in scenes.chain(stamp_ops).enumerate() {
            for (width, height) in [(65, 43), (127, 89)] {
                let base = Params::new(&scene, Camera::default(), width, height);
                for params in [base.single_sample(), base] {
                    let reference = heatmap::<false>(&scene, &params, false, &|| false).unwrap();
                    let actual = gpu.render_heatmap(&scene, &params).unwrap();
                    assert_eq!(actual.pixels.len(), reference.pixels.len());
                    let different = actual
                        .pixels
                        .iter()
                        .zip(&reference.pixels)
                        .filter(|(a, b)| a != b)
                        .count();
                    // Rounding at hit and shadow thresholds can change a ray's
                    // path. Allow 1% outlier pixels and a 1% aggregate deviation.
                    assert!(
                        different * 100 <= actual.pixels.len(),
                        "scene {scene_index}, {width}x{height}, mode {}: {different}/{} heat bins differ on {}",
                        params.dims[3],
                        actual.pixels.len(),
                        gpu.name
                    );
                    for (stat, observed, expected) in [
                        ("steps", actual.steps, reference.steps),
                        ("evals", actual.evals, reference.evals),
                    ] {
                        assert!(
                            observed.abs_diff(expected) * 100 <= expected,
                            "scene {scene_index}, {width}x{height}, mode {}: GPU {stat}={observed}, CPU={expected} on {}",
                            params.dims[3],
                            gpu.name
                        );
                    }
                }
            }
        }
    }

    fn compare_field_samples(mut gpu: Gpu) {
        // Exercise the production scene() interpreter directly, including negative
        // and off-surface distances that a shaded image cannot discriminate.
        let module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("distance probes"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        include_str!("trace.wgsl"),
                        r#"
                @compute @workgroup_size(8, 8, 1)
                fn probe_field(@builtin(global_invocation_id) id: vec3<u32>) {
                    if any(id.xy >= frame.dims.xy) { return; }
                    let p = frame.eye.xyz + f32(id.x) * frame.right.xyz + f32(id.y) * frame.up.xyz;
                    pixels[id.y * frame.dims.x + id.x] = bitcast<u32>(scene(p));
                }
            "#
                    )
                    .into(),
                ),
            });
        gpu.pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("signed distance samples"),
                layout: None,
                module: &module,
                entry_point: Some("probe_field"),
                compilation_options: Default::default(),
                cache: None,
            });
        gpu.frame = None; // Recreate bindings for the probe pipeline's inferred layout.
        for (op, blend) in [
            (StampOp::Union, 0.0),
            (StampOp::Smooth, 0.5),
            (StampOp::SmoothSubtract, 0.0),
            (StampOp::SmoothSubtract, 0.5),
        ] {
            let scene = demo(0, [0.5; 3]).with_stamp(Stamp {
                op,
                blend,
                shape: StampShape::Cylinder,
                axis: StampAxis::X,
                size: 0.75,
                half_height: 0.25,
                center: [0.5, 0.25, 0.0],
                ..Stamp::default()
            });
            let mut params = Params::new(&scene, Camera::default(), 25, 19);
            params.eye = [-1.5, -1.0, 0.375, 0.0];
            params.right = [0.125, 0.0, 0.0, 0.0];
            params.up = [0.0, 0.125, 0.0, 0.0];
            let bits = gpu.render(&scene, &params).unwrap();
            for (i, word) in bits.into_iter().enumerate() {
                let p = glam::Vec3::new(
                    -1.5 + (i % 25) as f32 * 0.125,
                    -1.0 + (i / 25) as f32 * 0.125,
                    0.375,
                );
                let expected = scene.distance::<false, false>(p, &mut 0);
                let actual = f32::from_bits(word);
                assert!(
                    (actual - expected).abs() < 1e-5,
                    "{op:?} at {p}: GPU {actual}, CPU {expected}"
                );
            }
        }
    }
}
