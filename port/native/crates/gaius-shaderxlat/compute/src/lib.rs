//! Compute-only shader pack translator. Shares the SPIR-V passes and Naga pipeline
//! with the renderer, but is shipped as a separate opt-in module.
use gaius_kernel_abi::{KernelError, Reader, Status};
use gaius_shaderxlat::{assign_bindings, parse, patch_spirv, validate, write_wgsl, BindingLayout, Options};
use naga::{AddressSpace, ImageClass, ImageDimension, ScalarKind, ShaderStage, TypeInner};

fn bad(error: impl ToString) -> KernelError {
    KernelError::new(Status::BadPayload, error.to_string())
}

/// Compute-only variant of the shader translation job, with flat bindings and no
/// raster flags/texel buffers. Result extends the stage and resource discriminants
/// (2 = compute, 4 = storage texture; storage descriptors are in the WGSL).
pub fn run(payload: &[u8]) -> Result<Vec<u8>, KernelError> {
    let mut reader = Reader::new(payload);
    if reader.u32()? != 2 || reader.u32()? != 0 {
        return Err(bad("compute needs flat bindings and no raster flags or texel buffers"));
    }
    let spirv = reader.take(reader.remaining())?;
    if spirv.len() > 8 * 1024 * 1024 {
        return Err(bad("compute SPIR-V exceeds the translation budget"));
    }
    let layout = BindingLayout::Flat;
    let options = Options {
        texel_buffers: Vec::new(),
        flip_vertex_y: false,
        binding_layout: layout,
        gl_depth_remap: false,
    };
    let words = patch_spirv(spirv, &options).map_err(bad)?;
    let mut module = parse(&words, &options).map_err(bad)?;
    if module.entry_points.len() != 1 || module.entry_points[0].stage != ShaderStage::Compute {
        return Err(bad("expected one compute entry point"));
    }
    assign_bindings(&mut module, layout).map_err(bad)?;
    let info = validate(&module).map_err(bad)?;
    let entry = info.get_entry_point(0);
    let mut records = Vec::new();
    for (handle, global) in module.global_variables.iter() {
        let Some(b) = global.binding.as_ref() else { continue };
        let used = !entry[handle].is_empty();
        if !used {
            continue;
        }
        let (kind, a, c, d) = match &module.types[global.ty].inner {
            TypeInner::Sampler { comparison } => (3, u32::from(*comparison), 0, 0),
            TypeInner::Image {
                class: ImageClass::Storage { .. },
                ..
            } => (4, 0, 0, 0),
            TypeInner::Image { dim, arrayed, class } => {
                let dim = match (dim, arrayed) {
                    (ImageDimension::D1, _) => 0,
                    (ImageDimension::D2, false) => 1,
                    (ImageDimension::D2, true) => 2,
                    (ImageDimension::D3, _) => 3,
                    (ImageDimension::Cube, false) => 4,
                    (ImageDimension::Cube, true) => 5,
                };
                let (sample, multi) = match class {
                    ImageClass::Sampled { kind, multi } => (
                        match kind {
                            ScalarKind::Sint => 1,
                            ScalarKind::Uint => 2,
                            _ => 0,
                        },
                        *multi,
                    ),
                    ImageClass::Depth { multi } => (3, *multi),
                    _ => return Err(bad("unsupported compute image class")),
                };
                let sampled = entry.sampling_set.iter().any(|key| key.image == handle);
                (2, dim, sample, u32::from(multi) | (u32::from(sampled) << 1))
            }
            ty if global.space == AddressSpace::Uniform => (0, ty.size(module.to_ctx()), 0, 0),
            _ => return Err(bad("unsupported compute resource address space")),
        };
        records.push([b.group, b.binding, layout.uniform(b.group, b.binding), kind, a, c, d, 1]);
    }
    records.sort_unstable();
    let wgsl = write_wgsl(&module, &info).map_err(bad)?;
    let mut out = Vec::with_capacity(12 + records.len() * 32 + wgsl.len());
    let words = [2, records.len() as u32]
        .into_iter()
        .chain(records.into_iter().flatten())
        .chain([wgsl.len() as u32]);
    out.extend(words.flat_map(u32::to_le_bytes));
    out.extend_from_slice(wgsl.as_bytes());
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
mod exports {
    use gaius_kernel_abi::{job_bytes, kind::SHADER_XLAT, run_kernel};

    gaius_kernel_abi::export_runtime!();

    /// # Safety
    /// `ptr` and `len` describe a job allocated through the kernel ABI.
    #[no_mangle]
    pub unsafe extern "C" fn run_shader_xlat(ptr: *const u8, len: u32) -> *mut u8 {
        let job = unsafe { job_bytes(ptr, len) };
        run_kernel(job, SHADER_XLAT, super::run)
    }
}
