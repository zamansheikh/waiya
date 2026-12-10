//! The ONNX Runtime backend: runs a model for the engine through the `ort` crate.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use ort::session::{Session, SessionInputValue, builder::GraphOptimizationLevel};
use ort::value::{DynValue, Tensor as OrtTensor, TensorElementType, ValueType};
use tilawa_engine::runtime::model::{BackendError, InferenceBackend, Tensor, TensorData};

/// Points `ort` at the ONNX Runtime library to load: a path, or a bare file name the system finds itself
/// (`libonnxruntime.so` on Android). Call once, before the first model loads. Does nothing on iOS, where the runtime
/// is linked in.
pub fn init(library: &str) -> Result<(), BackendError> {
    #[cfg(not(target_os = "ios"))]
    {
        ort::init_from(library)?.commit();
    }
    #[cfg(target_os = "ios")]
    let _ = library;
    Ok(())
}

/// One ONNX Runtime session of a model.
pub struct OrtBackend {
    session: Session,
}

impl OrtBackend {
    pub fn from_file(model: &Path, threads: usize) -> Result<Self, BackendError> {
        Ok(Self { session: builder(threads)?.commit_from_file(model)? })
    }

    pub fn from_memory(model: &[u8], threads: usize) -> Result<Self, BackendError> {
        Ok(Self { session: builder(threads)?.commit_from_memory(model)? })
    }
}

// `ort`'s builder errors carry the builder back; `?` inside an `ort::Result` drops it, so they convert.
fn builder(threads: usize) -> ort::Result<ort::session::builder::SessionBuilder> {
    Ok(Session::builder()?
        .with_optimization_level(GraphOptimizationLevel::Level3)?
        .with_intra_threads(threads)?)
}

impl InferenceBackend for OrtBackend {
    fn name(&self) -> &str {
        "onnxruntime"
    }

    fn run(&mut self, feeds: Vec<(String, Tensor)>) -> Result<HashMap<String, Tensor>, BackendError> {
        let mut inputs: Vec<(Cow<'_, str>, SessionInputValue<'_>)> = Vec::with_capacity(feeds.len());
        for (name, t) in feeds {
            let value: DynValue = match t.data {
                TensorData::F32(v) => OrtTensor::from_array((t.dims, v))?.into_dyn(),
                TensorData::I64(v) => OrtTensor::from_array((t.dims, v))?.into_dyn(),
            };
            inputs.push((Cow::Owned(name), value.into()));
        }
        let outputs = self.session.run(inputs)?;
        let mut out = HashMap::with_capacity(outputs.len());
        for (name, value) in outputs.iter() {
            let tensor = match value.dtype() {
                ValueType::Tensor { ty: TensorElementType::Float32, .. } => {
                    let (shape, data) = value.try_extract_tensor::<f32>()?;
                    Tensor { data: TensorData::F32(data.to_vec()), dims: shape.to_vec() }
                }
                ValueType::Tensor { ty: TensorElementType::Int64, .. } => {
                    let (shape, data) = value.try_extract_tensor::<i64>()?;
                    Tensor { data: TensorData::I64(data.to_vec()), dims: shape.to_vec() }
                }
                other => return Err(format!("output {name} has type {other:?}, which the engine doesn't take").into()),
            };
            out.insert(name.to_owned(), tensor);
        }
        Ok(out)
    }
}

/// One ONNX Runtime session shared by several users (sessions that don't overlap: the lock makes sure).
#[derive(Clone)]
pub struct SharedOrt(pub std::sync::Arc<std::sync::Mutex<OrtBackend>>);

impl SharedOrt {
    pub fn new(backend: OrtBackend) -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(backend)))
    }
}

impl InferenceBackend for SharedOrt {
    fn name(&self) -> &str {
        "onnxruntime"
    }

    fn run(&mut self, feeds: Vec<(String, Tensor)>) -> Result<HashMap<String, Tensor>, BackendError> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).run(feeds)
    }
}
