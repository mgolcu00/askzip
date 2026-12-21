//! The encoder itself: BERT's forward pass, in half precision on a GPU.

use candle_core::{DType, Device, Module, Result, Tensor, D};
use candle_nn::{layer_norm, linear, ops, Embedding, LayerNorm, Linear, VarBuilder};

const HEADS: usize = 12;
const LAYERS: usize = 12;
const WIDTH: usize = 384;
const VOCAB: usize = 250037;
pub const WINDOW: usize = 512;

struct Layer {
    q: Linear,
    k: Linear,
    v: Linear,
    out: Linear,
    norm1: LayerNorm,
    up: Linear,
    down: Linear,
    norm2: LayerNorm,
}

pub struct Bert {
    /// Kept on the CPU: a batch uses a few thousand of its 250,037 rows.
    words: Embedding,
    places: Tensor,
    norm: LayerNorm,
    layers: Vec<Layer>,
    device: Device,
    kind: DType,
}

impl Bert {
    pub fn load(weights: &[u8], device: &Device) -> Result<Self> {
        let kind = if device.is_cpu() {
            DType::F32
        } else {
            DType::F16
        };
        let cpu = VarBuilder::from_slice_safetensors(weights, DType::F32, &Device::Cpu)?;
        let vb = VarBuilder::from_slice_safetensors(weights, kind, device)?;
        let norm = |vb: VarBuilder| layer_norm(WIDTH, 1e-12, vb);
        let layers = (0..LAYERS)
            .map(|i| {
                let l = vb.pp(format!("encoder.layer.{i}"));
                let a = l.pp("attention");
                Ok(Layer {
                    q: linear(WIDTH, WIDTH, a.pp("self.query"))?,
                    k: linear(WIDTH, WIDTH, a.pp("self.key"))?,
                    v: linear(WIDTH, WIDTH, a.pp("self.value"))?,
                    out: linear(WIDTH, WIDTH, a.pp("output.dense"))?,
                    norm1: norm(a.pp("output.LayerNorm"))?,
                    up: linear(WIDTH, WIDTH * 4, l.pp("intermediate.dense"))?,
                    down: linear(WIDTH * 4, WIDTH, l.pp("output.dense"))?,
                    norm2: norm(l.pp("output.LayerNorm"))?,
                })
            })
            .collect::<Result<_>>()?;
        let e = vb.pp("embeddings");
        // Every token has type 0, so its vector is added to the places once.
        let types = e
            .get((2, WIDTH), "token_type_embeddings.weight")?
            .narrow(0, 0, 1)?;
        Ok(Bert {
            words: Embedding::new(
                cpu.get((VOCAB, WIDTH), "embeddings.word_embeddings.weight")?,
                WIDTH,
            ),
            places: e
                .get((WINDOW, WIDTH), "position_embeddings.weight")?
                .broadcast_add(&types)?,
            norm: norm(e.pp("LayerNorm"))?,
            layers,
            device: device.clone(),
            kind,
        })
    }

    /// Mean of the last layer over the real tokens of each row, scaled to length 1.
    /// `tokens` holds `rows` rows of equal length; `lengths` says how much of each is real.
    pub fn forward(&self, tokens: Vec<u32>, lengths: &[usize]) -> Result<Vec<Vec<f32>>> {
        let (rows, long) = (lengths.len(), tokens.len() / lengths.len());
        let ids = Tensor::from_vec(tokens, (rows, long), &Device::Cpu)?;
        let x = self
            .words
            .forward(&ids)?
            .to_dtype(self.kind)?
            .to_device(&self.device)?;
        let mut x = self
            .norm
            .forward(&x.broadcast_add(&self.places.narrow(0, 0, long)?)?)?;
        let real = |yes: f32, no: f32| -> Result<Tensor> {
            let v: Vec<f32> = lengths
                .iter()
                .flat_map(|n| (0..long).map(move |j| if j < *n { yes } else { no }))
                .collect();
            Tensor::from_vec(v, (rows, long), &self.device)
        };
        // Low enough to silence padding, and still a finite half-precision number.
        let mask = real(0.0, -30000.0)?
            .to_dtype(self.kind)?
            .reshape((rows, 1, 1, long))?
            .broadcast_as((rows, HEADS, long, long))?
            .contiguous()?;
        for l in &self.layers {
            let split = |t: Tensor| {
                t.reshape((rows, long, HEADS, WIDTH / HEADS))?
                    .transpose(1, 2)?
                    .contiguous()
            };
            let (q, k, v) = (
                split(l.q.forward(&x)?)?,
                split(l.k.forward(&x)?)?,
                split(l.v.forward(&x)?)?,
            );
            let scale = 1.0 / ((WIDTH / HEADS) as f64).sqrt();
            let a = if self.device.is_metal() {
                ops::sdpa(&q, &k, &v, Some(&mask), false, scale as f32, 1.0)?
            } else {
                let w = ((q.matmul(&k.t()?)? * scale)? + &mask)?;
                ops::softmax(&w, D::Minus1)?.matmul(&v)?
            };
            let a = l
                .out
                .forward(&a.transpose(1, 2)?.reshape((rows, long, WIDTH))?)?;
            x = l.norm1.forward(&(x + a)?)?;
            let f = l.down.forward(&l.up.forward(&x)?.gelu_erf()?)?;
            x = l.norm2.forward(&(x + f)?)?;
        }
        let sum = x
            .to_dtype(DType::F32)?
            .broadcast_mul(&real(1.0, 0.0)?.unsqueeze(2)?)?
            .sum(1)?;
        sum.broadcast_div(&sum.sqr()?.sum_keepdim(1)?.sqrt()?)?
            .to_vec2()
    }
}
