//! Headless GPU check for the same motion passes used by the Mac presenter.
use super::*;
use crate::host::transition;
use windows::Win32::Foundation::RECT;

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
    let host = crate::host::host().expect("D3D12");
    let device = &host.device;
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    let rt = D3D12_RESOURCE_STATE_RENDER_TARGET;
    let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    for (render, size) in [([193, 99], [289, 149]), ([1280, 720], [1920, 1080])] {
        let mut ctx = Context::make(size, format, render).unwrap();
        assert!(ctx.tiled, "tiled shader was rejected");
        let input = |s, fmt| make_resource(&texture_desc(s, fmt, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET), rt, "input").unwrap();
        let colors = [input(size, format), input(size, format)];
        let depth = input(render, DXGI_FORMAT_R32_FLOAT);
        let vectors = input(render, DXGI_FORMAT_R32G32_FLOAT);
        let output = make_resource(&texture_desc(size, format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS), write, "output").unwrap();
        let frame = Frame {
            depth: &depth, vectors: &vectors, picture: &colors[1], outputs: std::slice::from_ref(&output),
            size, format, render, vectors_scale: [1., 1.], planes: [0.1, 1000.], depth_inverted: true,
            previous: Previous { picture: &colors[0], depth: &depth, vectors: &vectors, render, vectors_scale: [1., 1.] },
        };
        // SAFETY: Each batch waits on its own fence before reusing inputs or reading the results.
        unsafe {
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let mut times = [vec![], vec![]];
            let mut reference = None;
            let benchmark = render[0] == 1280;
            let batches = if benchmark { 14 } else { 2 };
            for i in 0..batches {
                let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
                if i == 0 {
                    // A gap wider than one tile and partial tiles in both directions.
                    // Vary the depth on both sides of the level boundaries.
                    let mut slot = 0;
                    for (tex, color, alt) in [
                        (&depth, [0.4,0.,0.,0.], [0.2,0.,0.,0.]),
                        (&vectors, [136.,36.,0.,0.], [136.,36.,0.,0.]),
                        (&colors[0], [0.,0.,0.,1.], [1.,0.,0.,1.]),
                        (&colors[1], [0.,0.,0.,1.], [0.,1.,0.,1.]),
                    ] {
                        let view = host.rtv(slot, Some(tex), None);
                        slot += 1;
                        list.ClearRenderTargetView(view, &color, None);
                        let rects = [RECT {left: 17, top: 19, right: 67, bottom: 80},
                            RECT {left: 69, top: 15, right: 118, bottom: 65}];
                        list.ClearRenderTargetView(view, &alt, Some(&rects));
                        list.ResourceBarrier(&[transition(tex, rt, read)]);
                    }
                }
                ctx.tiled = (i ^ (i >> 1)) & 1 == 1;
                let count = if i < 2 { 1 } else { 5 };
                for _ in 0..count { ctx.generate(&list, &frame).unwrap(); }
                let mut reads = Vec::new();
                if i < 2 {
                    for (tex, bytes) in [(&ctx.levels[0], 8), (&output, 4)] {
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
                    times[usize::from(ctx.tiled)].push(elapsed);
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
                if let Some(prior) = reference.as_ref() {
                    assert!(prior == &result, "motion field or interpolated image changed at {render:?}");
                    println!("MVFG {render:?} -> {size:?}: {} matching bytes", result.len());
                } else {
                    assert!(result.iter().any(|&v| v != 0));
                    reference = Some(result);
                }
            }
            if benchmark { println!("MVFG fence ms per interpolation, reference then tiled: {times:?}"); }
        }
    }
}
