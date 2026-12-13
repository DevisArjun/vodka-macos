//! One full-screen draw for a 2x scene and its premultiplied HUD. The
//! presenter's private textures have stable identities until resize.

use super::*;

pub(crate) struct Composite {
    pass: Pass,
    pipeline: ID3D12PipelineState,
    kept: D3D12_GPU_DESCRIPTOR_HANDLE,
    midpoint: D3D12_GPU_DESCRIPTOR_HANDLE,
}

impl Composite {
    pub(crate) fn new(
        device: &ID3D12Device,
        format: DXGI_FORMAT,
        kept: &ID3D12Resource,
        midpoint: &ID3D12Resource,
        (hud, viewed): &(ID3D12Resource, DXGI_FORMAT),
    ) -> windows::core::Result<Self> {
        // Two immutable descriptor tables. No descriptor updates on the
        // pacer thread, and no ring wrap while either draw is in flight.
        let pass = Pass::new(device, 2, 4)?;
        let pipeline = pass.make(device, format, false, windows::core::s!("composite"))?;
        let real = write_view(&pass, device, 0, hud, *viewed);
        write_view(&pass, device, 1, kept, format);
        let generated = write_view(&pass, device, 2, hud, *viewed);
        write_view(&pass, device, 3, midpoint, format);
        Ok(Self {
            pass,
            pipeline,
            kept: real,
            midpoint: generated,
        })
    }

    pub(crate) fn record(
        &self,
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        size: [u32; 2],
        kept: bool,
    ) {
        let table = if kept { self.kept } else { self.midpoint };
        draw(
            &self.pass,
            host,
            list,
            back,
            size,
            &self.pipeline,
            table,
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::s;

    #[test]
    #[ignore = "requires native FXC"]
    fn compile_hud_and_composite_shaders() {
        for (entry, profile) in [
            (s!("corner"), s!("vs_5_1")),
            (s!("texel"), s!("ps_5_1")),
            (s!("composite"), s!("ps_5_1")),
        ] {
            let code = crate::host::compile(SOURCE, entry, profile).unwrap();
            assert!(code.starts_with(b"DXBC"));
        }
    }
}
