//! Clean-up around MetalFX frame interpolation ([`crate::dlssfg`]'s MetalFX context), after WinMac's fixes for the
//! same title (sahib453/WinMac 667c877, db5af7b; `fgfix.hlsl` says what each pass does):
//!
//! - [`repair`]: before interpolation, motion the title marks as invalid gets the nearest-depth valid neighbour's;
//!   valid motion is kept. `LARP_METALFX_FG_REPAIR=0` turns it off.
//! - [`guard`]: after interpolation, generated pixels that stray where both real frames agree are pulled back to
//!   their mean. `LARP_METALFX_FG_GUARD=0` turns it off. It needs the previous real picture, which it keeps itself.
//!
//! Its textures live in a static: lists that used replaced ones may still be in flight, so those are kept a while
//! ([`RETIRED`] of them) instead of being dropped at once. Sizes change only at a reset of the title's renderer.
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::host::transition;

const SOURCE: &str = include_str!("fgfix.hlsl");
const REPAIR: usize = 0;
const GUARD: usize = 1;
/// Descriptors in a table: t0-t2, u0.
const TABLE: u32 = 4;
const SRVS: u32 = 3;
/// Tables in the heap, used as a ring (two per frame at most, each lasting until its list has run).
const TABLES: u32 = 128;
const CONSTANTS: u32 = 8;
/// Replaced textures kept before the oldest is dropped.
const RETIRED: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Constants {
    size: [u32; 2],
    depth_size: [u32; 2],
    vscale: [f32; 2],
    flags: u32,
    pad: u32,
}

fn on(name: &str) -> bool {
    std::env::var(name).as_deref() != Ok("0")
}

pub(crate) fn repair_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on("LARP_METALFX_FG_REPAIR"))
}

pub(crate) fn guard_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on("LARP_METALFX_FG_GUARD"))
}

struct Shared {
    root: ID3D12RootSignature,
    views: ID3D12DescriptorHeap,
    pipelines: Vec<ID3D12PipelineState>,
    cpu: usize,
    gpu: u64,
    step: u32,
}

// SAFETY: D3D12 objects are free-threaded; the ring position is behind STATE's lock.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

fn shared(device: &ID3D12Device) -> Result<&'static Shared, String> {
    static SHARED: OnceLock<Result<Shared, String>> = OnceLock::new();
    SHARED
        .get_or_init(|| make_shared(device))
        .as_ref()
        .map_err(|e| format!("MetalFX frame generation clean-up: {e}"))
}

fn make_shared(device: &ID3D12Device) -> Result<Shared, String> {
    let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
        RangeType: kind,
        NumDescriptors: count,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: at,
    };
    let ranges = [
        range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, SRVS, 0),
        range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, TABLE - SRVS, SRVS),
    ];
    let params = [
        crate::host::root_param_constants(0, CONSTANTS),
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: ranges.len() as u32,
                    pDescriptorRanges: ranges.as_ptr(),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 0,
        pStaticSamplers: std::ptr::null(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    // SAFETY: the description points at the live parameters and ranges; the blob's bytes are used before it is
    // dropped; plain heap creation.
    let (root, views) = unsafe {
        let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)
            .map_err(|e| format!("its root signature ({e})"))?;
        let blob = blob.ok_or("its root signature (no blob)")?;
        let bytes =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let root: ID3D12RootSignature = device
            .CreateRootSignature(0, bytes)
            .map_err(|e| format!("its root signature ({e})"))?;
        let views: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: TABLE * TABLES,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .map_err(|e| format!("its heap ({e})"))?;
        (root, views)
    };
    let pipeline = |pass: usize| -> Result<ID3D12PipelineState, String> {
        let source = format!("#define PASS {pass}\n{SOURCE}");
        let code = crate::host::compile(
            &source,
            windows::core::s!("main"),
            windows::core::s!("cs_5_1"),
        )
        .map_err(|e| format!("its pass {pass} did not compile ({e})"))?;
        // SAFETY: the description points at the live code and root signature through the call.
        unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: code.as_ptr().cast(),
                    BytecodeLength: code.len(),
                },
                ..Default::default()
            })
        }
        .map_err(|e| format!("its pass {pass}'s pipeline ({e})"))
    };
    let pipelines = [REPAIR, GUARD]
        .into_iter()
        .map(pipeline)
        .collect::<Result<Vec<_>, _>>()?;
    tracing::info!(
        repair = repair_on(),
        guard = guard_on(),
        "MetalFX frame generation clean-up: programs compiled (motion repair, colour guard)"
    );
    // SAFETY: plain queries of a live heap and device.
    unsafe {
        Ok(Shared {
            cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
            gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
            step: device.GetDescriptorHandleIncrementSize(kind),
            views,
            root,
            pipelines,
        })
    }
}

/// Our textures, and the ring position of the descriptor tables.
#[derive(Default)]
struct State {
    next: u32,
    /// Repaired motion: its texture and the (width, height) it was made for.
    repaired: Option<(ID3D12Resource, [u32; 2])>,
    /// The previous real picture, a copy for the guard, and the generated picture's copy it reads; both of one
    /// (width, height, format). `earlier_valid`: the copy holds the frame before the one being generated to.
    earlier: Option<(ID3D12Resource, ID3D12Resource, [u32; 2], DXGI_FORMAT)>,
    earlier_valid: bool,
    retired: Vec<ID3D12Resource>,
    said: bool,
}

// SAFETY: D3D12 objects are free-threaded; access is behind the lock.
unsafe impl Send for State {}

static STATE: Mutex<State> = Mutex::new(State {
    next: 0,
    repaired: None,
    earlier: None,
    earlier_valid: false,
    retired: Vec::new(),
    said: false,
});

impl State {
    fn retire(&mut self, old: ID3D12Resource) {
        self.retired.push(old);
        if self.retired.len() > RETIRED {
            self.retired.remove(0);
        }
    }

    fn table(&mut self, shared: &Shared) -> (usize, u64) {
        let slot = self.next % TABLES * TABLE;
        self.next = self.next.wrapping_add(1);
        (
            shared.cpu + (slot * shared.step) as usize,
            shared.gpu + u64::from(slot * shared.step),
        )
    }
}

fn texture(
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    uav: bool,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource, String> {
    let host = crate::host::host().ok_or("no host device")?;
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(width),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: if uav {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    unsafe {
        host.device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            None,
            &mut made,
        )
    }
    .map_err(|e| format!("a {width}x{height} texture (format {}): {e}", format.0))?;
    let made = made.ok_or("no texture")?;
    crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, &made);
    Ok(made)
}

fn desc_of(r: &ID3D12Resource) -> D3D12_RESOURCE_DESC {
    // SAFETY: a live resource.
    unsafe { r.GetDesc() }
}

fn srv(device: &ID3D12Device, r: &ID3D12Resource, format: DXGI_FORMAT, at: usize) {
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: crate::mvfg::read_format(format),
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    // SAFETY: a live resource and a slot of our heap.
    unsafe {
        device.CreateShaderResourceView(r, Some(&desc), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: at })
    };
}

fn uav(device: &ID3D12Device, r: &ID3D12Resource, format: DXGI_FORMAT, at: usize) {
    let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: crate::mvfg::write_format(format),
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV {
                MipSlice: 0,
                PlaneSlice: 0,
            },
        },
    };
    // SAFETY: a live resource and a slot of our heap.
    unsafe {
        device.CreateUnorderedAccessView(
            r,
            None::<&ID3D12Resource>,
            Some(&desc),
            D3D12_CPU_DESCRIPTOR_HANDLE { ptr: at },
        )
    };
}

fn say_once(state: &mut State, error: &str) {
    if !state.said {
        state.said = true;
        tracing::warn!(%error, "MetalFX frame generation clean-up off (said once)");
    }
}

const REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

/// The motion to give MetalFX: `vectors` with its invalid motion repaired, in a texture of ours left in the
/// non-pixel shader resource state; `None` (use `vectors`) when the repair is off or cannot run.
///
/// `vectors` and `depth`: our copies of the title's, in the non-pixel shader resource state; `used`: the part of the
/// vectors the frame uses, `render`: of the depth; `scale`: the vectors to render pixels.
pub(crate) fn repair(
    list: &ID3D12GraphicsCommandList,
    vectors: &ID3D12Resource,
    depth: &ID3D12Resource,
    used: [u32; 2],
    render: [u32; 2],
    scale: [f32; 2],
    depth_inverted: bool,
) -> Option<ID3D12Resource> {
    if !repair_on() || used[0] == 0 || used[1] == 0 {
        return None;
    }
    let host = crate::host::host()?;
    let device = &host.device;
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let shared = match shared(device) {
        Ok(s) => s,
        Err(e) => {
            say_once(&mut state, &e);
            return None;
        }
    };
    let made_for = [desc_of(vectors).Width as u32, desc_of(vectors).Height];
    if state.repaired.as_ref().is_none_or(|(_, s)| *s != made_for) {
        match texture(
            made_for[0],
            made_for[1],
            DXGI_FORMAT_R16G16_FLOAT,
            true,
            REST,
        ) {
            Ok(t) => {
                if let Some((old, _)) = state.repaired.replace((t, made_for)) {
                    state.retire(old);
                }
            }
            Err(e) => {
                say_once(&mut state, &e);
                return None;
            }
        }
    }
    let out = state.repaired.as_ref()?.0.clone();
    let (cpu, gpu) = state.table(shared);
    let step = shared.step as usize;
    srv(device, vectors, desc_of(vectors).Format, cpu);
    srv(device, depth, desc_of(depth).Format, cpu + step);
    srv(device, vectors, desc_of(vectors).Format, cpu + 2 * step);
    uav(device, &out, DXGI_FORMAT_R16G16_FLOAT, cpu + 3 * step);
    let c = Constants {
        size: used,
        depth_size: [render[0].max(1), render[1].max(1)],
        vscale: scale.map(|v| if v == 0.0 { 1.0 } else { v }),
        flags: u32::from(depth_inverted),
        pad: 0,
    };
    // SAFETY: an open list; our heap, root signature and pipeline live for the process; resources that live at
    // least as long as the list (the caller's copies; ours, kept in STATE or its retired list).
    unsafe {
        list.ResourceBarrier(&[transition(
            &out,
            REST,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        )]);
        list.SetDescriptorHeaps(&[Some(shared.views.clone())]);
        list.SetComputeRootSignature(&shared.root);
        list.SetPipelineState(&shared.pipelines[REPAIR]);
        list.SetComputeRoot32BitConstants(0, CONSTANTS, (&c as *const Constants).cast(), 0);
        list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu });
        list.Dispatch(used[0].div_ceil(8), used[1].div_ceil(8), 1);
        list.ResourceBarrier(&[transition(
            &out,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            REST,
        )]);
    }
    Some(out)
}

/// After MetalFX wrote `generated` (in the unordered access state, left so): pull its stray pixels back where the
/// previous and this real picture agree, then keep this one (`later`, in the non-pixel shader resource state, left
/// so) for the next frame. `reset`: a new history; only the copy is made.
pub(crate) fn guard(
    list: &ID3D12GraphicsCommandList,
    generated: &ID3D12Resource,
    later: &ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
    reset: bool,
) {
    if !guard_on() || size[0] == 0 || size[1] == 0 {
        return;
    }
    let Some(host) = crate::host::host() else {
        return;
    };
    let device = &host.device;
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let shared = match shared(device) {
        Ok(s) => s,
        Err(e) => {
            say_once(&mut state, &e);
            return;
        }
    };
    let gen_format = desc_of(generated).Format;
    let later_format = desc_of(later).Format;
    if state
        .earlier
        .as_ref()
        .is_none_or(|(_, _, s, f)| *s != size || *f != format)
    {
        let made = texture(size[0], size[1], later_format, false, REST)
            .and_then(|e| texture(size[0], size[1], gen_format, false, REST).map(|g| (e, g)));
        match made {
            Ok((e, g)) => {
                if let Some((old_e, old_g, _, _)) = state.earlier.replace((e, g, size, format)) {
                    state.retire(old_e);
                    state.retire(old_g);
                }
                state.earlier_valid = false;
            }
            Err(e) => {
                say_once(&mut state, &e);
                return;
            }
        }
    }
    let Some((earlier, copy, _, _)) = state.earlier.clone() else {
        return;
    };
    let run = state.earlier_valid && !reset;
    let hdr = crate::mvfg::read_format(gen_format) == DXGI_FORMAT_R16G16B16A16_FLOAT;
    let table = run.then(|| state.table(shared));
    // SAFETY: an open list; our heap, root signature and pipeline live for the process; the caller's pictures live
    // at least as long as the list, ours are kept in STATE or its retired list; states as documented above.
    unsafe {
        if let Some((cpu, gpu)) = table {
            let step = shared.step as usize;
            list.ResourceBarrier(&[
                transition(
                    generated,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                ),
                transition(&copy, REST, D3D12_RESOURCE_STATE_COPY_DEST),
            ]);
            list.CopyResource(&copy, generated);
            list.ResourceBarrier(&[
                transition(
                    generated,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
                transition(&copy, D3D12_RESOURCE_STATE_COPY_DEST, REST),
            ]);
            srv(device, &copy, gen_format, cpu);
            srv(device, &earlier, later_format, cpu + step);
            srv(device, later, later_format, cpu + 2 * step);
            uav(device, generated, gen_format, cpu + 3 * step);
            let c = Constants {
                size,
                flags: if hdr { 2 } else { 0 },
                ..Default::default()
            };
            list.SetDescriptorHeaps(&[Some(shared.views.clone())]);
            list.SetComputeRootSignature(&shared.root);
            list.SetPipelineState(&shared.pipelines[GUARD]);
            list.SetComputeRoot32BitConstants(0, CONSTANTS, (&c as *const Constants).cast(), 0);
            list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu });
            list.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
            let all_uav = D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                        pResource: std::mem::ManuallyDrop::new(None),
                    }),
                },
            };
            list.ResourceBarrier(std::slice::from_ref(&all_uav));
        }
        list.ResourceBarrier(&[
            transition(later, REST, D3D12_RESOURCE_STATE_COPY_SOURCE),
            transition(&earlier, REST, D3D12_RESOURCE_STATE_COPY_DEST),
        ]);
        list.CopyResource(&earlier, later);
        list.ResourceBarrier(&[
            transition(later, D3D12_RESOURCE_STATE_COPY_SOURCE, REST),
            transition(&earlier, D3D12_RESOURCE_STATE_COPY_DEST, REST),
        ]);
    }
    state.earlier_valid = true;
}
