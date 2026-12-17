//! Headless GPU check for the same motion passes used by the Mac presenter.
use super::*;
use crate::host::transition;
use windows::Win32::Foundation::RECT;

#[test]
fn sdr_resolve_requires_default_rules() {
    let c = Constants { flags: F_DEPTH_INVERTED, ..Default::default() };
    assert!(c.sdr_resolve());
    for flags in [0, F_DEPTH_INVERTED | F_HDR, F_DEPTH_INVERTED | 8, F_DEPTH_INVERTED | 256] {
        assert!(!Constants { flags, ..c }.sdr_resolve());
    }
}

#[test]
#[ignore = "requires a D3D12 device and native FXC"]
fn moving_bar_round_trip() {
    let host = crate::host::host().expect("D3D12");
    let device = &host.device;
    let size = [64, 32];
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    prewarm(device);
    let context = Context::make(size, format, size).unwrap();
    let rt = D3D12_RESOURCE_STATE_RENDER_TARGET;
    let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let input = |fmt| make_resource(&texture_desc(size, fmt, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET), rt, "input").unwrap();
    let colors = [input(format), input(format)];
    let depth = input(DXGI_FORMAT_R32_FLOAT);
    let vectors = input(DXGI_FORMAT_R32G32_FLOAT);
    let output = make_resource(&texture_desc(size, format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS), write, "output").unwrap();
    // SAFETY: input clears and both generations are ordered on one open
    // list. All resources, descriptors and readbacks live through the fence.
    unsafe {
        let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
        let clear = |slot, tex, color| list.ClearRenderTargetView(host.rtv(slot, Some(tex), None), &color, None);
        clear(2, &depth, [0.5, 0., 0., 0.]);
        clear(3, &vectors, [-8., 0., 0., 0.]);
        list.ResourceBarrier(&[transition(&depth, rt, read), transition(&vectors, rt, read)]);
        let mut samples = Vec::new();
        for i in 0..3 {
            let next = &colors[i % 2];
            let prior = &colors[1 - i % 2];
            if i == 2 {
                list.ResourceBarrier(&[transition(next, read, rt)]);
            }
            let x = 12 + 8 * i as i32;
            let bar = RECT { left: x, top: 0, right: x + 20, bottom: 32 };
            clear((i % 2) as u32, next, [0., 0., 0., 1.]);
            list.ClearRenderTargetView(host.rtv((i % 2) as u32, Some(next), None), &[1., 0., 0., 1.], Some(&[bar]));
            list.ResourceBarrier(&[transition(next, rt, read)]);
            if i == 0 {
                continue;
            }
            context.generate(&list, &Frame {
                depth: &depth, vectors: &vectors, picture: next, outputs: std::slice::from_ref(&output),
                size, format, render: size, vectors_scale: [1., 1.], planes: [0.1, 1000.], depth_inverted: true,
                previous: Previous { picture: prior, depth: &depth, vectors: &vectors, render: size, vectors_scale: [1., 1.] },
            }).unwrap();
            list.ResourceBarrier(&[transition(&output, write, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            samples.push(crate::capture::read_back(device, &list, &output).unwrap());
            list.ResourceBarrier(&[transition(&output, D3D12_RESOURCE_STATE_COPY_SOURCE, write)]);
        }
        list.Close().unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        host.run_own(&list, &fence, 1).unwrap();
        let start = std::time::Instant::now();
        while fence.GetCompletedValue() == 0 {
            assert!(start.elapsed().as_secs() < 15, "timed out waiting for frame generation");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(fence.GetCompletedValue(), 1);
        for ((buffer, layout), start) in samples.iter().zip([16, 24]) {
            let mut ptr = std::ptr::null_mut();
            buffer.Map(0, None, Some(&mut ptr)).unwrap();
            let offset = layout.Offset as usize + 16 * layout.Footprint.RowPitch as usize;
            let row = std::slice::from_raw_parts(ptr.cast::<u8>().add(offset), 64 * 4);
            let red: Vec<_> = (0..64).filter(|x| row[x * 4] > 127).collect();
            buffer.Unmap(0, None);
            assert_eq!(red, (start..start + 20).collect::<Vec<_>>());
        }
    }
}

#[test]
#[ignore = "requires a D3D12 device and native FXC"]
fn tiled_matches_reference() {
    compare_passes(TILED);
}

#[test]
#[ignore = "requires a D3D12 device and native FXC"]
fn sdr_resolve_matches_reference() {
    compare_passes(SDR_RESOLVE);
}

#[test]
#[ignore = "requires a D3D12 device and native FXC"]
fn depth_tile_matches_reference() {
    compare_passes(DEPTH_TILE);
}

fn compare_passes(pass: usize) {
    let host = crate::host::host().expect("D3D12");
    let device = &host.device;
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    let rt = D3D12_RESOURCE_STATE_RENDER_TARGET;
    let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let sizes: &[([u32; 2], [u32; 2])] = if pass != TILED {
        &[
            ([193, 99], [193, 99]),
            ([1280, 720], [1280, 720]),
            ([1920, 1080], [1920, 1080]),
            ([1280, 720], [1920, 1080]),
        ]
    } else {
        &[
            ([193, 99], [289, 149]),
            ([1280, 720], [1280, 720]),
            ([1920, 1080], [1920, 1080]),
            ([1280, 720], [1920, 1080]),
        ]
    };
    for &(render, size) in sizes {
        // These raw test textures bypass HostTexture::drop. Invalidate
        // views before a new fixture can reuse an old COM address.
        crate::host::invalidate_target_views();
        let mut ctx = Context::make(size, format, render).unwrap();
        assert_eq!(ctx.levels.len(), 1, "tiled shader was rejected");
        assert_eq!(ctx.memory, u64::from(render[0]) * u64::from(render[1]) * 20);
        let mut separate = (pass == TILED).then(|| {
            let full = Context::make_with_tiling(size, format, render, false).unwrap();
            assert_eq!(full.levels.len(), LEVELS + 1);
            assert!(full.memory > ctx.memory);
            full
        });
        let sdr = ctx.sdr_resolve.take();
        if pass == SDR_RESOLVE {
            assert!(sdr.is_some(), "SDR resolve was rejected");
            assert_eq!(switches(), 0);
        }
        let programs = shared(device).unwrap();
        if pass == DEPTH_TILE {
            assert_eq!(programs.depth_tile.as_ref(), Some(&ctx.prep), "depth tile was not selected");
            assert_eq!(switches(), 0);
        }
        let input = |s, fmt| make_resource(&texture_desc(s, fmt, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET), rt, "input").unwrap();
        let colors = [input(size, format), input(size, format)];
        let depth = input(render, DXGI_FORMAT_R32_FLOAT);
        let vectors = input(render, DXGI_FORMAT_R32G32_FLOAT);
        let output = make_resource(&texture_desc(size, format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS), write, "output").unwrap();
        let frame = Frame {
            depth: &depth, vectors: &vectors, picture: &colors[1], outputs: std::slice::from_ref(&output),
            size, format, render, vectors_scale: [1., 1.], planes: [0.1, 1000.],
            depth_inverted: pass != DEPTH_TILE || render[0] >= 1280,
            previous: Previous { picture: &colors[0], depth: &depth, vectors: &vectors, render, vectors_scale: [1., 1.] },
        };
        // SAFETY: Each batch waits on its own fence before reusing inputs or reading the results.
        unsafe {
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let mut times = [vec![], vec![]];
            let mut reference = None;
            let benchmark = render[0] >= 1280;
            let batches = if !benchmark { 2 } else if pass == DEPTH_TILE { 34 } else { 14 };
            for i in 0..batches {
                let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
                if i == 0 {
                    // A gap wider than one tile and partial tiles in both directions.
                    // Vary the depth on both sides of the level boundaries.
                    let mut slot = 0;
                    let motion = if pass != TILED { [136.5,36.25,0.,0.] } else { [136.,36.,0.,0.] };
                    let other = if pass == DEPTH_TILE { [-60.25,-24.75,0.,0.] } else { motion };
                    let background = if pass != TILED { [0.11,0.75,0.27,0.6] } else { [0.,0.,0.,1.] };
                    for (tex, color, alt) in [
                        (&depth, [0.4,0.,0.,0.], [0.2,0.,0.,0.]),
                        (&vectors, motion, other),
                        (&colors[0], background, [1.,0.,0.,1.]),
                        (&colors[1], [0.,0.,0.,1.], [0.,1.,0.,1.]),
                    ] {
                        let view = host.rtv(slot, Some(tex), None);
                        slot += 1;
                        list.ClearRenderTargetView(view, &color, None);
                        let rects = [RECT {left: 17, top: 19, right: 67, bottom: 80},
                            RECT {left: 69, top: 15, right: 118, bottom: 65}];
                        list.ClearRenderTargetView(view, &alt, Some(&rects));
                        if pass == SDR_RESOLVE && benchmark && (tex == &colors[0] || tex == &colors[1]) {
                            // The warped samples land outside this patch. Give the five
                            // unwarped taps a difference inside the blend ramp.
                            let (x, y) = (size[0] as i32 / 2, size[1] as i32 / 2);
                            let pixel = |left, top| RECT { left, top, right: left + 1, bottom: top + 1 };
                            let red = |a: f32, b: f32| [(if tex == &colors[0] { a } else { b }) / 255., 0., 0., 1.];
                            let corners = [
                                pixel(x + 8, y - 8), pixel(x - 8, y - 8),
                                pixel(x + 8, y + 8), pixel(x - 8, y + 8),
                            ];
                            list.ClearRenderTargetView(view, &red(3., 0.), Some(&corners));
                            list.ClearRenderTargetView(view, &red(140., 107.), Some(&[pixel(x, y)]));
                        }
                        list.ResourceBarrier(&[transition(tex, rt, read)]);
                    }
                }
                let optimized = (i ^ (i >> 1)) & 1 == 1;
                let ctx = if pass == TILED && !optimized {
                    separate.as_mut().unwrap()
                } else {
                    &mut ctx
                };
                if pass == DEPTH_TILE {
                    ctx.prep = if optimized {
                        programs.depth_tile.as_ref().unwrap().clone()
                    } else {
                        programs.pipelines[PREP].clone()
                    };
                }
                ctx.sdr_resolve = if pass == DEPTH_TILE || (pass == SDR_RESOLVE && optimized) {
                    sdr.clone()
                } else {
                    None
                };
                let count = if i < 2 { 1 } else { 5 };
                for _ in 0..count { ctx.generate(&list, &frame).unwrap(); }
                let mut reads = Vec::new();
                if i < 2 {
                    for (tex, bytes) in [(&ctx.dilated, 8), (&ctx.levels[0], 8), (&output, 4)] {
                        list.ResourceBarrier(&[transition(tex, write, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                        reads.push((crate::capture::read_back(device, &list, tex).unwrap(), bytes));
                        list.ResourceBarrier(&[transition(tex, D3D12_RESOURCE_STATE_COPY_SOURCE, write)]);
                    }
                }
                list.Close().unwrap();
                let start = std::time::Instant::now();
                host.run_own(&list, &fence, i+1).unwrap();
                while fence.GetCompletedValue() < i+1 {
                    assert!(start.elapsed().as_secs() < 15);
                    std::thread::sleep(std::time::Duration::from_micros(50));
                }
                let elapsed = start.elapsed().as_secs_f64() * 1000. / f64::from(count);
                assert_eq!(fence.GetCompletedValue(), i+1);
                if i >= 2 {
                    times[usize::from(optimized)].push(elapsed);
                    continue;
                }
                let mut result = Vec::new();
                for ((buffer, layout), bytes) in reads {
                    let mut ptr = std::ptr::null_mut();
                    buffer.Map(0, None, Some(&mut ptr)).unwrap();
                    for y in 0..layout.Footprint.Height as usize {
                        let offset = layout.Offset as usize + y * layout.Footprint.RowPitch as usize;
                        result.extend_from_slice(std::slice::from_raw_parts(ptr.cast::<u8>().add(offset), layout.Footprint.Width as usize * bytes));
                    }
                    buffer.Unmap(0, None);
                }
                if pass == SDR_RESOLVE && benchmark {
                    // (33 + 4 * 3) / 5 = 9, halfway between thresholds 6 and 12.
                    // Blend warped red (14) and center red (123.5) equally.
                    let output_bytes = (size[0] * size[1] * 4) as usize;
                    let center = ((size[1] / 2 * size[0] + size[0] / 2) * 4) as usize;
                    let red = result[result.len() - output_bytes + center];
                    assert!(red.abs_diff(69) <= 1, "SDR filter at {render:?} -> {size:?} gave red {red}");
                }
                if let Some(prior) = reference.as_ref() {
                    assert!(prior == &result, "motion field or interpolated image changed at {render:?}");
                    println!("MVFG {render:?} -> {size:?}: {} matching bytes", result.len());
                } else {
                    assert!(result.iter().any(|&v| v != 0));
                    reference = Some(result);
                }
            }
            if benchmark {
                let variant = match pass {
                    SDR_RESOLVE => "SDR resolve",
                    DEPTH_TILE => "depth tile",
                    _ => "tiled",
                };
                println!("MVFG {size:?} fence ms per interpolation, reference then {variant}: {times:?}");
            }
        }
    }
}
