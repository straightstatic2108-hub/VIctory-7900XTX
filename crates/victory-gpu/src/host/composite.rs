//! A present's planes drawn into the window as one picture.
//!
//! Series S presents two planes: plane 0, the 3D scene (1920x1080, or
//! black while the title is in its menus), and plane 1, the UI and HUD
//! (3840x2160, premultiplied alpha). Showing one of them alone leaves
//! either the menus or the picture black, which is what upstream's PR #211
//! fixed: the first plane is drawn opaque over the whole back buffer, and
//! each plane after it is blended over it with `ONE`, `INV_SRC_ALPHA`,
//! every plane scaled to the largest of them.
//!
//! The back buffer is the swap chain's, in its own format; the planes are
//! read through one shader and one sampler (a static one, clamp, linear).

use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// The corner shader: one triangle over the whole target, its uv across
/// the target (`0..1`), so a plane of another size is stretched to fit.
const CORNERS: &str = r#"
struct Out { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
Out corner(uint id : SV_VertexID) {
    float2 uv = float2((id << 1) & 2, id & 2);
    Out o;
    o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    return o;
}
"#;

/// The plane shader: the plane's texel for the target's. The sampler is a
/// descriptor of the table, next to the plane's view (a static sampler's
/// syntax is refused by the compiler this build uses).
const PLANE: &str = r#"
#define RS "DescriptorTable(SRV(t0), visibility = SHADER_VISIBILITY_PIXEL), DescriptorTable(Sampler(s0), visibility = SHADER_VISIBILITY_PIXEL)"
struct Out { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
Texture2D plane : register(t0);
SamplerState samp : register(s0);
[RootSignature(RS)]
float4 show(Out i) : SV_Target { return plane.Sample(samp, i.uv); }
"#;

/// Views of planes in the pass's heap, used as a ring: a view must last
/// until its list has run, which is the present it was made for. The
/// sampler next to it in the sampler heap is made with it (a sampler is a
/// heap of its own kind).
const VIEWS: u32 = 16;

/// What the pass draws with: its root signature, the heap of its views,
/// and a pipeline for each back-buffer format and each way of blending
/// (the first plane opaque, the ones after it premultiplied over it).
pub(super) struct Composite {
    root: ID3D12RootSignature,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    /// The heap of samplers, one made beside each view.
    samplers: ID3D12DescriptorHeap,
    sampler_cpu: usize,
    sampler_gpu: u64,
    sampler_step: u32,
    next: AtomicU32,
    made: std::sync::Mutex<Vec<(i32, bool, Option<ID3D12PipelineState>)>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Composite {}
// SAFETY: as above.
unsafe impl Sync for Composite {}

/// The pass, made when first needed (`None`: the host refused it, and the
/// window then shows one plane as before).
pub(super) fn pass() -> Option<&'static Composite> {
    static ONE: std::sync::OnceLock<Option<Composite>> = std::sync::OnceLock::new();
    ONE.get_or_init(build).as_ref()
}

fn build() -> Option<Composite> {
    use windows::core::s;
    let host = match super::host() {
        Some(host) => host,
        None => return None,
    };
    let ps = match super::compile(PLANE, s!("show"), s!("ps_5_1")) {
        Ok(ps) => ps,
        Err(e) => {
            tracing::warn!(error = %e, "no shader to draw a present's planes: the window shows one plane");
            return None;
        }
    };
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    // SAFETY: plain creation; the root signature is inside the shader.
    unsafe {
        let root: ID3D12RootSignature = match host.device.CreateRootSignature(0, &ps[..]) {
            Ok(root) => root,
            Err(e) => {
                tracing::warn!(error = %e, "no root signature to draw a present's planes: the window shows one plane");
                return None;
            }
        };
        let views: ID3D12DescriptorHeap = match host
            .device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
        {
            Ok(views) => views,
            Err(e) => {
                tracing::warn!(error = %e, "no heap of views to draw a present's planes: the window shows one plane");
                return None;
            }
        };
        let samplers: ID3D12DescriptorHeap = match host
            .device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
        {
            Ok(samplers) => samplers,
            Err(e) => {
                tracing::warn!(error = %e, "no heap of samplers to draw a present's planes: the window shows one plane");
                return None;
            }
        };
        Some(Composite {
            cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
            gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
            step: host.device.GetDescriptorHandleIncrementSize(kind),
            sampler_cpu: samplers.GetCPUDescriptorHandleForHeapStart().ptr,
            sampler_gpu: samplers.GetGPUDescriptorHandleForHeapStart().ptr,
            sampler_step: host
                .device
                .GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER),
            root,
            views,
            samplers,
            next: AtomicU32::new(0),
            made: std::sync::Mutex::new(Vec::new()),
        })
    }
}

/// The format a plane is read through: its own, or, for a typeless one,
/// the format of its family (the swap chain's).
fn read_format(format: DXGI_FORMAT) -> DXGI_FORMAT {
    DXGI_FORMAT(match format.0 {
        9 => 10,   // R16G16B16A16_TYPELESS
        23 => 24,  // R10G10B10A2_TYPELESS
        27 => 28,  // R8G8B8A8_TYPELESS
        90 => 87,  // B8G8R8A8_TYPELESS
        other => other,
    })
}

impl Composite {
    /// The pipeline for a back buffer of `format`, drawing `blended` (a
    /// plane over the ones before it) or opaque (the first one).
    pub(super) fn pipeline(
        &self,
        device: &ID3D12Device,
        format: DXGI_FORMAT,
        blended: bool,
    ) -> Option<ID3D12PipelineState> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, pipeline)) = made
            .iter()
            .find(|m| (m.0, m.1) == (format.0, blended))
        {
            return pipeline.clone();
        }
        let pipeline = match Self::make(device, format, blended) {
            Ok(pipeline) => Some(pipeline),
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    format = format.0,
                    blended,
                    "no pipeline to draw a present's planes: the window shows one plane"
                );
                None
            }
        };
        made.push((format.0, blended, pipeline.clone()));
        pipeline
    }

    fn make(
        device: &ID3D12Device,
        format: DXGI_FORMAT,
        blended: bool,
    ) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let pass = pass().ok_or_else(windows::core::Error::empty)?;
        let vs = super::compile(CORNERS, s!("corner"), s!("vs_5_1"))?;
        let ps = super::compile(PLANE, s!("show"), s!("ps_5_1"))?;
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
            pShaderBytecode: bytes.as_ptr().cast(),
            BytecodeLength: bytes.len(),
        };
        // Premultiplied alpha: the plane's own colour is the source, and
        // what it does not cover keeps the planes under it.
        let mut targets = [D3D12_RENDER_TARGET_BLEND_DESC::default(); 8];
        targets[0] = if blended {
            D3D12_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D12_BLEND_ONE,
                DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D12_BLEND_OP_ADD,
                SrcBlendAlpha: D3D12_BLEND_ONE,
                DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D12_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
                ..Default::default()
            }
        } else {
            D3D12_RENDER_TARGET_BLEND_DESC {
                RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
                ..Default::default()
            }
        };
        let mut formats = [DXGI_FORMAT_UNKNOWN; 8];
        formats[0] = format;
        // SAFETY: the root signature is inside the pixel shader; the
        // description points at live data and never releases its pointer.
        unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&pass.root),
                VS: code(&vs[..]),
                PS: code(&ps[..]),
                BlendState: D3D12_BLEND_DESC {
                    AlphaToCoverageEnable: false.into(),
                    IndependentBlendEnable: false.into(),
                    RenderTarget: targets,
                },
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                // No depth or stencil: the back buffer is all there is.
                DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                    DepthEnable: false.into(),
                    DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ZERO,
                    DepthFunc: D3D12_COMPARISON_FUNC_ALWAYS,
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: formats,
                DSVFormat: DXGI_FORMAT_UNKNOWN,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                ..Default::default()
            };
            device.CreateGraphicsPipelineState(&desc)
        }
    }
}

/// How a plane is read: linearly, its address clamped (a stretch never
/// goes past its edges).
const SAMPLER: D3D12_SAMPLER_DESC = D3D12_SAMPLER_DESC {
    Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
    AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    MipLODBias: 0.0,
    MaxAnisotropy: 1,
    ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
    BorderColor: [0.0; 4],
    MinLOD: 0.0,
    MaxLOD: f32::MAX,
};

/// Records into `list` the pass that draws `planes`, in order, over the
/// whole of `target` (the swap chain's back buffer, in the state to be
/// drawn into) at `size`: `planes` are in the state to be read by pixel
/// shaders. The list's target, viewport, scissor and topology are not put
/// back: nothing of the title's is recorded after it.
#[allow(clippy::too_many_arguments)]
pub(super) fn record(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    target: D3D12_CPU_DESCRIPTOR_HANDLE,
    (width, height): (u32, u32),
    format: DXGI_FORMAT,
    planes: &[(&ID3D12Resource, u32)],
    pass: &Composite,
) {
    // SAFETY: an open list, our heap and objects that live as long as the
    // process, and live plane textures.
    unsafe {
        list.SetDescriptorHeaps(&[Some(pass.views.clone()), Some(pass.samplers.clone())]);
        list.SetGraphicsRootSignature(&pass.root);
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: width as f32,
            Height: height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }]);
        list.RSSetScissorRects(&[RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        }]);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(4));
    }
    for (index, (texture, _)) in planes.iter().enumerate() {
        let Some(pipeline) = pass.pipeline(device, format, index > 0) else {
            continue;
        };
        // SAFETY: a live plane texture.
        let desc = unsafe { texture.GetDesc() };
        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: read_format(desc.Format),
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                    PlaneSlice: 0,
                    ResourceMinLODClamp: 0.0,
                },
            },
        };
        let slot = pass.next.fetch_add(1, Ordering::Relaxed) % VIEWS;
        let cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: pass.cpu + (slot * pass.step) as usize,
        };
        let sampler = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: pass.sampler_cpu + (slot * pass.sampler_step) as usize,
        };
        let gpu = D3D12_GPU_DESCRIPTOR_HANDLE {
            ptr: pass.gpu + u64::from(slot * pass.step),
        };
        let gpu_sampler = D3D12_GPU_DESCRIPTOR_HANDLE {
            ptr: pass.sampler_gpu + u64::from(slot * pass.sampler_step),
        };
        // SAFETY: a free pair of slots of our heap (a view lasts until its
        // list has run) and an open list.
        unsafe {
            device.CreateShaderResourceView(*texture, Some(&view), cpu);
            device.CreateSampler(&SAMPLER, sampler);
            list.SetPipelineState(&pipeline);
            list.SetGraphicsRootDescriptorTable(0, gpu);
            list.SetGraphicsRootDescriptorTable(1, gpu_sampler);
            list.DrawInstanced(3, 1, 0, 0);
        }
    }
}
