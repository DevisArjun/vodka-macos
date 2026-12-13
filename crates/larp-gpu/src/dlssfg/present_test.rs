use super::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;

#[test]
fn composite_only_with_one_fixed_sdr_pair_and_hud() {
    let rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    assert!(can_composite(rgba, 1, 1, false, false));
    for (generated, overlays) in [(0, 1), (2, 1), (1, 0), (1, 2)] {
        assert!(!can_composite(rgba, generated, overlays, false, false));
    }
    assert!(!can_composite(rgba, 1, 1, true, false));
    assert!(!can_composite(rgba, 1, 1, false, true));
    assert!(!can_composite(DXGI_FORMAT::default(), 1, 1, false, false));
}

#[test]
#[ignore = "requires a D3D12 device and native FXC"]
fn compose_midpoint_and_real_with_hud() {
    let host = crate::host::host().expect("D3D12");
    let device = &host.device;
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    let rt = D3D12_RESOURCE_STATE_RENDER_TARGET;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 64,
        Height: 32,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    let back = texture(&desc, D3D12_RESOURCE_STATE_PRESENT).unwrap();
    let hud_desc = D3D12_RESOURCE_DESC { Width: 128, Height: 64, ..desc };
    let mut pictures = Pictures {
        composite: None,
        kept: texture(&desc, rt).unwrap(),
        alternate: None,
        generated: vec![texture(&desc, rt).unwrap()],
        over: vec![(texture(&hud_desc, rt).unwrap(), format)],
        made_for: (64, 32, format.0),
        over_for: vec![(128, 64, format.0)],
    };
    // SAFETY: clear, composite and sample on one list. All inputs and
    // readbacks stay live through the fence. No window or Present needed.
    unsafe {
        let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
        let hud = &pictures.over[0].0;
        let view = host.rtv(1, Some(hud), None);
        let strip = RECT { left: 0, top: 0, right: 24, bottom: 64 };
        let translucent = RECT { left: 24, top: 0, right: 48, bottom: 64 };
        list.ClearRenderTargetView(view, &[0.; 4], None);
        list.ClearRenderTargetView(view, &[0., 1., 0., 1.], Some(&[strip]));
        list.ClearRenderTargetView(view, &[0., 0.5, 0., 0.5], Some(&[translucent]));
        list.ResourceBarrier(&[transition(hud, rt, OVER_REST)]);
        let mut samples = Vec::new();
        for (source, color) in [(&pictures.generated[0], [1., 0., 0., 1.]), (&pictures.kept, [0., 0., 1., 1.])] {
            list.ClearRenderTargetView(host.rtv(2, Some(source), None), &color, None);
            list.ResourceBarrier(&[transition(source, rt, PICTURE_REST)]);
        }
        for combined in [false, true] {
            if combined {
                pictures.composite = Some(crate::planes::Composite::new(
                    device, format, &pictures.kept, &pictures.generated[0], &pictures.over[0],
                ).unwrap());
            }
            for source in [&pictures.generated[0], &pictures.kept] {
                let panel = pictures.record_show(host, &list, &back, ([64, 32], format), source);
                assert!(panel.is_none());
                list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                samples.push(crate::capture::read_back(device, &list, &back).unwrap());
                list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_PRESENT)]);
            }
        }
        list.Close().unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        host.run_own(&list, &fence, 1).unwrap();
        let start = Instant::now();
        while fence.GetCompletedValue() == 0 {
            assert!(start.elapsed() < Duration::from_secs(15), "composition timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(fence.GetCompletedValue(), 1);
        let mut reference = Vec::new();
        for (i, (buffer, layout)) in samples.iter().enumerate() {
            let expected = [[255u8, 0, 0], [0, 0, 255]][i % 2];
            let mut ptr = std::ptr::null_mut();
            buffer.Map(0, None, Some(&mut ptr)).unwrap();
            let offset = layout.Offset as usize + 16 * layout.Footprint.RowPitch as usize;
            let row = std::slice::from_raw_parts(ptr.cast::<u8>().add(offset), 64 * 4);
            let row = row.to_vec();
            buffer.Unmap(0, None);
            assert_eq!(row[16..19], [0, 255, 0]);
            assert_eq!(row[128..131], expected);
            assert!(row[65].abs_diff(128) <= 1);
            assert!(row[64 + 2 * (i % 2)].abs_diff(127) <= 1);
            if i < 2 {
                reference.push(row);
            } else {
                assert!(row.iter().zip(&reference[i - 2]).all(|(a, b)| a.abs_diff(*b) <= 1));
            }
        }
    }
}
