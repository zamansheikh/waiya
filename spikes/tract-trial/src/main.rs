//! cargo run --release -- <model dir> <calls> <out.json>
//! Streams the same input as `tilawa bench` through tract and writes the same dump, for parity/compare.mjs.

use std::collections::HashMap;
use std::time::Instant;

use tilawa_engine::bench::Features;
use tilawa_engine::model::{DType, ModelManifest, TensorData};
use tract_onnx::prelude::*;

fn main() -> TractResult<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (dir, calls, out) = (&args[0], args[1].parse::<usize>()?, &args[2]);
    let m = ModelManifest::from_json(&std::fs::read_to_string(format!("{dir}/manifest.json"))?)?;

    let started = Instant::now();
    let mut model = tract_onnx::onnx().model_for_path(format!("{dir}/{}", m.file))?;
    let names: Vec<String> = model.input_outlets()?.iter().map(|o| model.node(o.node).name.clone()).collect();
    let spec: HashMap<&str, (DType, Vec<usize>)> = m
        .states
        .iter()
        .map(|s| (s.name.as_str(), (s.dtype, s.shape.iter().map(|&d| d as usize).collect())))
        .chain([("x", (DType::Float32, vec![1, m.window, m.fbank.mels]))])
        .collect();
    for (i, name) in names.iter().enumerate() {
        let (dtype, shape) = &spec[name.as_str()];
        let fact = match dtype {
            DType::Float32 => f32::fact(shape),
            DType::Int64 => i64::fact(shape),
        };
        model.set_input_fact(i, fact.into())?;
    }
    let plan = model.into_optimized()?.into_runnable()?;
    println!("load       {:.0} ms", started.elapsed().as_secs_f64() * 1000.0);

    // ONNX output names are outlet labels in tract; node names are the producing nodes'.
    let outputs: Vec<String> = plan
        .model()
        .output_outlets()?
        .iter()
        .map(|o| plan.model().outlet_label(*o).map_or_else(|| plan.model().node(o.node).name.clone(), str::to_owned))
        .collect();
    let mut state: HashMap<String, TValue> = names
        .iter()
        .filter(|n| *n != "x")
        .map(|n| {
            let (dtype, shape) = &spec[n.as_str()];
            let t = match dtype {
                DType::Float32 => Tensor::zero::<f32>(shape).unwrap(),
                DType::Int64 => Tensor::zero::<i64>(shape).unwrap(),
            };
            (n.clone(), t.into())
        })
        .collect();
    let mut features = Features::new(1);
    let (mut log_probs, mut times, mut last_checksum) = (Vec::new(), Vec::new(), 0.0f64);
    for i in 0..calls {
        let TensorData::F32(x) = features.window(&m).data else { unreachable!() };
        let x = tract_ndarray::Array3::from_shape_vec((1, m.window, m.fbank.mels), x)?.into_tensor();
        let inputs: TVec<TValue> =
            names.iter().map(|n| if n == "x" { x.clone().into() } else { state[n].clone() }).collect();
        let t = Instant::now();
        let result = plan.run(inputs)?;
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        let by_name: HashMap<&str, &TValue> = outputs.iter().map(String::as_str).zip(result.iter()).collect();
        for s in &m.states {
            // tract hands integer states back as its own dimension type (TDim); the model wants them as int64.
            let v = by_name[format!("new_{}", s.name).as_str()];
            let v = match s.dtype {
                DType::Int64 => v.cast_to::<i64>()?.into_owned().into(),
                DType::Float32 => v.clone(),
            };
            state.insert(s.name.clone(), v);
        }
        if i < 3 {
            log_probs.push(by_name["log_probs"].try_as_plain_ram()?.as_slice::<f32>()?.to_vec());
        }
        if i + 1 == calls {
            last_checksum = result
                .iter()
                .filter_map(|v| v.try_as_plain_ram().ok()?.as_slice::<f32>().ok().map(<[f32]>::to_vec))
                .flatten()
                .map(f64::from)
                .sum();
        }
    }
    let mut steady = times[1..].to_vec();
    steady.sort_by(f64::total_cmp);
    println!("per call   median {:.1} ms over {calls} calls", steady[steady.len() / 2]);
    println!("checksum   {last_checksum:.4}");
    let json = serde_json::json!({ "calls": calls, "logProbs": log_probs, "lastChecksum": last_checksum });
    std::fs::write(out, json.to_string())?;
    Ok(())
}
